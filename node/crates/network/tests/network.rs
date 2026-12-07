//! Phase 4, task 3: the libp2p transport, tested on loopback with real sockets.
use std::collections::HashSet;
use std::sync::Arc;
use std::time::Duration;

use bitmesh_auth::certs::TrustAnchor;
use bitmesh_auth::seal_envelope;
use bitmesh_auth::standins::{SoftwareKeyStore, TestIssuer};
use bitmesh_auth::KeyStore;
use bitmesh_contracts::{Address, Clock, DeviceCertificate, Envelope, Hash32, Heartbeat, IssuerCertificate, ManualClock, MsgType, NetError};
use bitmesh_network::{Libp2pNetwork, NetConfig, NetEvent, Network, Topic, TopicControl};
use libp2p::Multiaddr;
use ssz::{Decode, Encode};
use tokio::sync::mpsc::Receiver;

const NOW: u64 = 1_800_000_000_000;

struct Node {
    net: Libp2pNetwork,
    rx: Receiver<NetEvent>,
    ks: Arc<SoftwareKeyStore>,
    cert: DeviceCertificate,
    addr: Address,
}

struct World {
    issuer: TestIssuer,
    issuer_cert: IssuerCertificate,
    clock: Arc<ManualClock>,
}

impl World {
    fn new() -> World {
        let issuer = TestIssuer::from_secrets([1; 32], [2; 32]);
        let issuer_cert = issuer.issuer_cert(NOW - 1_000_000, NOW + 1_000_000_000);
        World { issuer, issuer_cert, clock: Arc::new(ManualClock::new(NOW)) }
    }

    fn anchor(&self) -> TrustAnchor {
        TrustAnchor { root_key: self.issuer.root_key() }
    }

    async fn node(&self, seed: u8, bootstrap: Vec<String>) -> Node {
        self.node_with(seed, bootstrap, NOW + 1_000_000_000, 1000, 600).await
    }

    async fn node_with(&self, seed: u8, bootstrap: Vec<String>, cert_expires_ms: u64, rekey_messages: u64, rekey_seconds: u64) -> Node {
        let ks = Arc::new(SoftwareKeyStore::from_secrets([seed; 32], [seed + 100; 32]));
        let cert = self.issuer.device_cert(ks.as_ref(), NOW - 1000, cert_expires_ms);
        let mut cfg = NetConfig::new(self.anchor(), self.clock.clone(), 30_000, cert.clone(), self.issuer_cert.clone(), rekey_messages, rekey_seconds);
        cfg.enable_mdns = false;
        cfg.enable_quic = false;
        cfg.bootstrap = bootstrap;
        cfg.request_timeout = Duration::from_secs(3);
        let (net, rx) = Libp2pNetwork::start(cfg, ks.clone()).await.unwrap();
        let addr = ks.address();
        Node { net, rx, ks, cert, addr }
    }
}

async fn loopback_addr(n: &Node) -> Multiaddr {
    for _ in 0..50 {
        if let Some(a) = n.net.listen_addrs().into_iter().find(|a| a.to_string().contains("/tcp/") && !a.to_string().contains("0.0.0.0")) {
            let s = a.to_string().replace("/ip4/127.0.0.1", "/ip4/127.0.0.1");
            return s.parse().unwrap();
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    panic!("node never reported a listen address");
}

/// Makes `a` and `b` know each other's keys and addresses.
async fn introduce(w: &World, a: &Node, b: &Node) {
    let (aa, ba) = (loopback_addr(a).await, loopback_addr(b).await);
    let none = HashSet::new();
    a.net.learn_peer(&b.cert, &w.issuer_cert, &none).unwrap();
    b.net.learn_peer(&a.cert, &w.issuer_cert, &none).unwrap();
    a.net.register_peer(b.addr, b.net.local_peer_id(), vec![ba]);
    b.net.register_peer(a.addr, a.net.local_peer_id(), vec![aa]);
}

fn heartbeat(w: &World, from: &Node, seq: u64, pool: Hash32) -> Envelope {
    seal_envelope(from.ks.as_ref(), MsgType::Heartbeat, w.clock.now_ms(), Heartbeat { pool_id: pool, seq }.as_ssz_bytes())
}

async fn next_event<F: Fn(&NetEvent) -> bool>(rx: &mut Receiver<NetEvent>, within: Duration, pred: F) -> Option<NetEvent> {
    let deadline = tokio::time::Instant::now() + within;
    loop {
        let left = deadline.checked_duration_since(tokio::time::Instant::now())?;
        match tokio::time::timeout(left, rx.recv()).await {
            Ok(Some(e)) if pred(&e) => return Some(e),
            Ok(Some(_)) => continue,
            _ => return None,
        }
    }
}

#[tokio::test(flavor = "multi_thread")]
async fn a_node_finds_its_bootstrap_peer() {
    let w = World::new();
    let mut a = w.node(11, vec![]).await;
    let a_addr = loopback_addr(&a).await;
    let b = w.node(12, vec![format!("{a_addr}")]).await;
    let want = b.net.local_peer_id();
    let found = next_event(&mut a.rx, Duration::from_secs(10), |e| matches!(e, NetEvent::PeerDiscovered { peer_id, .. } if *peer_id == want)).await;
    assert!(found.is_some(), "A never learned about B, which dialled it as its bootstrap peer");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_request_gets_the_peers_answer() {
    let w = World::new();
    let mut a = w.node(21, vec![]).await;
    let b = w.node(22, vec![]).await;
    introduce(&w, &a, &b).await;
    let pool = Hash32([5; 32]);
    let b_addr = b.addr;
    let answer = heartbeat(&w, &a, 99, pool);
    let server = tokio::spawn(async move {
        let ev = next_event(&mut a.rx, Duration::from_secs(10), |e| matches!(e, NetEvent::Request { .. })).await;
        let Some(NetEvent::Request { from, reply, .. }) = ev else { panic!("A saw no request") };
        assert_eq!(from, b_addr);
        assert!(reply.reply(vec![answer]));
        a // keep the node alive until the reply went out
    });
    let got = b.net.request(&introduce_target(&server_addr(&w, 21)), heartbeat(&w, &b, 1, pool)).await.unwrap();
    assert_eq!(got.len(), 1);
    let hb = Heartbeat::from_ssz_bytes(got[0].payload.as_slice()).unwrap();
    assert_eq!(hb.seq, 99);
    let _ = server.await.unwrap();
}

fn server_addr(_w: &World, seed: u8) -> Address {
    SoftwareKeyStore::from_secrets([seed; 32], [seed + 100; 32]).address()
}
fn introduce_target(a: &Address) -> Address {
    *a
}

#[tokio::test(flavor = "multi_thread")]
async fn gossip_reaches_only_nodes_that_joined_the_topic() {
    let w = World::new();
    let a = w.node(31, vec![]).await;
    let mut b = w.node(32, vec![]).await;
    let mut c = w.node(33, vec![]).await;
    introduce(&w, &a, &b).await;
    introduce(&w, &a, &c).await;
    introduce(&w, &b, &c).await;
    // Gossip rides on live connections, so connect them (register_peer only records addresses).
    a.net.dial(loopback_addr(&b).await);
    a.net.dial(loopback_addr(&c).await);
    b.net.dial(loopback_addr(&c).await);
    // Channels with both, so the channel rule is not what keeps C out: only the topic subscription is.
    a.net.establish(&b.addr).await.unwrap();
    a.net.establish(&c.addr).await.unwrap();
    let pool = Hash32([6; 32]);
    let topic = Topic::Control(pool);
    a.net.join_topic(topic.clone());
    b.net.join_topic(topic.clone());
    // C stays out of the pool topic.
    let mut delivered = None;
    for seq in 0..40u64 {
        let _ = a.net.publish(topic.clone(), heartbeat(&w, &a, seq, pool));
        if let Some(e) = next_event(&mut b.rx, Duration::from_millis(500), |e| matches!(e, NetEvent::Gossip { .. })).await {
            delivered = Some(e);
            break;
        }
    }
    let Some(NetEvent::Gossip { topic: got_topic, env }) = delivered else { panic!("B never received the gossip") };
    assert_eq!(got_topic, topic);
    assert_eq!(env.sender, a.addr);
    let stray = next_event(&mut c.rx, Duration::from_secs(1), |e| matches!(e, NetEvent::Gossip { .. })).await;
    assert!(stray.is_none(), "C never joined the topic but received gossip");
}

#[tokio::test(flavor = "multi_thread")]
async fn envelopes_from_unknown_or_forged_or_stale_senders_never_reach_the_application() {
    let w = World::new();
    let mut a = w.node(41, vec![]).await;
    let b = w.node(42, vec![]).await;
    // A knows B's address, but B's key is not learned on A: its envelopes must be refused.
    let a_addr = loopback_addr(&a).await;
    b.net.register_peer(a.addr, a.net.local_peer_id(), vec![a_addr]);
    b.net.learn_peer(&a.cert, &w.issuer_cert, &HashSet::new()).unwrap();
    let pool = Hash32([7; 32]);

    // 1. a frame outside any channel, from a sender A has never seen, gets a plain refusal and no event
    let mut body = vec![0u8];
    body.extend_from_slice(&bitmesh_contracts::encode_frame(&heartbeat(&w, &b, 1, pool)));
    let reply = b.net.exchange_raw_for_test(&a.addr, body).await.unwrap();
    assert_eq!(reply[0], 0, "a refusal outside a channel is plain");
    let envs = bitmesh_network::decode_envelopes(&reply[1..]).unwrap();
    assert_eq!(envs[0].msg_type().unwrap(), MsgType::ErrorMsg);

    // The handshake (first request) teaches A about B; a forged signature inside the channel is still refused.
    b.net.establish(&a.addr).await.unwrap();
    let mut forged = heartbeat(&w, &b, 2, pool);
    forged.signature.0[5] ^= 0xff;
    let r = b.net.send(&a.addr, forged).await;
    assert!(matches!(r, Err(NetError::Refused(_))), "forged signature must be refused, got {r:?}");

    // 3. stale timestamp (older than max offset 30 s)
    let stale = seal_envelope(b.ks.as_ref(), MsgType::Heartbeat, NOW - 60_000, Heartbeat { pool_id: pool, seq: 3 }.as_ssz_bytes());
    let r = b.net.send(&a.addr, stale).await;
    assert!(matches!(r, Err(NetError::Refused(_))), "stale envelope must be refused, got {r:?}");

    assert!(next_event(&mut a.rx, Duration::from_millis(500), |e| matches!(e, NetEvent::Request { .. })).await.is_none(), "a refused envelope reached the application");
    assert!(a.net.stats().envelopes_dropped >= 3, "dropped {}", a.net.stats().envelopes_dropped);

    // A good one still passes.
    let good = heartbeat(&w, &b, 4, pool);
    let (tx, rx) = (b.net.send(&a.addr, good), a.rx.recv());
    let (sent, ev) = tokio::join!(
        async {
            tokio::time::sleep(Duration::from_millis(100)).await;
            tx.await
        },
        async {
            let ev = rx.await;
            if let Some(NetEvent::Request { reply, .. }) = &ev {
                reply.reply(vec![]);
            }
            ev
        }
    );
    assert!(matches!(ev, Some(NetEvent::Request { .. })));
    assert!(sent.is_ok(), "{sent:?}");
}

// ---------------- task 4: secure channel ----------------

#[tokio::test(flavor = "multi_thread")]
async fn the_handshake_gives_both_sides_the_same_mac_key() {
    let w = World::new();
    let a = w.node(51, vec![]).await;
    let b = w.node(52, vec![]).await;
    introduce(&w, &a, &b).await;
    assert!(a.net.session_mac_key(&b.addr).is_none(), "no session before the handshake");
    a.net.establish(&b.addr).await.unwrap();
    let (ka, kb) = (a.net.session_mac_key(&b.addr).unwrap(), b.net.session_mac_key(&a.addr).unwrap());
    assert_eq!(ka, kb);
    assert_ne!(ka, [0u8; 32]);
    assert_eq!((a.net.session_count(), b.net.session_count()), (1, 1));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_sealed_frame_without_a_session_is_refused_and_a_plain_one_too() {
    let w = World::new();
    let a = w.node(53, vec![]).await;
    let b = w.node(54, vec![]).await;
    introduce(&w, &a, &b).await;
    for body in [vec![1u8, 9, 9, 9], vec![0u8, 1, 2, 3]] {
        let reply = b.net.exchange_raw_for_test(&a.addr, body).await.unwrap();
        assert_eq!(reply[0], 0, "refusal is plain");
        let envs = bitmesh_network::decode_envelopes(&reply[1..]).unwrap();
        assert_eq!(envs[0].msg_type().unwrap(), MsgType::ErrorMsg);
    }
    assert_eq!(a.net.session_count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_with_a_revoked_certificate_is_refused() {
    let w = World::new();
    let a = w.node(55, vec![]).await;
    let b = w.node(56, vec![]).await;
    introduce(&w, &a, &b).await;
    a.net.peer_keys().set_revoked(HashSet::from([b.addr]));
    let r = b.net.establish(&a.addr).await;
    assert!(matches!(r, Err(NetError::Refused(_))), "got {r:?}");
    assert_eq!((a.net.session_count(), b.net.session_count()), (0, 0));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_with_an_expired_certificate_is_refused() {
    let w = World::new();
    let a = w.node(57, vec![]).await;
    let b = w.node_with(58, vec![], NOW + 5_000, 1000, 600).await;
    introduce(&w, &a, &b).await;
    w.clock.advance(10_000); // B's certificate has now run out
    let r = b.net.establish(&a.addr).await;
    assert!(matches!(r, Err(NetError::Refused(_))), "got {r:?}");
    assert_eq!(a.net.session_count(), 0);
}

#[tokio::test(flavor = "multi_thread")]
async fn tampered_ciphertext_closes_the_session() {
    let w = World::new();
    let mut a = w.node(59, vec![]).await;
    let b = w.node(60, vec![]).await;
    introduce(&w, &a, &b).await;
    b.net.establish(&a.addr).await.unwrap();
    assert_eq!(a.net.session_count(), 1);
    let mut junk = vec![1u8];
    junk.extend_from_slice(&[7u8; 64]); // right kind byte, not a valid ciphertext
    let reply = b.net.exchange_raw_for_test(&a.addr, junk).await.unwrap();
    assert_eq!(reply[0], 0, "the refusal is plain: the session is gone");
    assert_eq!(a.net.session_count(), 0, "the responder closed the session");
    assert!(next_event(&mut a.rx, Duration::from_millis(300), |e| matches!(e, NetEvent::Request { .. })).await.is_none());
}

#[tokio::test(flavor = "multi_thread")]
async fn traffic_keeps_flowing_across_message_count_and_time_rekeys() {
    let w = World::new();
    let mut a = w.node_with(61, vec![], NOW + 1_000_000_000, 3, 600).await;
    let b = w.node_with(62, vec![], NOW + 1_000_000_000, 3, 600).await;
    introduce(&w, &a, &b).await;
    let pool = Hash32([8; 32]);
    let a_ks = a.ks.clone();
    let clock = w.clock.clone();
    let server = tokio::spawn(async move {
        while let Some(ev) = a.rx.recv().await {
            if let NetEvent::Request { reply, .. } = ev {
                let env = seal_envelope(a_ks.as_ref(), MsgType::Heartbeat, clock.now_ms(), Heartbeat { pool_id: Hash32([8; 32]), seq: 1 }.as_ssz_bytes());
                reply.reply(vec![env]);
            }
        }
    });
    for i in 0..10u64 {
        let got = b.net.request(&a.addr, heartbeat(&w, &b, i, pool)).await.unwrap();
        assert_eq!(got.len(), 1, "request {i}");
    }
    w.clock.advance(601_000); // past channel.rekey_seconds, but inside certificate validity
    for i in 10..14u64 {
        let got = b.net.request(&a.addr, heartbeat(&w, &b, i, pool)).await.unwrap();
        assert_eq!(got.len(), 1, "request {i} after the time rekey");
    }
    assert_eq!(b.net.session_count(), 1, "one session carried everything");
    server.abort();
}

#[tokio::test(flavor = "multi_thread")]
async fn control_gossip_is_only_accepted_from_peers_with_a_channel() {
    let w = World::new();
    let a = w.node(71, vec![]).await;
    let mut b = w.node(72, vec![]).await;
    introduce(&w, &a, &b).await;
    a.net.dial(loopback_addr(&b).await);
    let pool = Hash32([9; 32]);
    let topic = Topic::Control(pool);
    a.net.join_topic(topic.clone());
    b.net.join_topic(topic.clone());
    // No channel yet: B must drop A's control gossip however often A publishes.
    for seq in 0..8u64 {
        let _ = a.net.publish(topic.clone(), heartbeat(&w, &a, seq, pool));
        tokio::time::sleep(Duration::from_millis(300)).await;
    }
    assert!(next_event(&mut b.rx, Duration::from_millis(300), |e| matches!(e, NetEvent::Gossip { .. })).await.is_none(), "control gossip crossed without a channel");
    a.net.establish(&b.addr).await.unwrap();
    let mut got = None;
    for seq in 100..140u64 {
        let _ = a.net.publish(topic.clone(), heartbeat(&w, &a, seq, pool));
        got = next_event(&mut b.rx, Duration::from_millis(500), |e| matches!(e, NetEvent::Gossip { .. })).await;
        if got.is_some() {
            break;
        }
    }
    assert!(got.is_some(), "control gossip did not arrive after the channel was established");
}

// ---- decision 0005: requests and replies have their own counter streams ----
/// Answers every request with a heartbeat after a short pause, so replies and the node's own requests overlap.
fn spawn_echo(w: &World, node: &Node, mut rx: Receiver<NetEvent>) -> tokio::task::JoinHandle<()> {
    let (ks, clock) = (node.ks.clone(), w.clock.clone());
    tokio::spawn(async move {
        while let Some(ev) = rx.recv().await {
            if let NetEvent::Request { reply, .. } = ev {
                let (ks, clock) = (ks.clone(), clock.clone());
                tokio::spawn(async move {
                    tokio::time::sleep(Duration::from_millis(3)).await;
                    let env = seal_envelope(ks.as_ref(), MsgType::Heartbeat, clock.now_ms(), Heartbeat { pool_id: Hash32([7; 32]), seq: 0 }.as_ssz_bytes());
                    reply.reply(vec![env]);
                });
            }
        }
    })
}

#[tokio::test(flavor = "multi_thread")]
async fn two_peers_can_send_each_other_requests_at_the_same_time() {
    let w = World::new();
    let (mut a, mut b) = (w.node(41, vec![]).await, w.node(42, vec![]).await);
    introduce(&w, &a, &b).await;
    a.net.dial(loopback_addr(&b).await);
    b.net.dial(loopback_addr(&a).await);
    a.net.establish(&b.addr).await.unwrap(); // one handshake, then traffic both ways on the one session
    let (arx, brx) = (std::mem::replace(&mut a.rx, tokio::sync::mpsc::channel(1).1), std::mem::replace(&mut b.rx, tokio::sync::mpsc::channel(1).1));
    let _ea = spawn_echo(&w, &a, arx);
    let _eb = spawn_echo(&w, &b, brx);
    let (a, b) = (Arc::new(a), Arc::new(b));
    let run = |from: Arc<Node>, to: Arc<Node>, w_clock: Arc<ManualClock>| {
        tokio::spawn(async move {
            for seq in 0..40u64 {
                let env = seal_envelope(from.ks.as_ref(), MsgType::Heartbeat, w_clock.now_ms(), Heartbeat { pool_id: Hash32([6; 32]), seq }.as_ssz_bytes());
                if let Err(e) = from.net.request(&to.addr, env).await {
                    return Err(format!("request {seq}: {e}"));
                }
            }
            Ok(())
        })
    };
    let (x, y) = (run(a.clone(), b.clone(), w.clock.clone()), run(b.clone(), a.clone(), w.clock.clone()));
    let (x, y) = (x.await.unwrap(), y.await.unwrap());
    assert_eq!(x, Ok(()), "A -> B");
    assert_eq!(y, Ok(()), "B -> A");
}

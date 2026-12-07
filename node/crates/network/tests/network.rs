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
        let ks = Arc::new(SoftwareKeyStore::from_secrets([seed; 32], [seed + 100; 32]));
        let cert = self.issuer.device_cert(ks.as_ref(), NOW - 1000, NOW + 1_000_000_000);
        let mut cfg = NetConfig::new(self.anchor(), self.clock.clone(), 30_000);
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

    // 1. unknown sender
    let r = b.net.send(&a.addr, heartbeat(&w, &b, 1, pool)).await;
    assert!(matches!(r, Err(NetError::Refused(_))), "unknown sender must be refused, got {r:?}");

    // A learns B; now a forged signature must still be refused.
    a.net.learn_peer(&b.cert, &w.issuer_cert, &HashSet::new()).unwrap();
    let mut forged = heartbeat(&w, &b, 2, pool);
    forged.signature.0[5] ^= 0xff;
    let r = b.net.send(&a.addr, forged).await;
    assert!(matches!(r, Err(NetError::Refused(_))), "forged signature must be refused, got {r:?}");

    // 3. stale timestamp (older than max offset 30 s)
    let stale = seal_envelope(b.ks.as_ref(), MsgType::Heartbeat, NOW - 60_000, Heartbeat { pool_id: pool, seq: 3 }.as_ssz_bytes());
    let r = b.net.send(&a.addr, stale).await;
    assert!(matches!(r, Err(NetError::Refused(_))), "stale envelope must be refused, got {r:?}");

    assert!(next_event(&mut a.rx, Duration::from_millis(500), |e| matches!(e, NetEvent::Request { .. })).await.is_none(), "a refused envelope reached the application");
    assert!(a.net.stats().envelopes_dropped >= 3);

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

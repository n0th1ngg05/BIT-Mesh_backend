//! Phase 10, task 4: the relay transport, tested against a loopback fake relay (no radio): two transports whose host links are
//! wired to each other the way two paired relays would deliver messages.
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bitmesh_auth::certs::TrustAnchor;
use bitmesh_auth::seal_envelope;
use bitmesh_auth::standins::{SoftwareKeyStore, TestIssuer};
use bitmesh_auth::KeyStore;
use bitmesh_contracts::{Address, Clock, DeviceCertificate, Envelope, Hash32, Heartbeat, IssuerCertificate, ManualClock, MsgType, NetError};
use bitmesh_network::relay::slip::{slip_encode, HostFrame, HostKind, SlipDecoder};
use bitmesh_network::relay::{carried, RelayTransport, CARRIED_TYPES, MAX_MESSAGE};
use bitmesh_network::{Libp2pNetwork, NetConfig, NetEvent, Network};
use ssz::{Decode, Encode};
use tokio::sync::mpsc::Receiver;

const NOW: u64 = 1_800_000_000_000;

type Slot = Arc<Mutex<Option<Arc<RelayTransport>>>>;

/// A pair of transports joined by a fake pair of relays. `drop_all` makes the air lossy.
struct FakeAir {
    a: Arc<RelayTransport>,
    b: Arc<RelayTransport>,
    drop_all: Arc<AtomicBool>,
}

fn side(my_relay: u16, other: Slot, drop_all: Arc<AtomicBool>) -> Arc<RelayTransport> {
    let decoder = Mutex::new(SlipDecoder::new(4096));
    RelayTransport::external(move |bytes| {
        for raw in decoder.lock().unwrap().push(&bytes) {
            let f = HostFrame::decode(&raw).map_err(|e| format!("{e:?}"))?;
            assert_eq!(f.kind, HostKind::Send, "the host only ever sends Send frames");
            if drop_all.load(Ordering::SeqCst) {
                continue;
            }
            // the receiving relay delivers with the sender in dst_relay (OPEN-108)
            let deliver = HostFrame { kind: HostKind::Deliver, dst_relay: my_relay, data: f.data }.encode();
            if let Some(t) = other.lock().unwrap().as_ref() {
                t.feed(&slip_encode(&deliver));
            }
        }
        Ok(())
    })
}

fn air(relay_a: u16, relay_b: u16) -> FakeAir {
    let (sa, sb): (Slot, Slot) = Default::default();
    let drop_all = Arc::new(AtomicBool::new(false));
    let a = side(relay_a, sb.clone(), drop_all.clone());
    let b = side(relay_b, sa.clone(), drop_all.clone());
    *sa.lock().unwrap() = Some(a.clone());
    *sb.lock().unwrap() = Some(b.clone());
    FakeAir { a, b, drop_all }
}

async fn echo(t: Arc<RelayTransport>, suffix: &'static [u8]) {
    let mut rx = t.take_incoming().expect("incoming");
    while let Some(req) = rx.recv().await {
        let mut body = req.body.clone();
        body.extend_from_slice(suffix);
        t.respond(req.from_relay, req.corr, &body).unwrap();
    }
}

#[tokio::test]
async fn a_request_crosses_the_air_and_the_answer_comes_back() {
    let w = air(1, 2);
    tokio::spawn(echo(w.b.clone(), b"-pong"));
    let reply = w.a.request(2, b"ping", Duration::from_secs(2)).await.unwrap();
    assert_eq!(reply, b"ping-pong");
    let (sa, sb) = (w.a.stats(), w.b.stats());
    assert_eq!((sa.messages_sent, sa.messages_received), (1, 1));
    assert_eq!((sb.messages_sent, sb.messages_received), (1, 1));
    assert_eq!(sa.bytes_sent, 5 + 4, "five bytes of relay header plus the body");
    assert_eq!(sa.bytes_received, 5 + 9);
}

#[tokio::test]
async fn concurrent_requests_get_their_own_answers() {
    let w = air(1, 2);
    tokio::spawn(echo(w.b.clone(), b"!"));
    let calls = (0..20u8).map(|i| {
        let a = w.a.clone();
        tokio::spawn(async move { (i, a.request(2, &[i; 3], Duration::from_secs(2)).await) })
    });
    for c in calls {
        let (i, r) = c.await.unwrap();
        assert_eq!(r.unwrap(), vec![i, i, i, b'!']);
    }
}

#[tokio::test]
async fn nobody_answering_is_a_timeout_and_a_lossy_air_is_too() {
    let w = air(1, 2);
    let _unanswered = w.b.take_incoming(); // keep the queue open, never answer
    assert_eq!(w.a.request(2, b"x", Duration::from_millis(150)).await, Err(NetError::Timeout));
    w.drop_all.store(true, Ordering::SeqCst);
    tokio::spawn(echo(w.b.clone(), b""));
    assert_eq!(w.a.request(2, b"x", Duration::from_millis(150)).await, Err(NetError::Timeout));
}

#[tokio::test]
async fn a_message_too_big_for_the_relay_is_refused_before_sending() {
    let w = air(1, 2);
    let err = w.a.request(2, &vec![0u8; MAX_MESSAGE], Duration::from_millis(100)).await.unwrap_err();
    assert!(matches!(err, NetError::BadFrame(_)), "{err:?}");
    assert_eq!(w.a.stats().messages_sent, 0);
    // exactly at the limit still goes
    tokio::spawn(echo(w.b.clone(), b""));
    let body = vec![7u8; MAX_MESSAGE - 5];
    assert_eq!(w.a.request(2, &body, Duration::from_secs(2)).await.unwrap(), body);
}

#[tokio::test]
async fn a_failing_host_link_is_unreachable_and_a_closed_transport_is_closed() {
    let t = RelayTransport::external(|_| Err("cable unplugged".into()));
    assert!(matches!(t.request(2, b"x", Duration::from_millis(50)).await, Err(NetError::Unreachable(_))));
    t.close();
    assert_eq!(t.request(2, b"x", Duration::from_millis(50)).await, Err(NetError::Closed));
}

#[tokio::test]
async fn bytes_can_arrive_in_any_pieces_and_noise_is_counted_not_fatal() {
    let t = RelayTransport::external(|_| Ok(()));
    let mut rx = t.take_incoming().unwrap();
    assert!(t.take_incoming().is_none(), "there is one receiver of inbound requests");
    let msg = {
        let mut d = vec![0u8]; // request
        d.extend(7u32.to_be_bytes());
        d.extend(b"hello");
        slip_encode(&HostFrame { kind: HostKind::Deliver, dst_relay: 9, data: d }.encode())
    };
    for b in &msg {
        t.feed(&[*b]); // one byte at a time
    }
    let req = rx.recv().await.unwrap();
    assert_eq!((req.from_relay, req.corr, req.body.as_slice()), (9, 7, &b"hello"[..]));
    t.feed(&slip_encode(&[9, 9])); // a host frame too short to mean anything
    t.feed(&slip_encode(&HostFrame { kind: HostKind::Deliver, dst_relay: 1, data: vec![5; 3] }.encode())); // too short for a relay message
    t.feed(&slip_encode(&HostFrame { kind: HostKind::Status, dst_relay: 0, data: vec![3, 0, 0, 0, 1] }.encode()));
    t.feed(&slip_encode(&HostFrame { kind: HostKind::Status, dst_relay: 0, data: vec![4, 0, 0, 0, 2] }.encode()));
    let s = t.stats();
    assert_eq!((s.bad_host_frames, s.acks, s.send_failures), (2, 1, 1));
}

#[test]
fn exactly_the_eight_listed_types_are_carried() {
    let want: HashSet<u8> = [9, 10, 11, 34, 17, 7, 8, 21].into();
    let got: HashSet<u8> = CARRIED_TYPES.iter().map(|t| t.code()).collect();
    assert_eq!(got, want);
    for t in MsgType::ALL {
        assert_eq!(carried(*t), want.contains(&t.code()), "{t:?}");
    }
}

// ---------- through Libp2pNetwork ----------

struct Node {
    net: Arc<Libp2pNetwork>,
    rx: Option<Receiver<NetEvent>>,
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

    async fn node(&self, seed: u8) -> Node {
        let ks = Arc::new(SoftwareKeyStore::from_secrets([seed; 32], [seed + 100; 32]));
        let cert = self.issuer.device_cert(ks.as_ref(), NOW - 1000, NOW + 1_000_000_000);
        let anchor = TrustAnchor { root_key: self.issuer.root_key() };
        let mut cfg = NetConfig::new(anchor, self.clock.clone(), 30_000, cert.clone(), self.issuer_cert.clone(), 1000, 600);
        cfg.enable_mdns = false;
        cfg.enable_quic = false;
        cfg.request_timeout = Duration::from_secs(3);
        let (net, rx) = Libp2pNetwork::start(cfg, ks.clone()).await.unwrap();
        let addr = ks.address();
        Node { net: Arc::new(net), rx: Some(rx), ks, cert, addr }
    }

    fn know(&self, a: &Node, b: &Node) {
        let none = HashSet::new();
        a.net.learn_peer(&b.cert, &self.issuer_cert, &none).unwrap();
        b.net.learn_peer(&a.cert, &self.issuer_cert, &none).unwrap();
    }

    fn heartbeat(&self, from: &Node, seq: u64) -> Envelope {
        seal_envelope(from.ks.as_ref(), MsgType::Heartbeat, self.clock.now_ms(), Heartbeat { pool_id: Hash32([5; 32]), seq }.as_ssz_bytes())
    }
}

impl Node {
    /// Answers every request with a heartbeat whose sequence number is the request's plus one.
    fn serve_heartbeats(&mut self, clock: Arc<ManualClock>) {
        let mut rx = self.rx.take().expect("already serving");
        let ks = self.ks.clone();
        tokio::spawn(async move {
            while let Some(ev) = rx.recv().await {
                if let NetEvent::Request { env, reply, .. } = ev {
                    let hb = Heartbeat::from_ssz_bytes(env.payload.as_slice()).expect("a heartbeat");
                    let out = seal_envelope(ks.as_ref(), MsgType::Heartbeat, clock.now_ms(), Heartbeat { pool_id: hb.pool_id, seq: hb.seq + 1 }.as_ssz_bytes());
                    reply.reply(vec![out]);
                }
            }
        });
    }
}

fn seq_of(envs: &[Envelope]) -> u64 {
    assert_eq!(envs.len(), 1);
    Heartbeat::from_ssz_bytes(envs[0].payload.as_slice()).unwrap().seq
}

#[tokio::test(flavor = "multi_thread")]
async fn a_peer_known_only_by_its_relay_is_reached_through_the_relay_with_a_secure_channel() {
    let w = World::new();
    let (a, mut b) = (w.node(31).await, w.node(32).await);
    w.know(&a, &b);
    let link = air(100, 200);
    a.net.attach_relay(link.a.clone());
    b.net.attach_relay(link.b.clone());
    a.net.register_relay(b.addr, 200);
    b.net.register_relay(a.addr, 100);
    b.serve_heartbeats(w.clock.clone());

    assert!(a.net.uses_relay(&b.addr));
    let reply = a.net.request(&b.addr, w.heartbeat(&a, 41)).await.unwrap();
    assert_eq!(seq_of(&reply), 42);
    assert_eq!(a.net.session_count(), 1, "the handshake ran over the relay");
    assert!(a.net.session_mac_key(&b.addr).is_some());
    // hello 1, hello 3 and the request itself went out; each got an answer
    let s = a.net.relay_stats().unwrap();
    assert_eq!((s.messages_sent, s.messages_received), (3, 3));
    assert_eq!(a.net.stats().bytes_sent, 0, "nothing went over IP");
    // a second request reuses the session
    let reply = a.net.request(&b.addr, w.heartbeat(&a, 50)).await.unwrap();
    assert_eq!(seq_of(&reply), 51);
    assert_eq!(a.net.relay_stats().unwrap().messages_sent, 4);
}

#[tokio::test(flavor = "multi_thread")]
async fn when_the_ip_route_fails_the_request_falls_back_to_the_relay_and_ip_returns_on_fresh_information() {
    let w = World::new();
    let (a, mut b) = (w.node(33).await, w.node(34).await);
    w.know(&a, &b);
    let link = air(1, 2);
    a.net.attach_relay(link.a.clone());
    b.net.attach_relay(link.b.clone());
    b.serve_heartbeats(w.clock.clone());
    // B's directory entry: a dead IP address and a relay
    let dead = "/ip4/127.0.0.1/tcp/1".to_string();
    a.net.register_directory_entries(b.addr, b.net.local_peer_id(), &[dead.clone(), "/bitmesh-relay/2".to_string()]);
    b.net.register_relay(a.addr, 1);
    assert!(!a.net.uses_relay(&b.addr), "the IP route is tried first");

    let reply = a.net.request(&b.addr, w.heartbeat(&a, 1)).await.unwrap();
    assert_eq!(seq_of(&reply), 2);
    assert!(a.net.uses_relay(&b.addr));
    assert!(a.net.relay_stats().unwrap().messages_sent >= 3);

    // fresh directory information (here: an address without a relay entry) puts the IP route first again
    a.net.register_directory_entries(b.addr, b.net.local_peer_id(), &[dead]);
    assert!(!a.net.uses_relay(&b.addr), "fresh IP information clears the relay route");
}

#[tokio::test(flavor = "multi_thread")]
async fn message_types_the_relay_does_not_carry_are_refused_before_reaching_it() {
    let w = World::new();
    let (a, b) = (w.node(35).await, w.node(36).await);
    w.know(&a, &b);
    let link = air(1, 2);
    a.net.attach_relay(link.a.clone());
    a.net.register_relay(b.addr, 2);
    let beacon = seal_envelope(a.ks.as_ref(), MsgType::TimeBeacon, w.clock.now_ms(), vec![0; 16]);
    let err = a.net.request(&b.addr, beacon).await.unwrap_err();
    assert!(matches!(err, NetError::Refused(_)), "{err:?}");
    assert_eq!(a.net.relay_stats().unwrap().messages_sent, 0, "not even a handshake went out");
}

#[tokio::test(flavor = "multi_thread")]
async fn a_lost_air_is_a_timeout_and_the_next_try_works_when_the_air_returns() {
    let w = World::new();
    let (a, mut b) = (w.node(37).await, w.node(38).await);
    w.know(&a, &b);
    let link = air(1, 2);
    a.net.attach_relay(link.a.clone());
    b.net.attach_relay(link.b.clone());
    a.net.register_relay(b.addr, 2);
    b.net.register_relay(a.addr, 1);
    b.serve_heartbeats(w.clock.clone());
    link.drop_all.store(true, Ordering::SeqCst);
    let err = a.net.request(&b.addr, w.heartbeat(&a, 1)).await.unwrap_err();
    assert!(matches!(err, NetError::Timeout), "{err:?}");
    link.drop_all.store(false, Ordering::SeqCst);
    let reply = a.net.request(&b.addr, w.heartbeat(&a, 7)).await.unwrap();
    assert_eq!(seq_of(&reply), 8);
}

//! Phase 4, task 5: the testbench condition layer, tested over an in-memory `Network` and `CentralLink`.
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bitmesh_auth::seal_envelope;
use bitmesh_auth::standins::SoftwareKeyStore;
use bitmesh_auth::KeyStore;
use bitmesh_contracts::{Address, CentralLink, Envelope, Hash32, Heartbeat, MsgType, NetError};
use bitmesh_network::conditions::{ConditionError, ConditionedCentral, ConditionedNetwork, Conditions, ConditionsHandle};
use bitmesh_network::{NetEvent, Network, Topic};
use ssz::Encode;
use tokio::sync::mpsc;

fn addr(i: u8) -> Address {
    SoftwareKeyStore::from_secrets([i; 32], [i + 100; 32]).address()
}

fn env(i: u8) -> Envelope {
    let ks = SoftwareKeyStore::from_secrets([i; 32], [i + 100; 32]);
    seal_envelope(&ks, MsgType::Heartbeat, 1_800_000_000_000, Heartbeat { pool_id: Hash32([1; 32]), seq: 1 }.as_ssz_bytes())
}

/// Counts what reaches it; `inject` plays inbound events.
#[derive(Default)]
struct Fake {
    requests: AtomicUsize,
    sends: AtomicUsize,
    published: AtomicUsize,
    subs: Mutex<Vec<mpsc::Sender<NetEvent>>>,
}

impl Fake {
    async fn inject(&self, e: NetEvent) {
        let subs = self.subs.lock().unwrap().clone();
        for s in subs {
            s.send(e.clone()).await.unwrap();
        }
    }
}

#[async_trait]
impl Network for Fake {
    async fn request(&self, _to: &Address, _env: Envelope) -> Result<Vec<Envelope>, NetError> {
        self.requests.fetch_add(1, Ordering::SeqCst);
        Ok(vec![])
    }
    async fn send(&self, _to: &Address, _env: Envelope) -> Result<(), NetError> {
        self.sends.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn publish(&self, _topic: Topic, _env: Envelope) -> Result<(), NetError> {
        self.published.fetch_add(1, Ordering::SeqCst);
        Ok(())
    }
    fn session_mac_key(&self, _peer: &Address) -> Option<[u8; 32]> {
        Some([7; 32])
    }
    fn subscribe(&self) -> mpsc::Receiver<NetEvent> {
        let (tx, rx) = mpsc::channel(64);
        self.subs.lock().unwrap().push(tx);
        rx
    }
}

struct FakeCentral {
    calls: AtomicUsize,
}

#[async_trait]
impl CentralLink for FakeCentral {
    async fn health(&self) -> Result<u32, NetError> {
        Ok(12)
    }
    async fn call(&self, env: Envelope) -> Result<Envelope, NetError> {
        self.calls.fetch_add(1, Ordering::SeqCst);
        Ok(env)
    }
}

fn handle(json: &str) -> ConditionsHandle {
    ConditionsHandle::new(serde_json::from_str::<Conditions>(json).unwrap())
}

/// Node 0 under test; peers 1, 2, 3 are nodes with indexes 1, 2, 3.
fn layer(json: &str) -> (Arc<Fake>, ConditionedNetwork<Fake>, ConditionsHandle) {
    let fake = Arc::new(Fake::default());
    let h = handle(json);
    let net = ConditionedNetwork::new(true, fake.clone(), 0, h.clone(), 42).unwrap();
    for i in 0..4u8 {
        net.register_node(addr(i + 1), i as usize);
    }
    (fake, net, h)
}

// node 0's own address is addr(1); peers: addr(2) = index 1, addr(3) = index 2, addr(4) = index 3.

#[test]
fn the_masters_example_json_parses_and_missing_parts_default() {
    let c: Conditions = serde_json::from_str(
        r#"{"central_reachable":{"*":true,"2":false},"delay_ms":50,"jitter_ms":10,"loss_pct":5,
            "partitions":[[0,1],[2,3]],"battery":{"1":80},"offline_nodes":[3]}"#,
    )
    .unwrap();
    assert!(c.central_ok(0) && !c.central_ok(2));
    assert_eq!((c.delay_ms, c.jitter_ms, c.loss_pct), (50, 10, 5));
    assert!(c.partitioned(0, 2) && !c.partitioned(0, 1));
    assert_eq!(c.battery_of(1), Some(80));
    assert_eq!(c.battery_of(0), None);
    assert!(c.offline(3) && !c.offline(0));
    let empty: Conditions = serde_json::from_str("{}").unwrap();
    assert!(empty.central_ok(5) && !empty.offline(0) && !empty.partitioned(0, 1));
}

#[tokio::test]
async fn partitioned_peers_cannot_exchange() {
    let (fake, net, _h) = layer(r#"{"partitions":[[0,1],[2,3]]}"#);
    // same side: fine
    assert!(net.request(&addr(2), env(1)).await.is_ok());
    // other side: lost on the way out
    assert!(matches!(net.request(&addr(3), env(1)).await, Err(NetError::Timeout)));
    assert!(matches!(net.send(&addr(4), env(1)).await, Err(NetError::Timeout)));
    assert_eq!(fake.requests.load(Ordering::SeqCst), 1);
    assert_eq!(fake.sends.load(Ordering::SeqCst), 0);
    // inbound: an event from the far side never reaches the application, one from the near side does
    let mut rx = net.subscribe();
    fake.inject(NetEvent::Gossip { topic: Topic::Discovery, env: env(3) }).await;
    fake.inject(NetEvent::Gossip { topic: Topic::Discovery, env: env(2) }).await;
    let got = tokio::time::timeout(Duration::from_secs(1), rx.recv()).await.unwrap().unwrap();
    match got {
        NetEvent::Gossip { env: e, .. } => assert_eq!(e.sender, addr(2)),
        other => panic!("{other:?}"),
    }
    assert!(tokio::time::timeout(Duration::from_millis(200), rx.recv()).await.is_err(), "the far-side event leaked through");
}

#[tokio::test]
async fn full_loss_drops_everything_and_zero_loss_nothing() {
    let (fake, net, h) = layer(r#"{"loss_pct":100}"#);
    for _ in 0..5 {
        assert!(net.request(&addr(2), env(1)).await.is_err());
        assert!(net.send(&addr(2), env(1)).await.is_err());
        net.publish(Topic::Discovery, env(1)).unwrap();
    }
    tokio::time::sleep(Duration::from_millis(100)).await;
    assert_eq!((fake.requests.load(Ordering::SeqCst), fake.sends.load(Ordering::SeqCst), fake.published.load(Ordering::SeqCst)), (0, 0, 0));
    let mut rx = net.subscribe();
    fake.inject(NetEvent::Gossip { topic: Topic::Discovery, env: env(2) }).await;
    assert!(tokio::time::timeout(Duration::from_millis(200), rx.recv()).await.is_err());
    h.set(Conditions::default());
    assert!(net.request(&addr(2), env(1)).await.is_ok());
    fake.inject(NetEvent::Gossip { topic: Topic::Discovery, env: env(2) }).await;
    assert!(tokio::time::timeout(Duration::from_secs(1), rx.recv()).await.unwrap().is_some());
}

#[tokio::test]
async fn partial_loss_is_repeatable_for_one_seed() {
    async fn run(seed: u64) -> Vec<bool> {
        let fake = Arc::new(Fake::default());
        let net = ConditionedNetwork::new(true, fake, 0, handle(r#"{"loss_pct":50}"#), seed).unwrap();
        let mut out = Vec::new();
        for _ in 0..40 {
            out.push(net.send(&addr(2), env(1)).await.is_ok());
        }
        out
    }
    let (a, b, c) = (run(5).await, run(5).await, run(6).await);
    assert_eq!(a, b);
    assert_ne!(a, c);
    let passed = a.iter().filter(|x| **x).count();
    assert!((8..=32).contains(&passed), "50% loss let {passed} of 40 through");
}

#[tokio::test]
async fn delay_and_jitter_slow_down_outgoing_traffic() {
    let (_fake, net, _h) = layer(r#"{"delay_ms":150,"jitter_ms":50}"#);
    let t = Instant::now();
    net.request(&addr(2), env(1)).await.unwrap();
    let took = t.elapsed();
    assert!(took >= Duration::from_millis(150), "took {took:?}");
    assert!(took < Duration::from_millis(1000), "took {took:?}");
}

#[tokio::test]
async fn an_offline_node_neither_sends_nor_receives() {
    let (fake, net, h) = layer(r#"{"offline_nodes":[0]}"#);
    assert!(net.request(&addr(2), env(1)).await.is_err());
    let mut rx = net.subscribe();
    fake.inject(NetEvent::Gossip { topic: Topic::Discovery, env: env(2) }).await;
    assert!(tokio::time::timeout(Duration::from_millis(200), rx.recv()).await.is_err());
    // a peer that is offline is silent too
    h.set(serde_json::from_str(r#"{"offline_nodes":[1]}"#).unwrap());
    assert!(net.request(&addr(2), env(1)).await.is_err());
    assert!(net.request(&addr(3), env(1)).await.is_ok());
    assert_eq!(fake.requests.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn session_keys_pass_through_untouched() {
    let (_f, net, _h) = layer("{}");
    assert_eq!(net.session_mac_key(&addr(2)), Some([7; 32]));
}

#[tokio::test]
async fn central_unreachable_flips_health_and_calls_to_errors() {
    let c = Arc::new(FakeCentral { calls: AtomicUsize::new(0) });
    let h = handle(r#"{"central_reachable":{"*":true}}"#);
    let link = ConditionedCentral::new(true, c.clone(), 2, h.clone()).unwrap();
    assert_eq!(link.health().await.unwrap(), 12);
    assert!(link.call(env(1)).await.is_ok());
    // everyone cut off, but node 2 explicitly kept connected
    h.set(serde_json::from_str(r#"{"central_reachable":{"*":false,"2":true}}"#).unwrap());
    assert!(link.health().await.is_ok());
    // node 2 cut off by its own entry
    h.set(serde_json::from_str(r#"{"central_reachable":{"*":true,"2":false}}"#).unwrap());
    assert!(matches!(link.health().await, Err(NetError::Unreachable(_))));
    assert!(matches!(link.call(env(1)).await, Err(NetError::Unreachable(_))));
    assert_eq!(c.calls.load(Ordering::SeqCst), 1, "the cut-off call must not reach central");
    // an offline node cannot reach central either
    h.set(serde_json::from_str(r#"{"offline_nodes":[2]}"#).unwrap());
    assert!(link.health().await.is_err());
}

#[test]
fn production_mode_refuses_to_build_either_wrapper() {
    let h = ConditionsHandle::new(Conditions::default());
    let net = ConditionedNetwork::new(false, Arc::new(Fake::default()), 0, h.clone(), 1);
    assert!(matches!(net, Err(ConditionError::NotTestbench)));
    let central = ConditionedCentral::new(false, Arc::new(FakeCentral { calls: AtomicUsize::new(0) }), 0, h);
    assert!(matches!(central, Err(ConditionError::NotTestbench)));
}

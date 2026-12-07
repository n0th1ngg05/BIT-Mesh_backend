//! Test support for the node runtime: an in-process central server (`FakeCentral`) and a cluster of nodes on an
//! in-memory network with the testbench condition layer.
#![allow(dead_code)]
use std::collections::{HashMap, HashSet};
use std::path::Path;
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bitmesh_app::config::load_config;
use bitmesh_app::mode::Mode;
use bitmesh_app::params::RuntimeParams;
use bitmesh_app::{start_node, NodeDeps, NodeHandle};
use bitmesh_audit::{NullSink, TelemetryEvent, TelemetrySink};
use bitmesh_auth::certs::TrustAnchor;
use bitmesh_auth::standins::{SoftwareKeyStore, TestIssuer};
use bitmesh_auth::{seal_envelope, KeyStore};
use bitmesh_contracts::{
    address_from_key, Address, BalanceCertRequest, BalanceCertResponse, CentralLink, CentralTxReceipt, CentralTxSubmit, Clock, EnrolRequest,
    EnrolResponse, Envelope, ErrorMsg, Hash32, MsgType, NetError, SyncAck, SyncBatch, SyncComplete, SystemClock, DeviceHistory,
};
use bitmesh_network::conditions::{ConditionedCentral, ConditionedNetwork, Conditions, ConditionsHandle};
use bitmesh_network::mem::{MemHub, MemNetwork};
use bitmesh_storage::SqliteStore;
use bitmesh_sync::ChallengeSource;
use rand::rngs::StdRng;
use rand::SeedableRng;
use ssz::{Decode, Encode};
use tokio_util::sync::CancellationToken;

pub const INITIAL_BALANCE: u64 = 1_000_000;

/// Central stand-in: enrols devices, keeps balances, answers balance certificate requests and central transactions.
pub struct FakeCentral {
    issuer: TestIssuer,
    signer: SoftwareKeyStore,
    keystores: Mutex<HashMap<Address, Arc<SoftwareKeyStore>>>,
    accounts: Mutex<HashMap<Address, (u64, u64)>>,
    pub issued: Mutex<u64>,
    /// Phase 5: what the fake central keeps from pool syncs.
    locked: Mutex<HashSet<Address>>,
    pub batches: Mutex<Vec<SyncBatch>>,
    pub completes: Mutex<Vec<SyncComplete>>,
    pub histories: Mutex<Vec<DeviceHistory>>,
    applied: Mutex<HashSet<Hash32>>,
}

impl FakeCentral {
    pub fn new() -> Arc<FakeCentral> {
        let mut rng = StdRng::seed_from_u64(99);
        Arc::new(FakeCentral {
            issuer: TestIssuer::new(&mut rng),
            signer: SoftwareKeyStore::generate(&mut rng),
            keystores: Mutex::new(HashMap::new()),
            accounts: Mutex::new(HashMap::new()),
            issued: Mutex::new(0),
            locked: Mutex::new(HashSet::new()),
            batches: Mutex::new(vec![]),
            completes: Mutex::new(vec![]),
            histories: Mutex::new(vec![]),
            applied: Mutex::new(HashSet::new()),
        })
    }

    pub fn anchor(&self) -> TrustAnchor {
        TrustAnchor { root_key: self.issuer.root_key() }
    }

    pub fn register(&self, ks: Arc<SoftwareKeyStore>) {
        self.keystores.lock().unwrap().insert(ks.address(), ks);
    }

    pub fn balance_of(&self, a: &Address) -> Option<u64> {
        self.accounts.lock().unwrap().get(a).map(|x| x.0)
    }

    fn issuer_cert(&self) -> bitmesh_contracts::IssuerCertificate {
        self.issuer.issuer_cert(0, u64::MAX / 4)
    }

    fn balance_cert(&self, a: Address) -> bitmesh_contracts::BalanceCertificate {
        let (balance, nonce) = *self.accounts.lock().unwrap().get(&a).expect("known account");
        let mut n = self.issued.lock().unwrap();
        *n += 1;
        let in_pool = self.locked.lock().unwrap().contains(&a);
        self.issuer.balance_cert(a, balance, nonce, SystemClock.now_ms() + *n, in_pool, vec![])
    }

    fn reply(&self, t: MsgType, payload: Vec<u8>) -> Envelope {
        seal_envelope(&self.signer, t, SystemClock.now_ms(), payload)
    }
}

#[async_trait]
impl ChallengeSource for FakeCentral {
    async fn challenge(&self) -> Result<Hash32, NetError> {
        Ok(Hash32([7; 32]))
    }
}

#[async_trait]
impl CentralLink for FakeCentral {
    async fn health(&self) -> Result<u32, NetError> {
        Ok(5)
    }

    async fn call(&self, env: Envelope) -> Result<Envelope, NetError> {
        let t = env.msg_type().map_err(|e| NetError::BadFrame(e.to_string()))?;
        match t {
            MsgType::EnrolRequest => {
                let req = EnrolRequest::from_ssz_bytes(env.payload.as_slice()).map_err(|e| NetError::BadFrame(format!("{e:?}")))?;
                let addr = address_from_key(&req.signing_key);
                let ks = self.keystores.lock().unwrap().get(&addr).cloned().ok_or_else(|| NetError::Refused("unknown device".into()))?;
                let now = SystemClock.now_ms();
                let device_cert = self.issuer.device_cert(ks.as_ref(), 0, now + 86_400_000 * 365);
                self.accounts.lock().unwrap().entry(addr).or_insert((INITIAL_BALANCE, 0));
                let resp = EnrolResponse { device_cert, issuer_cert: self.issuer_cert(), balance_cert: self.balance_cert(addr) };
                Ok(self.reply(MsgType::EnrolResponse, resp.as_ssz_bytes()))
            }
            MsgType::BalanceCertRequest => {
                let req = BalanceCertRequest::from_ssz_bytes(env.payload.as_slice()).map_err(|e| NetError::BadFrame(format!("{e:?}")))?;
                let resp = BalanceCertResponse { balance_cert: self.balance_cert(req.address), issuer_cert: self.issuer_cert() };
                Ok(self.reply(MsgType::BalanceCertResponse, resp.as_ssz_bytes()))
            }
            MsgType::CentralTxSubmit => {
                let sub = CentralTxSubmit::from_ssz_bytes(env.payload.as_slice()).map_err(|e| NetError::BadFrame(format!("{e:?}")))?;
                let b = &sub.tx.body;
                let (approved, reason) = {
                    let mut acc = self.accounts.lock().unwrap();
                    let (bal, nonce) = acc.get(&b.sender).copied().unwrap_or((0, 0));
                    if b.nonce != nonce + 1 {
                        (false, 4)
                    } else if bal < b.amount {
                        (false, 6)
                    } else if !acc.contains_key(&b.receiver) {
                        (false, 9)
                    } else {
                        acc.get_mut(&b.sender).unwrap().0 -= b.amount;
                        acc.get_mut(&b.sender).unwrap().1 = b.nonce;
                        acc.get_mut(&b.receiver).unwrap().0 += b.amount;
                        (true, 0)
                    }
                };
                let rc = CentralTxReceipt {
                    tx_id: bitmesh_contracts::tx_id(b),
                    approved,
                    reason,
                    balance_cert: self.balance_cert(b.sender),
                };
                Ok(self.reply(MsgType::CentralTxReceipt, rc.as_ssz_bytes()))
            }
            MsgType::SyncBatch => {
                let b = SyncBatch::from_ssz_bytes(env.payload.as_slice()).map_err(|e| NetError::BadFrame(format!("{e:?}")))?;
                let up_to = b.blocks.last().map(|x| x.height).unwrap_or(b.from_height.saturating_sub(1));
                let pool_id = b.pool_info.pool_id;
                self.locked.lock().unwrap().extend(b.pool_info.members.iter().copied());
                let mut all = self.batches.lock().unwrap();
                if !all.iter().any(|x| x.from_height == b.from_height && x.blocks.len() == b.blocks.len() && !b.blocks.is_empty()) {
                    all.push(b);
                }
                Ok(self.reply(MsgType::SyncAck, SyncAck { pool_id, up_to_height: up_to }.as_ssz_bytes()))
            }
            MsgType::SyncComplete => {
                let done = SyncComplete::from_ssz_bytes(env.payload.as_slice()).map_err(|e| NetError::BadFrame(format!("{e:?}")))?;
                // replay: approved decisions in block order, each once
                let batches = self.batches.lock().unwrap().clone();
                let mut blocks: Vec<_> = batches.iter().flat_map(|b| b.blocks.iter().cloned()).collect();
                blocks.sort_by_key(|b| b.height);
                for d in blocks.iter().flat_map(|b| b.decisions.iter()) {
                    let id = bitmesh_contracts::tx_id(&d.tx.body);
                    if d.approved && self.applied.lock().unwrap().insert(id) {
                        let mut acc = self.accounts.lock().unwrap();
                        let amount = d.tx.body.amount;
                        if let Some(s) = acc.get_mut(&d.tx.body.sender) {
                            s.0 = s.0.saturating_sub(amount);
                            s.1 = d.tx.body.nonce;
                        }
                        if let Some(r) = acc.get_mut(&d.tx.body.receiver) {
                            r.0 += amount;
                        }
                    }
                }
                if let Some(b) = batches.first() {
                    let mut locked = self.locked.lock().unwrap();
                    for m in b.pool_info.members.iter() {
                        locked.remove(m);
                    }
                }
                self.completes.lock().unwrap().push(done);
                Ok(self.reply(MsgType::ErrorMsg, ErrorMsg { code: 0, detail: bitmesh_contracts::ByteList::new(vec![]).unwrap() }.as_ssz_bytes()))
            }
            MsgType::DeviceHistory => {
                let h = DeviceHistory::from_ssz_bytes(env.payload.as_slice()).map_err(|e| NetError::BadFrame(format!("{e:?}")))?;
                self.histories.lock().unwrap().push(h);
                Ok(self.reply(MsgType::ErrorMsg, ErrorMsg { code: 0, detail: bitmesh_contracts::ByteList::new(vec![]).unwrap() }.as_ssz_bytes()))
            }
            _ => Err(NetError::Refused("not supported by the fake".into())),
        }
    }
}

/// Collects telemetry in memory.
#[derive(Default)]
pub struct MemSink(pub Mutex<Vec<TelemetryEvent>>);

#[async_trait]
impl TelemetrySink for MemSink {
    async fn emit(&self, e: TelemetryEvent) {
        self.0.lock().unwrap().push(e);
    }
}

pub struct TestNode {
    pub keys: Arc<SoftwareKeyStore>,
    pub handle: NodeHandle,
    pub dir: tempfile::TempDir,
    pub sink: Arc<MemSink>,
    pub net: Arc<ConditionedNetwork<MemNetwork>>,
}

pub struct Cluster {
    pub nodes: Vec<TestNode>,
    pub central: Arc<FakeCentral>,
    pub cond: ConditionsHandle,
    pub hub: MemHub,
    pub shutdown: CancellationToken,
    pub tune: Arc<dyn Fn(&mut RuntimeParams) + Send + Sync>,
    /// Ten-node clusters are heavy: one at a time, so timing-based assertions do not depend on the other tests.
    _gate: tokio::sync::OwnedMutexGuard<()>,
}

fn gate() -> Arc<tokio::sync::Mutex<()>> {
    static GATE: std::sync::OnceLock<Arc<tokio::sync::Mutex<()>>> = std::sync::OnceLock::new();
    GATE.get_or_init(|| Arc::new(tokio::sync::Mutex::new(()))).clone()
}

pub fn config_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../config")
}

pub fn fast(p: &mut RuntimeParams) {
    p.central_check_ms = 100;
    p.pool.central_failed_checks = 3;
    p.pool.probe_ms = 300;
    p.pool.start_reports = 5;
    p.pool.gather_min_ms = 800;
    p.pool.gather_max_ms = 3000;
    p.pool.gather_extend_ms = 400;
    p.pool.member_settle_ms = 400;
    p.pool.ballot_ms = 3000;
    p.pool.stable_window_ms = 600;
    p.whiteboard.heartbeat_ms = 150;
    p.whiteboard.failover_missed = 3;
    p.whiteboard.vote_deadline_ms = 4000;
    p.whiteboard.validator_failure_ms = 700;
    p.whiteboard.block_interval_ms = 500;
    p.decision_wait_ms = 6000;
    p.repeat_ms = 200;
}

impl Cluster {
    /// `n` enrolled nodes, all with central reachable.
    pub async fn start(n: usize) -> Cluster {
        Self::start_tuned(n, Arc::new(|_| {})).await
    }

    pub async fn start_tuned(n: usize, extra: Arc<dyn Fn(&mut RuntimeParams) + Send + Sync>) -> Cluster {
        let tune: Arc<dyn Fn(&mut RuntimeParams) + Send + Sync> = Arc::new(move |p| {
            fast(p);
            extra(p);
        });
        let mut c = Cluster {
            nodes: vec![],
            central: FakeCentral::new(),
            cond: ConditionsHandle::default(),
            hub: MemHub::new(),
            shutdown: CancellationToken::new(),
            tune,
            _gate: gate().lock_owned().await,
        };
        let mut rng = StdRng::seed_from_u64(5);
        for i in 0..n {
            let ks = Arc::new(SoftwareKeyStore::generate(&mut rng));
            c.central.register(ks.clone());
            let dir = tempfile::tempdir().unwrap();
            let node = c.launch(i, ks, dir, Arc::new(MemSink::default())).await;
            c.nodes.push(node);
        }
        // let every conditioned network know every address (partitions are by node index)
        for a in &c.nodes {
            for (j, b) in c.nodes.iter().enumerate() {
                a.net.register_node(b.keys.address(), j);
            }
        }
        c
    }

    async fn launch(&self, i: usize, ks: Arc<SoftwareKeyStore>, dir: tempfile::TempDir, sink: Arc<MemSink>) -> TestNode {
        let config = load_config(&config_dir(), Mode::Testbench, None).unwrap();
        let mut params = RuntimeParams::from_config(&config).unwrap();
        (self.tune)(&mut params);
        let inner = Arc::new(self.hub.join(ks.address()));
        let net = Arc::new(ConditionedNetwork::new(true, inner, i, self.cond.clone(), 1000 + i as u64).unwrap());
        for (j, b) in self.nodes.iter().enumerate() {
            net.register_node(b.keys.address(), j);
        }
        net.register_node(ks.address(), i);
        let central = Arc::new(ConditionedCentral::new(true, self.central.clone(), i, self.cond.clone()).unwrap());
        let store = SqliteStore::open(&dir.path().join("node.db")).unwrap();
        let cond = self.cond.clone();
        let deps = NodeDeps {
            clock: Arc::new(SystemClock),
            keys: ks.clone(),
            network: net.clone(),
            topics: net.clone(),
            central,
            challenge: self.central.clone(),
            store: Box::new(store),
            telemetry: sink.clone(),
            config,
            params,
            mode: Mode::Testbench,
            index: Some(i),
            anchor: self.central.anchor(),
            battery: Arc::new(move || cond.get().battery_of(i).unwrap_or(100)),
        };
        let handle = start_node(deps, self.shutdown.clone()).await.expect("node starts");
        TestNode { keys: ks, handle, dir, sink, net }
    }

    /// Stop node `i` and start it again on the same data folder and keys.
    pub async fn restart(&mut self, i: usize) {
        self.nodes[i].handle.stop();
        tokio::time::sleep(Duration::from_millis(200)).await;
        let old = &self.nodes[i];
        self.hub.remove(&old.keys.address());
        let ks = old.keys.clone();
        let sink = old.sink.clone();
        let dir = tempfile::TempDir::new_in(old.dir.path().parent().unwrap()).unwrap();
        // keep the old folder's database: copy it over so the data folder is the same content
        let src = old.dir.path().join("node.db");
        std::fs::copy(&src, dir.path().join("node.db")).unwrap();
        let node = self.launch(i, ks, dir, sink).await;
        self.nodes[i] = node;
        for a in &self.nodes {
            for (j, b) in self.nodes.iter().enumerate() {
                a.net.register_node(b.keys.address(), j);
            }
        }
    }

    pub fn set_conditions(&self, c: Conditions) {
        self.cond.set(c);
    }

    pub fn outage(&self) {
        let mut c = self.cond.get();
        c.central_reachable.insert("*".into(), false);
        self.cond.set(c);
    }

    pub fn address(&self, i: usize) -> Address {
        self.nodes[i].keys.address()
    }

    pub async fn wait_for<F: Fn(&[bitmesh_app::NodeStatus]) -> bool>(&self, secs: u64, what: &str, ok: F) -> Vec<bitmesh_app::NodeStatus> {
        let start = Instant::now();
        loop {
            let mut all = vec![];
            for n in &self.nodes {
                if n.handle.stopped() {
                    continue;
                }
                if let Ok(s) = n.handle.status().await {
                    all.push(s);
                }
            }
            if ok(&all) {
                return all;
            }
            if start.elapsed() > Duration::from_secs(secs) {
                panic!("timed out waiting for {what}: {:?}", all.iter().map(|s| (s.mode, s.pool_key_ready, s.members, s.reports_known)).collect::<Vec<_>>());
            }
            tokio::time::sleep(Duration::from_millis(100)).await;
        }
    }

    /// Cut central off and wait until every running node is pooled with the key.
    pub async fn form_pool(&self) -> Vec<bitmesh_app::NodeStatus> {
        self.outage();
        self.wait_for(30, "the pool to form", |s| s.iter().all(|x| x.mode == "POOLED" && x.pool_key_ready)).await
    }

    pub fn index_of(&self, a: &Address) -> usize {
        self.nodes.iter().position(|n| n.keys.address() == *a).unwrap()
    }
}

impl Drop for Cluster {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

#[allow(unused)]
fn _use(_: NullSink) {}

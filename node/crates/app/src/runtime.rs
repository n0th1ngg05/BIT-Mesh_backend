//! The node runtime (master 8): one task per node that owns all node state and reacts to network events,
//! commands and a timer. Handlers never wait on the network; anything slow runs in a spawned task and comes back as
//! an `Internal` event, so two nodes that ask each other something at the same time cannot block each other.
use std::collections::{BTreeMap, HashMap, HashSet};
use std::sync::Arc;
use std::time::Duration;

use bitmesh_audit::{AuditLog, EventBody, NodeMode, RoleName, TelemetryEvent, TelemetrySink};
use bitmesh_auth::certs::{verify_balance, verify_device, verify_issuer, TrustAnchor};
use bitmesh_auth::{open_envelope, seal_envelope, KeyStore};
use bitmesh_contracts::{
    Address, AuditKind, BalanceCertificate, ByteList, CapabilityReport, CentralLink, Clock, DeviceCertificate, Envelope,
    ErrorMsg, Hash32, IssuerCertificate, LossReport, Mac6, MemberSetAnnounce, MsgType, NetError, PoolInfo, PoolKeyGrant,
    PublicKeyBytes, RoleBallot, RoleChange, RoleList, SignedReport, SignedTx,
};
use bitmesh_ledger::{Ledger, LedgerParams};
use bitmesh_network::{NetEvent, Network, Topic, TopicControl};
use bitmesh_pool::{step, Action, Mode as PoolMode, PoolEntry, PoolEvent, PoolState, SignedCapabilityReport};
use bitmesh_storage::NodeStore;
use bitmesh_sync::ChallengeSource;
use bitmesh_whiteboard::Whiteboard;
use ssz::{Decode, Encode};
use tokio::sync::{mpsc, oneshot};
use tokio_util::sync::CancellationToken;

use crate::config::Config;
use crate::mode::Mode;
use crate::params::RuntimeParams;
use crate::roles::sync::SyncState;

#[derive(Debug, thiserror::Error)]
pub enum RuntimeError {
    #[error("enrolment failed: {0}")]
    Enrol(String),
    #[error("storage: {0}")]
    Storage(String),
    #[error("the node has stopped")]
    Stopped,
}

pub struct NodeDeps {
    pub clock: Arc<dyn Clock>,
    pub keys: Arc<dyn KeyStore>,
    pub network: Arc<dyn Network>,
    pub topics: Arc<dyn TopicControl>,
    pub central: Arc<dyn CentralLink>,
    pub challenge: Arc<dyn ChallengeSource>,
    pub store: Box<dyn NodeStore>,
    pub telemetry: Arc<dyn TelemetrySink>,
    pub config: Config,
    pub params: RuntimeParams,
    pub mode: Mode,
    pub index: Option<usize>,
    pub anchor: TrustAnchor,
    /// Battery level read when a report is made (the testbench conditions can change it).
    pub battery: Arc<dyn Fn() -> u8 + Send + Sync>,
}

/// What `submit_tx` returns. `reason` is the code of master 6.4 (0 when approved).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TxOutcome {
    pub tx_id: Hash32,
    pub approved: bool,
    pub reason: u8,
    pub seq: Option<u64>,
    /// Set when the transaction never reached a decision (no route, timeout, refused before sending).
    pub detail: Option<String>,
}

impl TxOutcome {
    pub(crate) fn refused(tx_id: Hash32, reason: u8, detail: &str) -> Self {
        TxOutcome { tx_id, approved: false, reason, seq: None, detail: Some(detail.to_string()) }
    }
}

#[derive(Debug, Clone)]
pub struct NodeStatus {
    pub address: Address,
    pub mode: &'static str,
    pub pool_locked: bool,
    pub pool_id: Option<Hash32>,
    pub roles: Vec<RoleName>,
    pub primary: Option<Address>,
    pub validators: Vec<Address>,
    pub balance: Option<u64>,
    pub next_seq: u64,
    pub pool_key_ready: bool,
    /// Members of the pool, or of the set being agreed on while forming one.
    pub members: usize,
    /// Valid capability reports heard so far.
    pub reports_known: usize,
}

pub(crate) enum Cmd {
    Submit { receiver: Address, amount: u64, reply: oneshot::Sender<TxOutcome> },
    SubmitSigned { tx: SignedTx, reply: oneshot::Sender<TxOutcome> },
    SubmitCentral { receiver: Address, amount: u64, reply: oneshot::Sender<TxOutcome> },
    BuildPoolTx { receiver: Address, amount: u64, nonce: Option<u64>, time_offset_ms: i64, reply: oneshot::Sender<Option<SignedTx>> },
    Status(oneshot::Sender<NodeStatus>),
}

pub(crate) enum Internal {
    CentralChecked { ok: bool, rtt_ms: u32 },
    BalanceRefreshed(Box<BalanceCertificate>),
    /// The certificate request failed; the next one may start after the usual wait.
    BalanceRefreshFailed,
    PeerFailed(Address),
    PeerOk(Address),
    ReplicaReply { from: Address, envs: Vec<Envelope> },
    FetchedDecisions(Vec<Envelope>),
    CentralTxDone { reply: oneshot::Sender<TxOutcome>, outcome: TxOutcome, cert: Option<Box<BalanceCertificate>> },
    /// Phase 5: the sync tasks report back [OPEN-063].
    SyncProgress(u64),
    ChainSynced(u64),
    HistoryDone,
    SyncFailed(String),
}

#[derive(Clone)]
pub struct NodeHandle {
    cmd: mpsc::UnboundedSender<Cmd>,
    address: Address,
    stop: CancellationToken,
}

impl NodeHandle {
    pub fn address(&self) -> Address {
        self.address
    }

    async fn ask<T>(&self, make: impl FnOnce(oneshot::Sender<T>) -> Cmd) -> Result<T, RuntimeError> {
        let (tx, rx) = oneshot::channel();
        self.cmd.send(make(tx)).map_err(|_| RuntimeError::Stopped)?;
        rx.await.map_err(|_| RuntimeError::Stopped)
    }

    /// Send money: through the pool when pooled, through central otherwise (refused while pool-locked and not pooled).
    pub async fn submit_tx(&self, receiver: Address, amount: u64) -> Result<TxOutcome, RuntimeError> {
        self.ask(|reply| Cmd::Submit { receiver, amount, reply }).await
    }

    /// Send an already built transaction (replay and tamper tests of the testbench).
    pub async fn submit_signed(&self, tx: SignedTx) -> Result<TxOutcome, RuntimeError> {
        self.ask(|reply| Cmd::SubmitSigned { tx, reply }).await
    }

    /// Build (but do not send) a pool transaction signed and stamped like a real one; `nonce` None means the next one.
    /// Used by the testbench to replay and tamper.
    pub async fn build_pool_tx(&self, receiver: Address, amount: u64, nonce: Option<u64>) -> Result<Option<SignedTx>, RuntimeError> {
        self.build_pool_tx_at(receiver, amount, nonce, 0).await
    }

    /// Like `build_pool_tx`, with the transaction time moved by `time_offset_ms` (the wrong-epoch attack).
    pub async fn build_pool_tx_at(&self, receiver: Address, amount: u64, nonce: Option<u64>, time_offset_ms: i64) -> Result<Option<SignedTx>, RuntimeError> {
        self.ask(|reply| Cmd::BuildPoolTx { receiver, amount, nonce, time_offset_ms, reply }).await
    }

    /// Always the central path; refused while the node is pool-locked [N-01].
    pub async fn submit_central(&self, receiver: Address, amount: u64) -> Result<TxOutcome, RuntimeError> {
        self.ask(|reply| Cmd::SubmitCentral { receiver, amount, reply }).await
    }

    pub async fn status(&self) -> Result<NodeStatus, RuntimeError> {
        self.ask(Cmd::Status).await
    }

    /// Stop the node (its task ends; the store is closed when the task drops it).
    pub fn stop(&self) {
        self.stop.cancel();
    }

    pub fn stopped(&self) -> bool {
        self.stop.is_cancelled()
    }
}

pub(crate) struct PoolCtx {
    pub pool_id: Hash32,
    pub roles: RoleList,
    pub members: Vec<Address>,
    pub formed_ms: u64,
    pub ballots: Vec<Envelope>,
    pub pool_key: Option<[u8; 32]>,
    pub ledger: Ledger,
    pub wb: Option<Whiteboard>,
    pub outcomes: HashMap<Hash32, oneshot::Sender<TxOutcome>>,
    pub held_txs: HashMap<Hash32, SignedTx>,
    /// Votes that reached the primary before the sender's consensus request did (the validators are asked first).
    pub early_votes: HashMap<Hash32, Vec<bitmesh_contracts::SignedVote>>,
    pub decisions: BTreeMap<u64, bitmesh_contracts::Decision>,
    pub role_change_envs: Vec<Envelope>,
    pub fetching: bool,
}

pub(crate) struct Node {
    pub clock: Arc<dyn Clock>,
    pub ks: Arc<dyn KeyStore>,
    pub net: Arc<dyn Network>,
    pub topics: Arc<dyn TopicControl>,
    pub central: Arc<dyn CentralLink>,
    pub store: Box<dyn NodeStore>,
    pub telemetry: Arc<dyn TelemetrySink>,
    pub cfg: RuntimeParams,
    pub anchor: TrustAnchor,
    pub battery: Arc<dyn Fn() -> u8 + Send + Sync>,
    pub me: Address,
    pub device_cert: DeviceCertificate,
    pub issuer_cert: IssuerCertificate,
    pub balance_cert: BalanceCertificate,
    pub pool: PoolState,
    pub known: HashMap<Address, SignedCapabilityReport>,
    pub ctx: Option<PoolCtx>,
    pub audit: AuditLog,
    pub int_tx: mpsc::UnboundedSender<Internal>,
    pub last_check_ms: u64,
    pub last_balance_ms: u64,
    pub central_reachable: bool,
    pub check_inflight: bool,
    pub refresh_inflight: bool,
    pub remeasure_pending: bool,
    /// Ballots heard before this node reached ELECTING (gossip is not repeated), and my own, sent again while electing.
    pub ballot_buf: HashMap<Address, (Hash32, Hash32, Envelope)>,
    pub my_ballot: Option<Envelope>,
    /// My loss report, sent again while PROBING because gossip has no history [OPEN-060].
    pub my_loss: Option<Envelope>,
    pub last_ballot_pub_ms: u64,
    pub last_member_set: Option<Envelope>,
    pub last_repeat_ms: u64,
    pub sync: SyncState,
}

fn kv_get<T: Decode>(store: &dyn NodeStore, key: &str) -> Option<T> {
    store.get_kv(key).ok().flatten().and_then(|b| T::from_ssz_bytes(&b).ok())
}

struct Combined {
    link: Arc<dyn CentralLink>,
    challenge: Arc<dyn ChallengeSource>,
}

#[async_trait::async_trait]
impl CentralLink for Combined {
    async fn health(&self) -> Result<u32, NetError> {
        self.link.health().await
    }
    async fn call(&self, env: Envelope) -> Result<Envelope, NetError> {
        self.link.call(env).await
    }
}

#[async_trait::async_trait]
impl ChallengeSource for Combined {
    async fn challenge(&self) -> Result<Hash32, NetError> {
        self.challenge.challenge().await
    }
}

/// The certificates the node keeps: read from the store, or fetched from central by enrolment (attestation 0, testbench)
/// and stored. The launcher calls this before the network starts because the network needs the node's certificates.
pub async fn ensure_enrolled(
    central: &Arc<dyn CentralLink>,
    challenge: &Arc<dyn ChallengeSource>,
    keys: &dyn KeyStore,
    clock: &dyn Clock,
    anchor: &TrustAnchor,
    store: &dyn NodeStore,
) -> Result<(DeviceCertificate, IssuerCertificate, BalanceCertificate), RuntimeError> {
    let stored = (|| {
        Some((
            kv_get::<DeviceCertificate>(store, "device_cert")?,
            kv_get::<IssuerCertificate>(store, "issuer_cert")?,
            kv_get::<BalanceCertificate>(store, "balance_cert")?,
        ))
    })();
    if let Some(t) = stored {
        return Ok(t);
    }
    let both = Combined { link: central.clone(), challenge: challenge.clone() };
    let resp = bitmesh_sync::enrol(&both, keys, clock, bitmesh_contracts::Attestation::Simulated, vec![], anchor)
        .await
        .map_err(|e| RuntimeError::Enrol(e.to_string()))?;
    let put = |k: &str, v: Vec<u8>| store.put_kv(k, &v).map_err(|e| RuntimeError::Storage(e.to_string()));
    put("device_cert", resp.device_cert.as_ssz_bytes())?;
    put("issuer_cert", resp.issuer_cert.as_ssz_bytes())?;
    put("balance_cert", resp.balance_cert.as_ssz_bytes())?;
    Ok((resp.device_cert, resp.issuer_cert, resp.balance_cert))
}

/// Start a node: enrol if it has no certificate yet, resume a stored pool, then run until `shutdown` is cancelled
/// or `NodeHandle::stop` is called.
pub async fn start_node(deps: NodeDeps, shutdown: CancellationToken) -> Result<NodeHandle, RuntimeError> {
    let me = deps.keys.address();
    let now = deps.clock.now_ms();
    let (device_cert, issuer_cert, balance_cert) =
        ensure_enrolled(&deps.central, &deps.challenge, deps.keys.as_ref(), deps.clock.as_ref(), &deps.anchor, deps.store.as_ref()).await?;
    let (int_tx, int_rx) = mpsc::unbounded_channel();
    let (cmd_tx, cmd_rx) = mpsc::unbounded_channel();
    let net_rx = deps.network.subscribe();
    let mut node = Node {
        clock: deps.clock.clone(),
        ks: deps.keys.clone(),
        net: deps.network,
        topics: deps.topics,
        central: deps.central,
        store: deps.store,
        telemetry: deps.telemetry,
        cfg: deps.params,
        anchor: deps.anchor,
        battery: deps.battery,
        me,
        device_cert,
        issuer_cert,
        balance_cert,
        pool: PoolState::new(me),
        known: HashMap::new(),
        ctx: None,
        audit: AuditLog::new(deps.clock.clone()),
        int_tx,
        last_check_ms: now,
        last_balance_ms: now,
        central_reachable: true,
        check_inflight: false,
        refresh_inflight: false,
        remeasure_pending: false,
        ballot_buf: HashMap::new(),
        my_ballot: None,
        my_loss: None,
        last_ballot_pub_ms: 0,
        last_member_set: None,
        last_repeat_ms: 0,
        sync: SyncState::default(),
    };
    node.resume(now);
    let stop = shutdown.child_token();
    let handle = NodeHandle { cmd: cmd_tx, address: me, stop: stop.clone() };
    tokio::spawn(node.run(net_rx, cmd_rx, int_rx, stop));
    Ok(handle)
}

/// Run a node until `shutdown` is cancelled.
pub async fn run_node(deps: NodeDeps, shutdown: CancellationToken) -> Result<(), RuntimeError> {
    let handle = start_node(deps, shutdown.clone()).await?;
    handle.stop.cancelled().await;
    Ok(())
}

impl Node {
    async fn run(
        mut self,
        mut net_rx: mpsc::Receiver<NetEvent>,
        mut cmd_rx: mpsc::UnboundedReceiver<Cmd>,
        mut int_rx: mpsc::UnboundedReceiver<Internal>,
        stop: CancellationToken,
    ) {
        let mut tick = tokio::time::interval(Duration::from_millis(self.cfg.tick_ms.max(1)));
        tick.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Delay);
        loop {
            tokio::select! {
                _ = stop.cancelled() => break,
                _ = tick.tick() => self.on_tick(),
                Some(ev) = net_rx.recv() => self.on_net(ev),
                Some(c) = cmd_rx.recv() => self.on_cmd(c),
                Some(i) = int_rx.recv() => self.on_internal(i),
            }
        }
    }

    pub(crate) fn now(&self) -> u64 {
        self.clock.now_ms()
    }

    pub(crate) fn seal(&self, t: MsgType, payload: Vec<u8>) -> Envelope {
        seal_envelope(self.ks.as_ref(), t, self.now(), payload)
    }

    pub(crate) fn ok_reply(&self, code: u16) -> Envelope {
        self.seal(MsgType::ErrorMsg, ErrorMsg { code, detail: ByteList::empty() }.as_ssz_bytes())
    }

    pub(crate) fn key_of(&self, a: &Address) -> Option<PublicKeyBytes> {
        if *a == self.me {
            return Some(self.device_cert.signing_key);
        }
        self.known.get(a).map(|r| r.report.device_cert.signing_key)
    }

    pub(crate) fn cert_of(&self, a: &Address) -> Option<DeviceCertificate> {
        if *a == self.me {
            return Some(self.device_cert.clone());
        }
        self.known.get(a).map(|r| r.report.device_cert.clone())
    }

    /// An envelope signed by a member whose key we know.
    pub(crate) fn signed_by_known(&self, env: &Envelope) -> bool {
        self.key_of(&env.sender).is_some_and(|k| open_envelope(env, &k).is_ok())
    }

    // ---- telemetry and audit ----

    fn node_mode(&self) -> NodeMode {
        match self.pool.mode {
            PoolMode::Central => NodeMode::Central,
            PoolMode::Probing => NodeMode::Probing,
            PoolMode::Gathering => NodeMode::Gathering,
            PoolMode::Freezing => NodeMode::Freezing,
            PoolMode::Electing => NodeMode::Electing,
            PoolMode::Pooled => NodeMode::Pooled,
            PoolMode::Reintegrating => NodeMode::Reintegrating,
        }
    }

    pub(crate) fn my_roles(&self) -> Vec<RoleName> {
        let Some(c) = &self.ctx else { return vec![] };
        let mut r = vec![];
        if c.roles.validators.contains(&self.me) {
            r.push(RoleName::Validator);
        }
        if c.roles.relayers.contains(&self.me) {
            r.push(RoleName::Relayer);
        }
        if c.roles.primary == self.me {
            r.push(RoleName::Primary);
        }
        if c.roles.backups.contains(&self.me) {
            r.push(RoleName::Backup);
        }
        if r.is_empty() {
            r.push(RoleName::Ordinary);
        }
        r
    }

    pub(crate) fn tel(&self, body: EventBody) {
        let ev = TelemetryEvent {
            node: self.me.to_hex(),
            time_ms: self.now(),
            mode: self.node_mode(),
            roles: self.my_roles(),
            pool_id: self.ctx.as_ref().map(|c| c.pool_id.to_hex()),
            central_reachable: self.central_reachable,
            peers: self.ctx.as_ref().map(|c| c.members.len() as u32).unwrap_or(0),
            battery_pct: (self.battery)().min(100),
            bytes_sent: 0,
            bytes_received: 0,
            event: body,
        };
        let sink = self.telemetry.clone();
        tokio::spawn(async move { sink.emit(ev).await });
    }

    pub(crate) fn record_audit(&self, kind: AuditKind, detail: &str, subject: Address) {
        let pool_id = self.ctx.as_ref().map(|c| c.pool_id).unwrap_or_default();
        let rec = self.audit.record(kind, pool_id, subject, detail);
        let _ = self.store.append_audit(&rec);
    }

    // ---- timer ----

    fn on_tick(&mut self) {
        let now = self.now();
        if now.saturating_sub(self.last_check_ms) >= self.cfg.central_check_ms && !self.check_inflight {
            self.last_check_ms = now;
            self.check_inflight = true;
            let central = self.central.clone();
            let tx = self.int_tx.clone();
            tokio::spawn(async move {
                let r = central.health().await;
                let _ = tx.send(Internal::CentralChecked { ok: r.is_ok(), rtt_ms: r.unwrap_or(0) });
            });
        }
        if self.pool.mode == PoolMode::Central
            && self.central_reachable
            && !self.refresh_inflight
            && now.saturating_sub(self.last_balance_ms) >= self.cfg.balance_refresh_ms
        {
            self.refresh_balance();
        }
        // while reintegrating the certificate is asked for again and again: `in_pool = false` says the pool is settled [OPEN-063]
        if self.pool.mode == PoolMode::Reintegrating && !self.refresh_inflight && now.saturating_sub(self.last_balance_ms) >= self.cfg.repeat_ms {
            self.refresh_balance();
        }
        self.sync_tick();
        if self.remeasure_pending {
            self.remeasure_pending = false;
            self.feed(PoolEvent::MeasurementsRefreshed);
        }
        self.feed(PoolEvent::Tick);
        self.ballot_upkeep(now);
        self.wb_tick();
    }

    /// Gossip is not repeated, so a node that reaches ELECTING after the others sent their ballots would never hear
    /// them: ballots are kept and fed again while electing, and mine is sent again every half second [OPEN-060].
    fn ballot_upkeep(&mut self, now: u64) {
        match self.pool.mode {
            PoolMode::Electing => {
                let pool_id = self.pool.pool_id;
                let buffered: Vec<(Address, Hash32, Envelope)> = self
                    .ballot_buf
                    .iter()
                    .filter(|(_, (p, _, _))| Some(*p) == pool_id)
                    .map(|(a, (_, h, e))| (*a, *h, e.clone()))
                    .collect();
                for (from, hash, envelope) in buffered {
                    self.feed(PoolEvent::Ballot { from, hash, envelope });
                }
                if now.saturating_sub(self.last_ballot_pub_ms) >= self.cfg.repeat_ms {
                    if let Some(b) = self.my_ballot.clone() {
                        self.last_ballot_pub_ms = now;
                        let _ = self.net.publish(Topic::Discovery, b);
                    }
                }
            }
            PoolMode::Pooled | PoolMode::Reintegrating => {
                // gossip has no history: keep repeating my ballot so a node still electing can reach agreement
                if now.saturating_sub(self.last_ballot_pub_ms) >= self.cfg.repeat_ms {
                    if let Some(b) = self.my_ballot.clone() {
                        self.last_ballot_pub_ms = now;
                        let _ = self.net.publish(Topic::Discovery, b);
                    }
                }
            }
            mode => {
                self.ballot_buf.clear();
                self.my_ballot = None;
                if mode == PoolMode::Probing {
                    if now.saturating_sub(self.last_repeat_ms) >= self.cfg.repeat_ms {
                        self.last_repeat_ms = now;
                        if let Some(l) = self.my_loss.clone() {
                            let _ = self.net.publish(Topic::Discovery, l);
                        }
                    }
                } else {
                    self.my_loss = None;
                }
                if matches!(mode, PoolMode::Gathering | PoolMode::Freezing) && now.saturating_sub(self.last_repeat_ms) >= self.cfg.repeat_ms {
                    self.last_repeat_ms = now;
                    let _ = self.net.publish(Topic::Discovery, self.make_report());
                    if mode == PoolMode::Freezing {
                        if let Some(m) = self.last_member_set.clone() {
                            let _ = self.net.publish(Topic::Discovery, m);
                        }
                    }
                }
            }
        }
    }

    pub(crate) fn refresh_balance(&mut self) {
        self.refresh_inflight = true;
        self.last_balance_ms = self.now();
        let (central, ks, clock, anchor, dev) = (self.central.clone(), self.ks.clone(), self.clock.clone(), self.anchor.clone(), self.device_cert.clone());
        let tx = self.int_tx.clone();
        tokio::spawn(async move {
            match bitmesh_sync::refresh_balance(central.as_ref(), ks.as_ref(), clock.as_ref(), &anchor, &dev).await {
                Ok(r) => {
                    let _ = tx.send(Internal::BalanceRefreshed(Box::new(r.balance_cert)));
                }
                Err(_) => {
                    let _ = tx.send(Internal::BalanceRefreshFailed);
                }
            }
        });
    }

    fn on_internal(&mut self, i: Internal) {
        match i {
            Internal::CentralChecked { ok, rtt_ms } => {
                self.check_inflight = false;
                if ok != self.central_reachable {
                    self.central_reachable = ok;
                    self.tel(if ok { EventBody::NetworkRestored } else { EventBody::NetworkInterruption });
                }
                self.feed(PoolEvent::CentralCheck { ok, rtt_ms });
            }
            Internal::BalanceRefreshFailed => self.refresh_inflight = false,
            Internal::BalanceRefreshed(cert) => {
                self.refresh_inflight = false;
                if cert.address == self.me && cert.issued_ms >= self.balance_cert.issued_ms {
                    let _ = self.store.put_kv("balance_cert", &cert.as_ssz_bytes());
                    let in_pool = cert.in_pool;
                    self.balance_cert = *cert;
                    if !in_pool && self.pool.mode == PoolMode::Reintegrating {
                        self.feed(PoolEvent::BalanceCertInPoolFalse);
                    }
                }
            }
            i @ (Internal::SyncProgress(_) | Internal::ChainSynced(_) | Internal::HistoryDone | Internal::SyncFailed(_)) => self.on_sync_internal(i),
            Internal::PeerFailed(a) => self.peer_failed(a),
            Internal::PeerOk(a) => self.peer_ok(a),
            Internal::ReplicaReply { from, envs } => self.on_replica_reply(from, envs),
            Internal::FetchedDecisions(envs) => self.on_fetched(envs),
            Internal::CentralTxDone { reply, outcome, cert } => {
                if let Some(c) = cert {
                    if c.address == self.me && c.issued_ms >= self.balance_cert.issued_ms {
                        let _ = self.store.put_kv("balance_cert", &c.as_ssz_bytes());
                        self.balance_cert = *c;
                    }
                }
                let _ = reply.send(outcome);
            }
        }
    }

    // ---- pool state machine ----

    pub(crate) fn feed(&mut self, ev: PoolEvent) {
        let now = self.now();
        let (next, actions) = step(self.pool.clone(), ev, now, &self.cfg.pool);
        self.pool = next;
        for a in actions {
            self.exec_pool_action(a);
        }
    }

    fn make_report(&self) -> Envelope {
        let report = CapabilityReport {
            device_cert: self.device_cert.clone(),
            issuer_cert: self.issuer_cert.clone(),
            balance_cert: self.balance_cert.clone(),
            battery_pct: (self.battery)().min(100),
            bench_score: self.cfg.bench_score,
            rtts: Default::default(),
            peer_id: ByteList::new(self.me.0.to_vec()).expect("20 bytes"),
            multiaddrs: Default::default(),
            mac: Mac6::default(),
        };
        self.seal(MsgType::CapabilityReport, report.as_ssz_bytes())
    }

    fn exec_pool_action(&mut self, a: Action) {
        match a {
            Action::PublishLoss { lost_since_ms } => {
                let env = self.seal(MsgType::LossReport, LossReport { lost_since_ms }.as_ssz_bytes());
                let _ = self.net.publish(Topic::Discovery, env.clone());
                self.my_loss = Some(env);
            }
            Action::PublishReport => {
                let env = self.make_report();
                let _ = self.net.publish(Topic::Discovery, env.clone());
                if let Some(r) = self.verify_report(&env) {
                    self.known.insert(self.me, r.clone());
                    self.feed(PoolEvent::Report(r));
                }
            }
            Action::PublishMemberSet { reports, .. } => {
                let list: Vec<SignedReport> = reports
                    .iter()
                    .filter_map(|r| ByteList::new(bitmesh_contracts::encode_frame(&r.envelope)).ok().map(|b| SignedReport { envelope_bytes: b }))
                    .collect();
                if let Ok(list) = ssz_types::VariableList::new(list) {
                    let env = self.seal(MsgType::MemberSetAnnounce, MemberSetAnnounce { reports: list }.as_ssz_bytes());
                    // [OPEN-060] the control topic is named by the pool id, which is not agreed yet: use discovery.
                    let _ = self.net.publish(Topic::Discovery, env.clone());
                    self.last_member_set = Some(env);
                }
            }
            Action::PublishBallot { pool_id, hash } => {
                let env = self.seal(MsgType::RoleBallot, RoleBallot { pool_id, role_list_hash: hash }.as_ssz_bytes());
                let _ = self.net.publish(Topic::Discovery, env.clone());
                self.my_ballot = Some(env.clone());
                self.last_ballot_pub_ms = self.now();
                self.feed(PoolEvent::Ballot { from: self.me, hash, envelope: env });
            }
            Action::Remeasure => self.remeasure_pending = true,
            Action::EnterPool(entry) => self.enter_pool(entry),
            Action::StartReintegration => self.start_reintegration(),
            Action::ReturnCentral => self.leave_pool(),
            Action::Audit { kind, detail } => self.record_audit(kind, &detail, self.me),
            Action::Telemetry { kind, detail } => {
                if kind == "mode_change" {
                    let (from, to) = detail.split_once(" -> ").map(|(a, b)| (a.to_string(), b.to_string())).unwrap_or_default();
                    self.tel(EventBody::ModeChanged { from, to });
                }
            }
        }
    }

    /// A capability report whose envelope, certificates and balance certificate all check out.
    pub(crate) fn verify_report(&self, env: &Envelope) -> Option<SignedCapabilityReport> {
        if env.msg_type().ok()? != MsgType::CapabilityReport {
            return None;
        }
        let report = CapabilityReport::from_ssz_bytes(env.payload.as_slice()).ok()?;
        let now = self.now();
        let revoked: HashSet<Address> = report.balance_cert.revoked.iter().copied().collect();
        verify_issuer(&self.anchor, &report.issuer_cert, now).ok()?;
        verify_device(&self.anchor, &report.issuer_cert, &report.device_cert, &revoked, now).ok()?;
        verify_balance(&self.anchor, &report.issuer_cert, &report.balance_cert, &report.device_cert).ok()?;
        if report.device_cert.address != env.sender || open_envelope(env, &report.device_cert.signing_key).is_err() {
            return None;
        }
        Some(SignedCapabilityReport { envelope: env.clone(), report })
    }

    // ---- network dispatch ----

    fn on_net(&mut self, ev: NetEvent) {
        match ev {
            NetEvent::Gossip { env, .. } => self.on_gossip(env),
            NetEvent::Request { from, env, reply } => {
                let out = self.on_request(from, env);
                reply.reply(out);
            }
            NetEvent::PeerDiscovered { .. } | NetEvent::PeerLost { .. } => {}
        }
    }

    fn on_gossip(&mut self, env: Envelope) {
        let Ok(t) = env.msg_type() else { return };
        match t {
            MsgType::LossReport => {
                // The network layer has already authenticated the sender (admission, `PeerKeys`); a loss report
                // carries no certificate, so the runtime cannot check it again before reports are exchanged.
                self.feed(PoolEvent::LossReport { from: env.sender });
            }
            MsgType::CapabilityReport => {
                if let Some(r) = self.verify_report(&env) {
                    self.known.insert(r.address(), r.clone());
                    self.feed(PoolEvent::Report(r));
                }
            }
            MsgType::MemberSetAnnounce => {
                let Ok(m) = MemberSetAnnounce::from_ssz_bytes(env.payload.as_slice()) else { return };
                let mut reports = vec![];
                for sr in m.reports.iter() {
                    if let Some(r) = bitmesh_contracts::decode_frame(sr.envelope_bytes.as_slice()).ok().and_then(|e| self.verify_report(&e)) {
                        self.known.insert(r.address(), r.clone());
                        reports.push(r);
                    }
                }
                self.feed(PoolEvent::MemberSet(reports));
            }
            MsgType::RoleBallot => {
                if !self.signed_by_known(&env) {
                    return;
                }
                if let Ok(b) = RoleBallot::from_ssz_bytes(env.payload.as_slice()) {
                    let newer = self.ballot_buf.get(&env.sender).is_none_or(|(_, _, old)| env.sent_ms >= old.sent_ms);
                    if newer {
                        self.ballot_buf.insert(env.sender, (b.pool_id, b.role_list_hash, env.clone()));
                    }
                    self.feed(PoolEvent::Ballot { from: env.sender, hash: b.role_list_hash, envelope: env });
                }
            }
            MsgType::Heartbeat | MsgType::TimeBeacon | MsgType::RoleChange => self.on_control_gossip(t, env),
            _ => {}
        }
    }

    fn on_request(&mut self, from: Address, env: Envelope) -> Vec<Envelope> {
        let Ok(t) = env.msg_type() else { return vec![self.ok_reply(1)] };
        if env.sender != from {
            return vec![self.ok_reply(2)];
        }
        match t {
            MsgType::PoolKeyGrant => self.on_grant(env),
            MsgType::DirectoryLookup => self.on_directory_lookup(env),
            MsgType::TxRequest => self.on_tx_request(from, env),
            MsgType::ConsensusRequest => self.on_consensus_request(env),
            MsgType::SignedVote => self.on_signed_vote(env),
            MsgType::Decision => self.on_decision_msg(env),
            MsgType::DecisionFetch => self.on_decision_fetch(env),
            MsgType::ReplicaUpdate => self.on_replica_update(from, env),
            MsgType::Heartbeat => {
                // the primary also sends its heartbeat straight to each validator to learn whether it is reachable [OPEN-060]
                self.on_control_gossip(t, env);
                vec![self.ok_reply(0)]
            }
            _ => vec![self.ok_reply(1)],
        }
    }

    fn on_cmd(&mut self, c: Cmd) {
        match c {
            Cmd::Submit { receiver, amount, reply } => self.cmd_submit(receiver, amount, reply),
            Cmd::SubmitSigned { tx, reply } => self.cmd_submit_signed(tx, reply),
            Cmd::SubmitCentral { receiver, amount, reply } => self.cmd_submit_central(receiver, amount, reply),
            Cmd::BuildPoolTx { receiver, amount, nonce, time_offset_ms, reply } => {
                let _ = reply.send(self.build_pool_tx(receiver, amount, nonce, time_offset_ms));
            }
            Cmd::Status(reply) => {
                let ctx = self.ctx.as_ref();
                let _ = reply.send(NodeStatus {
                    address: self.me,
                    mode: self.pool.mode.name(),
                    pool_locked: self.pool.pool_locked,
                    pool_id: ctx.map(|c| c.pool_id),
                    roles: self.my_roles(),
                    primary: ctx.map(|c| c.roles.primary),
                    validators: ctx.map(|c| c.roles.validators.iter().copied().collect()).unwrap_or_default(),
                    balance: ctx.and_then(|c| c.ledger.account(&self.me).map(|a| a.balance)).or(Some(self.balance_cert.balance)),
                    next_seq: ctx.map(|c| c.ledger.next_seq()).unwrap_or(0),
                    pool_key_ready: ctx.is_some_and(|c| c.pool_key.is_some()),
                    members: ctx.map(|c| c.members.len()).unwrap_or(self.pool.members.len()),
                    reports_known: self.known.len(),
                });
            }
        }
    }

    // ---- entering, leaving and resuming a pool ----

    fn new_ctx(&self, pool_id: Hash32, roles: RoleList, members: Vec<Address>, formed_ms: u64, ballots: Vec<Envelope>) -> PoolCtx {
        let mut ledger = Ledger::new(LedgerParams { offline_cap: self.cfg.offline_cap });
        let certs: Vec<(Address, BalanceCertificate)> = members
            .iter()
            .filter_map(|a| self.known.get(a).map(|r| (*a, r.report.balance_cert.clone())))
            .collect();
        ledger.seed(&certs);
        let wb = self.make_whiteboard(&roles, &members, pool_id, formed_ms);
        PoolCtx {
            pool_id,
            roles,
            members,
            formed_ms,
            ballots,
            pool_key: None,
            ledger,
            wb,
            outcomes: HashMap::new(),
            held_txs: HashMap::new(),
            early_votes: HashMap::new(),
            decisions: BTreeMap::new(),
            role_change_envs: vec![],
            fetching: false,
        }
    }

    fn enter_pool(&mut self, entry: PoolEntry) {
        let now = self.now();
        let ctx = self.new_ctx(entry.pool_id, entry.roles.clone(), entry.members.clone(), now, entry.ballots.clone());
        self.topics.join_topic(Topic::Control(entry.pool_id));
        self.ctx = Some(ctx);
        self.persist_pool();
        self.tel(EventBody::ElectionResult { validators: entry.roles.validators.len() as u32, relayers: entry.roles.relayers.len() as u32 });
        for r in self.my_roles() {
            self.tel(EventBody::RoleAssigned { role: format!("{r:?}").to_lowercase() });
        }
        self.record_audit(AuditKind::ElectionResult, &format!("pool {}", entry.pool_id.to_hex()), self.me);
        if entry.roles.primary == self.me {
            self.distribute_pool_key();
        }
    }

    fn leave_pool(&mut self) {
        self.sync.reset();
        if let Some(c) = self.ctx.take() {
            self.topics.leave_topic(Topic::Control(c.pool_id));
        }
        let _ = self.store.put_kv("pool", &[]);
    }

    pub(crate) fn persist_pool(&self) {
        let Some(c) = &self.ctx else { return };
        let ballots: Vec<ByteList<ssz_types::typenum::U2048>> =
            c.ballots.iter().filter_map(|b| ByteList::new(bitmesh_contracts::encode_frame(b)).ok()).collect();
        let role_changes: Vec<ByteList<ssz_types::typenum::U1024>> =
            c.role_change_envs.iter().filter_map(|b| ByteList::new(bitmesh_contracts::encode_frame(b)).ok()).collect();
        let (Ok(members), Ok(ballots), Ok(role_changes)) =
            (ssz_types::VariableList::new(c.members.clone()), ssz_types::VariableList::new(ballots), ssz_types::VariableList::new(role_changes))
        else {
            return;
        };
        let info = PoolInfo { pool_id: c.pool_id, formed_ms: c.formed_ms, members, roles: c.roles.clone(), ballots, role_changes };
        let _ = self.store.put_kv("pool", &info.as_ssz_bytes());
        if let Some(k) = &c.pool_key {
            let _ = self.store.put_kv("pool_key", k);
        }
        let reports: Vec<SignedReport> = c
            .members
            .iter()
            .filter_map(|a| self.known.get(a))
            .filter_map(|r| ByteList::new(bitmesh_contracts::encode_frame(&r.envelope)).ok().map(|b| SignedReport { envelope_bytes: b }))
            .collect();
        if let Ok(reports) = ssz_types::VariableList::new(reports) {
            let _ = self.store.put_kv("members", &MemberSetAnnounce { reports }.as_ssz_bytes());
        }
    }

    /// After a restart: if a pool was stored, be a member of it again (mode POOLED, pool-locked, ledger replayed).
    fn resume(&mut self, now: u64) {
        let Some(info) = kv_get::<PoolInfo>(self.store.as_ref(), "pool") else { return };
        let Some(m) = kv_get::<MemberSetAnnounce>(self.store.as_ref(), "members") else { return };
        for sr in m.reports.iter() {
            if let Some(r) = bitmesh_contracts::decode_frame(sr.envelope_bytes.as_slice()).ok().and_then(|e| self.verify_report(&e)) {
                self.known.insert(r.address(), r);
            }
        }
        let members: Vec<Address> = info.members.iter().copied().collect();
        let ballots: Vec<Envelope> = info.ballots.iter().filter_map(|b| bitmesh_contracts::decode_frame(b.as_slice()).ok()).collect();
        let mut ctx = self.new_ctx(info.pool_id, info.roles.clone(), members.clone(), info.formed_ms, ballots);
        ctx.role_change_envs = info.role_changes.iter().filter_map(|b| bitmesh_contracts::decode_frame(b.as_slice()).ok()).collect();
        if let Some(k) = self.store.get_kv("pool_key").ok().flatten().filter(|k| k.len() == 32) {
            let mut key = [0u8; 32];
            key.copy_from_slice(&k);
            ctx.pool_key = Some(key);
        }
        if let Ok(decisions) = self.store.decisions_from(1) {
            for d in decisions {
                if ctx.ledger.apply(&d).is_ok() {
                    ctx.decisions.insert(d.seq, d);
                }
            }
        }
        let next = ctx.ledger.next_seq();
        if let Some(wb) = ctx.wb.as_mut() {
            wb.set_next_decision_seq(next);
        }
        self.topics.join_topic(Topic::Control(info.pool_id));
        self.pool.mode = PoolMode::Pooled;
        self.pool.entered_ms = now;
        self.pool.pool_id = Some(info.pool_id);
        self.pool.roles = Some(info.roles);
        self.pool.members = members;
        self.pool.pool_locked = true;
        self.ctx = Some(ctx);
    }

    // ---- pool key ----

    fn distribute_pool_key(&mut self) {
        let Some(c) = self.ctx.as_mut() else { return };
        let mut key = [0u8; 32];
        rand::Rng::fill_bytes(&mut rand::rng(), &mut key);
        c.pool_key = Some(key);
        let pool_id = c.pool_id;
        let recipients: Vec<Address> = c.members.iter().copied().filter(|a| *a != self.me).collect();
        self.persist_pool();
        for r in recipients {
            let Some(cert) = self.cert_of(&r) else { continue };
            let grant = bitmesh_auth::pool_key::seal_pool_key(&mut rand::rng(), &key, &pool_id, r, &cert.encryption_key);
            let env = self.seal(MsgType::PoolKeyGrant, grant.as_ssz_bytes());
            let net = self.net.clone();
            let wait = Duration::from_millis(self.cfg.repeat_ms.max(50));
            tokio::spawn(async move {
                // a member that is still electing has no pool yet and answers "no pool": ask again [OPEN-060]
                for _ in 0..120 {
                    if net.send(&r, env.clone()).await.is_ok() {
                        return;
                    }
                    tokio::time::sleep(wait).await;
                }
            });
        }
    }

    fn on_grant(&mut self, env: Envelope) -> Vec<Envelope> {
        let Some(c) = self.ctx.as_mut() else { return vec![self.ok_reply(4)] };
        let primary = c.roles.primary;
        let Ok(grant) = PoolKeyGrant::from_ssz_bytes(env.payload.as_slice()) else { return vec![self.ok_reply(1)] };
        if env.sender != primary || grant.pool_id != c.pool_id || grant.recipient != self.me {
            return vec![self.ok_reply(2)];
        }
        match bitmesh_auth::pool_key::open_pool_key(self.ks.as_ref(), &grant) {
            Ok(k) => {
                c.pool_key = Some(k);
                self.persist_pool();
                vec![self.ok_reply(0)]
            }
            Err(_) => vec![self.ok_reply(2)],
        }
    }
}

pub(crate) fn role_change_of(env: &Envelope) -> Option<RoleChange> {
    RoleChange::from_ssz_bytes(env.payload.as_slice()).ok()
}

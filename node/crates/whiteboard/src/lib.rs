//! Whiteboard state machine (master 8.3 steps 5-8 and 8.4). No I/O: the runtime feeds `WbEvent`s with the
//! current time and carries out the returned `Action`s. The same value is a primary or a backup; a backup that
//! takes over becomes the primary in place (failover). Parameters all come from `WbParams`, which the runtime
//! builds from the configuration.
use std::collections::{HashMap, HashSet};

use bitmesh_consensus::Tally;
use bitmesh_contracts::{
    Address, AuditKind, Block, BlockAck, Decision, Envelope, Hash32, Heartbeat, PublicKeyBytes, ReplicaAck, ReplicaUpdate,
    RoleChange, RoleList, SignedTx, SignedVote, TimeBeacon,
};
use bitmesh_ledger::BlockBuilder;

mod backup;
mod directory;
mod failover;
mod primary;

pub use primary::KIND_BLOCK;

/// Timing and size parameters (master 8.3, 8.4; keys `consensus.*`, `whiteboard.*`, `clock.*`, `block.*`).
#[derive(Debug, Clone)]
pub struct WbParams {
    /// A: yes votes needed (master 8.2).
    pub approvals: usize,
    pub vote_deadline_ms: u64,
    pub heartbeat_ms: u64,
    pub failover_missed: u64,
    pub validator_failure_ms: u64,
    pub beacon_interval_ms: u64,
    pub block_interval_ms: u64,
    pub block_max_decisions: usize,
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum WbError {
    #[error("this node is neither the primary nor a backup of the role list")]
    NotAWhiteboardMember,
}

/// What the runtime tells the whiteboard. Message authenticity (envelope signature, sender is who the field says)
/// is checked by the runtime before an event is made.
#[derive(Debug, Clone)]
pub enum WbEvent {
    /// A `ConsensusRequest` together with the transaction it names. The wire message carries only the id and the
    /// sender (master 6.2), so the runtime supplies the `SignedTx` it holds (OPEN-058).
    ConsensusRequest { tx: SignedTx },
    Vote(SignedVote),
    /// Time has passed: deadlines, heartbeats, beacons, blocks, validator failures.
    Tick,
    DirectoryRegister { address: Address, entry: Vec<u8> },
    /// Backup side: a replica update from the primary.
    Replica { from: Address, update: ReplicaUpdate },
    /// Primary side: a backup's acknowledgement.
    ReplicaAck { from: Address, ack: ReplicaAck },
    /// A heartbeat seen from the primary.
    Heartbeat(Heartbeat),
    ValidatorUnreachable { address: Address, since_ms: u64 },
    ValidatorReachable { address: Address },
    MemberJoined { address: Address },
}

#[derive(Debug, Clone)]
pub enum Publication {
    TimeBeacon(TimeBeacon),
    Heartbeat(Heartbeat),
    RoleChange(RoleChange),
}

#[derive(Debug, Clone)]
pub enum Action {
    SendDecision { to: Vec<Address>, decision: Decision },
    Replicate { to: Vec<Address>, update: ReplicaUpdate },
    SendAck { to: Address, ack: ReplicaAck },
    AckBlock { to: Address, ack: BlockAck },
    Publish(Publication),
    /// Call `Whiteboard::cut_block` with the node's key store.
    BuildBlock,
    Audit { kind: AuditKind, detail: String },
    Telemetry { kind: &'static str, detail: String },
}

pub(crate) struct Pending {
    pub tx: SignedTx,
    pub tally: Tally,
    pub deadline_ms: u64,
}

pub struct Whiteboard {
    pub(crate) me: Address,
    pub(crate) pool_id: Hash32,
    pub(crate) roles: RoleList,
    pub(crate) standby: Vec<Address>,
    pub(crate) keys: HashMap<Address, PublicKeyBytes>,
    pub(crate) params: WbParams,
    pub(crate) primary_mode: bool,
    /// Replica log, index `seq - 1`; kept by the primary and by backups, so a backup can take over.
    pub(crate) log: Vec<ReplicaUpdate>,
    pub(crate) directory: HashMap<Address, Vec<u8>>,
    pub(crate) pending: HashMap<Hash32, Pending>,
    pub(crate) decided: HashMap<Hash32, Decision>,
    pub(crate) next_seq: u64,
    pub(crate) builder: BlockBuilder,
    /// Backup side: decisions replicated but not yet in a replicated block (they go to the builder on takeover).
    pub(crate) unblocked: Vec<Decision>,
    pub(crate) last_block: Option<Block>,
    pub(crate) last_hb_seen_ms: u64,
    pub(crate) last_hb_sent_ms: u64,
    pub(crate) hb_seq: u64,
    pub(crate) last_beacon_ms: u64,
    pub(crate) failed_primaries: HashSet<Address>,
    pub(crate) unreachable: HashMap<Address, u64>,
    pub(crate) exhausted_reported: HashSet<Address>,
    pub(crate) role_changes: Vec<RoleChange>,
    pub(crate) role_change_envelopes: Vec<Envelope>,
}

impl Whiteboard {
    /// `standby` lists the stand-by members best first; `keys` maps every member to its signing key.
    pub fn new(
        me: Address,
        roles: RoleList,
        standby: Vec<Address>,
        keys: HashMap<Address, PublicKeyBytes>,
        params: WbParams,
        start_ms: u64,
    ) -> Result<Whiteboard, WbError> {
        let primary_mode = roles.primary == me;
        if !primary_mode && !roles.backups.contains(&me) {
            return Err(WbError::NotAWhiteboardMember);
        }
        let builder = BlockBuilder::new(roles.pool_id, params.block_interval_ms, params.block_max_decisions, start_ms);
        Ok(Whiteboard {
            me,
            pool_id: roles.pool_id,
            roles,
            standby,
            keys,
            params,
            primary_mode,
            log: vec![],
            directory: HashMap::new(),
            pending: HashMap::new(),
            decided: HashMap::new(),
            next_seq: 1, // the ledger numbers decisions from 1 (`Ledger::next_seq`)
            builder,
            unblocked: vec![],
            last_block: None,
            last_hb_seen_ms: start_ms,
            last_hb_sent_ms: start_ms,
            hb_seq: 0,
            last_beacon_ms: start_ms,
            failed_primaries: HashSet::new(),
            unreachable: HashMap::new(),
            exhausted_reported: HashSet::new(),
            role_changes: vec![],
            role_change_envelopes: vec![],
        })
    }

    pub fn handle(&mut self, ev: WbEvent, now_ms: u64) -> Vec<Action> {
        match ev {
            WbEvent::ConsensusRequest { tx } => self.on_request(tx, now_ms),
            WbEvent::Vote(v) => self.on_vote(v, now_ms),
            WbEvent::Tick => {
                if self.primary_mode {
                    self.primary_tick(now_ms)
                } else {
                    self.backup_tick(now_ms)
                }
            }
            WbEvent::DirectoryRegister { address, entry } => self.on_directory(address, entry),
            WbEvent::Replica { from, update } => self.on_replica(from, update, now_ms),
            WbEvent::ReplicaAck { from, ack } => self.on_ack(from, ack),
            WbEvent::Heartbeat(h) => {
                if !self.primary_mode && h.pool_id == self.pool_id {
                    self.last_hb_seen_ms = now_ms;
                }
                vec![]
            }
            WbEvent::ValidatorUnreachable { address, since_ms } => {
                if self.primary_mode && self.roles.validators.contains(&address) {
                    self.unreachable.entry(address).or_insert(since_ms);
                }
                vec![]
            }
            WbEvent::ValidatorReachable { address } => {
                self.unreachable.remove(&address);
                vec![]
            }
            WbEvent::MemberJoined { address } => self.on_member_joined(address),
        }
    }

    /// Cut the next block (after `Action::BuildBlock`). `prev` defaults to the last block this whiteboard cut or
    /// received.
    pub fn cut_block(&mut self, ks: &dyn bitmesh_auth::KeyStore, now_ms: u64, prev: Option<&Block>) -> Vec<Action> {
        self.primary_cut_block(ks, now_ms, prev)
    }

    /// Cut blocks until no decision is waiting, whatever the interval says (phase 5: before the pool chain is uploaded,
    /// every decision must be in a block). Empty when nothing is pending or this is not the primary.
    pub fn flush_blocks(&mut self, ks: &dyn bitmesh_auth::KeyStore, now_ms: u64) -> Vec<Action> {
        let mut out = vec![];
        while self.primary_mode && self.builder.pending_len() > 0 {
            let step = self.primary_cut_block(ks, now_ms, None);
            if step.is_empty() {
                break;
            }
            out.extend(step);
        }
        out
    }

    pub fn is_primary(&self) -> bool {
        self.primary_mode
    }
    pub fn primary(&self) -> Address {
        self.roles.primary
    }
    pub fn roles(&self) -> &RoleList {
        &self.roles
    }
    pub fn standby(&self) -> &[Address] {
        &self.standby
    }
    pub fn applied_replica_seq(&self) -> u64 {
        self.log.len() as u64
    }
    pub fn next_decision_seq(&self) -> u64 {
        self.next_seq
    }
    /// After a restart: continue numbering where the stored ledger left off.
    pub fn set_next_decision_seq(&mut self, n: u64) {
        self.next_seq = self.next_seq.max(n);
    }
    pub fn role_changes(&self) -> &[RoleChange] {
        &self.role_changes
    }
    /// The runtime signs each published `RoleChange` and hands the envelope back; they go into `PoolInfo.role_changes`.
    pub fn keep_role_change_envelope(&mut self, env: Envelope) {
        self.role_change_envelopes.push(env);
    }
    pub fn role_change_envelopes(&self) -> &[Envelope] {
        &self.role_change_envelopes
    }
    pub fn directory(&self) -> &HashMap<Address, Vec<u8>> {
        &self.directory
    }

    /// Append a replica update to the log and address it to every backup.
    pub(crate) fn replicate(&mut self, kind: u8, body: Vec<u8>) -> Action {
        let update = ReplicaUpdate {
            pool_id: self.pool_id,
            seq: self.log.len() as u64 + 1,
            kind,
            body: bitmesh_contracts::ByteList::new(body).expect("replica bodies are far below 1 MiB"),
        };
        self.log.push(update.clone());
        Action::Replicate { to: self.roles.backups.iter().copied().collect(), update }
    }
}

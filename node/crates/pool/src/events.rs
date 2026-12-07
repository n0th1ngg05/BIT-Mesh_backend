//! Inputs and outputs of the node mode state machine (master 8.1).
use bitmesh_contracts::{Address, AuditKind, CapabilityReport, Envelope, Hash32, RoleList};

/// A capability report whose signature and certificates the caller has already verified, with the signed envelope it
/// came in (kept so the member set can be announced and the report replicated).
#[derive(Debug, Clone, PartialEq)]
pub struct SignedCapabilityReport {
    pub envelope: Envelope,
    pub report: CapabilityReport,
}

impl SignedCapabilityReport {
    pub fn address(&self) -> Address {
        self.envelope.sender
    }
}

#[derive(Debug, Clone, PartialEq)]
pub enum PoolEvent {
    /// Time passed. The runtime sends one at least once a second.
    Tick,
    /// One health check of the central server finished.
    CentralCheck { ok: bool, rtt_ms: u32 },
    /// A verified `LossReport` from another node.
    LossReport { from: Address },
    /// A verified `CapabilityReport` (mine too: the runtime feeds my own report back after `PublishReport`).
    Report(SignedCapabilityReport),
    /// A verified `MemberSetAnnounce` from another node.
    MemberSet(Vec<SignedCapabilityReport>),
    /// A verified `RoleBallot` (mine too: the runtime feeds my own envelope back after `PublishBallot`).
    Ballot { from: Address, hash: Hash32, envelope: Envelope },
    /// The runtime finished the re-measurement that `Action::Remeasure` asked for.
    MeasurementsRefreshed,
    /// Primary: central acknowledged `SyncComplete`. Others: my history is uploaded.
    SyncFinished,
    /// A balance certificate arrived with `in_pool = false`.
    BalanceCertInPoolFalse,
}

/// Everything the runtime needs to enter the pool (master 8.1 ELECTING → POOLED).
#[derive(Debug, Clone, PartialEq)]
pub struct PoolEntry {
    pub pool_id: Hash32,
    pub roles: RoleList,
    pub members: Vec<Address>,
    /// Every signed `RoleBallot` envelope received, for `PoolInfo.ballots`.
    pub ballots: Vec<Envelope>,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    PublishLoss { lost_since_ms: u64 },
    /// Publish my current capability report.
    PublishReport,
    /// Publish a `MemberSetAnnounce` with these reports; `pool_id` names the control topic.
    PublishMemberSet { pool_id: Hash32, reports: Vec<SignedCapabilityReport> },
    /// Publish my `RoleBallot` for this role-list hash.
    PublishBallot { pool_id: Hash32, hash: Hash32 },
    /// Measure round-trip times and battery again, then send `PoolEvent::MeasurementsRefreshed`.
    Remeasure,
    EnterPool(PoolEntry),
    StartReintegration,
    ReturnCentral,
    /// Audit records use the kinds of master 6.4 only; network interruptions never appear here [P-41].
    Audit { kind: AuditKind, detail: String },
    /// Telemetry only (dashboard), for example mode changes.
    Telemetry { kind: &'static str, detail: String },
}

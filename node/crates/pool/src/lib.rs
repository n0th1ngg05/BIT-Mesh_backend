//! bitmesh-pool: the node mode state machine of master 8.1 as a pure function (no I/O, no clock, no randomness).
//! `step(state, event, now_ms, params)` returns the next state and the actions the runtime must carry out.
mod events;
mod state;

pub use events::{Action, PoolEntry, PoolEvent, SignedCapabilityReport};
pub use state::{step, Mode, PoolState};

use bitmesh_consensus::{RoleParams, Weights};

/// Every value the state machine needs, in milliseconds; the runtime builds it from the configuration (master 9).
#[derive(Debug, Clone)]
pub struct PoolParams {
    /// `central.failed_checks`
    pub central_failed_checks: u32,
    /// `pool.probe_seconds`
    pub probe_ms: u64,
    /// `pool.start_reports`
    pub start_reports: usize,
    /// `pool.min_members` (testbench: `testbench.min_members`)
    pub min_members: usize,
    /// `pool.gather_window_min_minutes`
    pub gather_min_ms: u64,
    /// `pool.gather_window_max_minutes`
    pub gather_max_ms: u64,
    /// `pool.gather_extend_seconds`
    pub gather_extend_ms: u64,
    /// `pool.member_settle_seconds`
    pub member_settle_ms: u64,
    /// `pool.production_max_nodes`
    pub production_max_nodes: usize,
    /// `election.agreement_percent`
    pub agreement_percent: u32,
    /// `election.ballot_seconds`
    pub ballot_ms: u64,
    /// `sync.stable_checks`
    pub stable_checks: u32,
    /// `sync.stable_window_seconds`
    pub stable_window_ms: u64,
    /// `sync.stable_rtt_ms`
    pub stable_rtt_ms: u32,
    pub weights: Weights,
    pub role_params: RoleParams,
}

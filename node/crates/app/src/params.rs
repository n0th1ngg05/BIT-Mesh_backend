//! Every runtime value, read from the configuration (master 9) and converted to milliseconds. Tests (and the
//! testbench launcher) shorten the windows by changing fields after `from_config`; production never does.
use bitmesh_consensus::{RoleParams, Weights};
use bitmesh_pool::PoolParams;
use bitmesh_whiteboard::WbParams;

use crate::config::{Config, ConfigError};
use crate::mode::Mode;

#[derive(Debug, Clone)]
pub struct RuntimeParams {
    pub pool: PoolParams,
    /// Whiteboard timing; `approvals` is filled in when a pool forms (it depends on V).
    pub whiteboard: WbParams,
    pub approval_exceed_percent: u64,
    pub offline_cap: u64,
    pub max_offset_ms: u64,
    pub rotation_s: u64,
    pub epoch_tolerance: u64,
    pub central_check_ms: u64,
    pub balance_refresh_ms: u64,
    /// How often the runtime loop wakes to feed `Tick` to the state machines.
    pub tick_ms: u64,
    /// Benchmark score put into capability reports (production measures it, phase 8).
    pub bench_score: u32,
    /// How long a sender waits for a decision before giving up.
    pub decision_wait_ms: u64,
    /// Gossip has no history, so reports, member sets and ballots are sent again at this interval while a pool is
    /// being formed [OPEN-060]. No configuration key exists for it.
    pub repeat_ms: u64,
    /// `sync.batch_decisions` (P-37): decisions per `SyncBatch`.
    pub sync_batch_decisions: usize,
}

fn ms(seconds: u64) -> u64 {
    seconds * 1000
}

impl RuntimeParams {
    pub fn from_config(c: &Config) -> Result<RuntimeParams, ConfigError> {
        let role_params = RoleParams {
            validator_percent: c.get_u64("roles.validator_percent")? as u32,
            relayer_percent: c.get_u64("roles.relayer_percent")? as u32,
            backup_percent: c.get_u64("roles.backup_percent")? as u32,
            min_validators: c.get_u64("roles.min_validators")? as usize,
            approval_exceed_percent: c.get_u64("consensus.approval_must_exceed_percent")? as u32,
            min_battery_stand: c.get_u64("roles.min_battery_pct_stand")? as u8,
            min_battery_role: c.get_u64("roles.min_battery_pct_role")? as u8,
            testbench_small: c.mode == Mode::Testbench,
        };
        let weights = Weights {
            reliability: c.get_f64("election.weight_reliability")?,
            processing: c.get_f64("election.weight_processing")?,
            battery: c.get_f64("election.weight_battery")?,
            security: c.get_f64("election.weight_security")?,
            security_tee: c.get_f64("election.security_score_tee")?,
            security_strongbox: c.get_f64("election.security_score_strongbox")?,
        };
        let pool = PoolParams {
            central_failed_checks: c.get_u64("central.failed_checks")? as u32,
            probe_ms: ms(c.get_u64("pool.probe_seconds")?),
            start_reports: c.get_u64("pool.start_reports")? as usize,
            min_members: c.get_u64("pool.min_members")? as usize,
            gather_min_ms: (c.get_f64("pool.gather_window_min_minutes")? * 60_000.0) as u64, // fractions allowed: the example overrides use 0.5
            gather_max_ms: (c.get_f64("pool.gather_window_max_minutes")? * 60_000.0) as u64,
            gather_extend_ms: ms(c.get_u64("pool.gather_extend_seconds")?),
            member_settle_ms: ms(c.get_u64("pool.member_settle_seconds")?),
            production_max_nodes: c.get_u64("pool.production_max_nodes")? as usize,
            agreement_percent: c.get_u64("election.agreement_percent")? as u32,
            ballot_ms: ms(c.get_u64("election.ballot_seconds")?),
            stable_checks: c.get_u64("sync.stable_checks")? as u32,
            stable_window_ms: ms(c.get_u64("sync.stable_window_seconds")?),
            stable_rtt_ms: c.get_u64("sync.stable_rtt_ms")? as u32,
            weights,
            role_params,
        };
        let whiteboard = WbParams {
            approvals: 0,
            vote_deadline_ms: c.get_u64("consensus.vote_deadline_ms")?,
            heartbeat_ms: c.get_u64("whiteboard.heartbeat_ms")?,
            failover_missed: c.get_u64("whiteboard.failover_missed")?,
            validator_failure_ms: ms(c.get_u64("consensus.validator_failure_seconds")?),
            beacon_interval_ms: c.get_u64("clock.beacon_interval_ms")?,
            block_interval_ms: c.get_u64("block.interval_ms")?,
            block_max_decisions: c.get_u64("block.max_decisions")? as usize,
        };
        Ok(RuntimeParams {
            pool,
            whiteboard,
            approval_exceed_percent: c.get_u64("consensus.approval_must_exceed_percent")?,
            offline_cap: c.get_u64("ledger.offline_cap")?,
            max_offset_ms: c.get_u64("clock.max_offset_ms")?,
            rotation_s: c.get_u64("auth.hash_rotation_seconds")?,
            epoch_tolerance: c.get_u64("auth.epoch_tolerance")?,
            central_check_ms: ms(c.get_u64("central.check_interval_seconds")?),
            balance_refresh_ms: ms(c.get_u64("certs.balance_refresh_seconds")?),
            tick_ms: 50,
            bench_score: 1000,
            decision_wait_ms: c.get_u64("consensus.vote_deadline_ms")? * 3 + 2000,
            repeat_ms: 1000,
            sync_batch_decisions: c.get_u64("sync.batch_decisions")? as usize,
        })
    }

    /// A = ⌊exceed% · V / 100⌋ + 1 (master 8.2 step 6).
    pub fn approvals_for(&self, validators: usize) -> usize {
        (self.approval_exceed_percent as usize * validators) / 100 + 1
    }
}

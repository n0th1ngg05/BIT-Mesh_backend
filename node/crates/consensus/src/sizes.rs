//! Role sizes (master 8.2 steps 4 and 6; approvals 8.3).

/// Parameters that decide how many members take each role.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RoleParams {
    pub validator_percent: u32,
    pub relayer_percent: u32,
    pub backup_percent: u32,
    pub min_validators: usize,
    /// Approval needs strictly more than this percent of the validators.
    pub approval_exceed_percent: u32,
    /// Minimum battery (percent) to stay on the stand-by list.
    pub min_battery_stand: u8,
    /// Minimum battery (percent) to hold a role.
    pub min_battery_role: u8,
    /// Testbench-only small-pool rule: every role has at least one member where the pool is tiny.
    pub testbench_small: bool,
}

/// Number of members in each role and the approvals a transaction needs.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct RoleSizes {
    pub v: usize,
    pub r: usize,
    pub b: usize,
    pub approvals: usize,
}

fn ceil_percent(percent: u32, n: usize) -> usize {
    (percent as usize * n).div_ceil(100)
}

/// Sizes for a pool of `n` members. V = max(min validators, ceil(p*N/100)); R and B are ceilings of their
/// percentages with B kept below R; approvals A = floor(x*V/100)+1 (strictly more than x percent).
pub fn role_sizes(n: usize, p: &RoleParams) -> RoleSizes {
    let by_percent = ceil_percent(p.validator_percent, n);
    let (v, r) = if p.testbench_small {
        (by_percent.max(1), ceil_percent(p.relayer_percent, n).max(1))
    } else {
        (by_percent.max(p.min_validators), ceil_percent(p.relayer_percent, n))
    };
    let b = ceil_percent(p.backup_percent, n).min(r.saturating_sub(1));
    let approvals = (p.approval_exceed_percent as usize * v) / 100 + 1;
    RoleSizes { v, r, b, approvals }
}

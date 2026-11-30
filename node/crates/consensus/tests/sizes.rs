//! Phase 2, task 5: role sizes (master 8.2 step 4 and 6).
use bitmesh_consensus::{role_sizes, RoleParams};

fn prod() -> RoleParams {
    RoleParams {
        validator_percent: 30, relayer_percent: 20, backup_percent: 10, min_validators: 4, approval_exceed_percent: 70,
        min_battery_stand: 30, min_battery_role: 15, testbench_small: false,
    }
}

#[test]
fn production_sizes() {
    let p = prod();
    assert_eq!(role_sizes(50, &p).v, 15);
    assert_eq!(role_sizes(50, &p).approvals, 11);
    assert_eq!(role_sizes(100, &p).approvals, 22);
    assert_eq!(role_sizes(10, &p).v, 4);
    assert_eq!(role_sizes(10, &p).approvals, 3);
    assert_eq!(role_sizes(50, &p).r, 10);
    assert_eq!(role_sizes(50, &p).b, 5);
}

#[test]
fn thirty_validators_need_22_approvals() {
    // docs/parameters.md worked example
    assert_eq!(role_sizes(100, &prod()).v, 30);
    assert_eq!(role_sizes(100, &prod()).approvals, 22);
}

#[test]
fn approvals_are_strictly_more_than_the_percentage() {
    let p = prod();
    for n in 10..=100usize {
        let s = role_sizes(n, &p);
        assert!(s.approvals * 100 > 70 * s.v, "n={n}: {} approvals of {} is not strictly more than 70%", s.approvals, s.v);
        assert!((s.approvals - 1) * 100 <= 70 * s.v, "n={n}: one fewer approval would already exceed 70%");
        assert!(s.approvals <= s.v);
    }
}

#[test]
fn backups_never_reach_the_relayer_count() {
    let p = prod();
    for n in 10..=100usize {
        let s = role_sizes(n, &p);
        assert!(s.b < s.r, "n={n}");
    }
}

#[test]
fn testbench_small_pools() {
    let tb = RoleParams { testbench_small: true, ..prod() };
    assert_eq!(role_sizes(5, &tb).v, 2);
    assert_eq!(role_sizes(3, &tb).v, 1);
    assert_eq!(role_sizes(3, &tb).r, 1);
    assert_eq!(role_sizes(3, &tb).b, 0);
    assert_eq!(role_sizes(1, &tb).v, 1);
    assert_eq!(role_sizes(1, &tb).approvals, 1);
    assert_eq!(role_sizes(2, &tb).r, 1);
}

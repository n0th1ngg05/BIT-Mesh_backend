//! Phase 4, task 6: the node mode state machine, one test per row of master 8.1 plus the extra rules.
use bitmesh_consensus::{RoleParams, Weights};
use bitmesh_contracts::samples::{addr, capability_report, h32};
use bitmesh_contracts::{sha256, Address, AuditKind, ByteList, Envelope, Hash32, MsgType, SignatureBytes};
use bitmesh_pool::{step, Action, Mode, PoolEvent, PoolParams, PoolState, SignedCapabilityReport};

fn params() -> PoolParams {
    PoolParams {
        central_failed_checks: 3,
        probe_ms: 60_000,
        start_reports: 3,
        min_members: 5,
        gather_min_ms: 300_000,
        gather_max_ms: 600_000,
        gather_extend_ms: 60_000,
        member_settle_ms: 30_000,
        production_max_nodes: 8,
        agreement_percent: 50,
        ballot_ms: 30_000,
        stable_checks: 3,
        stable_window_ms: 60_000,
        stable_rtt_ms: 150,
        weights: Weights { reliability: 0.30, processing: 0.25, battery: 0.25, security: 0.20, security_tee: 0.7, security_strongbox: 1.0 },
        role_params: RoleParams {
            validator_percent: 30, relayer_percent: 20, backup_percent: 10, min_validators: 1, approval_exceed_percent: 70,
            min_battery_stand: 30, min_battery_role: 15, testbench_small: true,
        },
    }
}

fn me() -> Address {
    addr(1)
}

fn env_from(i: u8, msg: MsgType, sent_ms: u64) -> Envelope {
    Envelope { msg_type: msg.code(), version: 1, sender: addr(i), sent_ms, payload: ByteList::empty(), signature: SignatureBytes([0; 64]) }
}

/// A verified capability report of node `i`; a higher `i` has a higher benchmark, so it ranks higher.
fn report(i: u8, sent_ms: u64) -> SignedCapabilityReport {
    let mut r = capability_report(i);
    r.device_cert.address = addr(i);
    r.device_cert.attestation = 2;
    r.battery_pct = 90;
    r.bench_score = 1000 + 10 * i as u32;
    r.rtts = ssz_types::VariableList::new(vec![]).unwrap(); // the sample's measurements would add noise to the ranking
    SignedCapabilityReport { envelope: env_from(i, MsgType::CapabilityReport, sent_ms), report: r }
}

struct Run {
    state: PoolState,
    actions: Vec<Action>,
}

impl Run {
    fn new() -> Run {
        Run { state: PoolState::new(me()), actions: vec![] }
    }
    fn at(&mut self, now: u64, event: PoolEvent) -> &mut Run {
        let (state, mut actions) = step(self.state.clone(), event, now, &params());
        self.state = state;
        self.actions.append(&mut actions);
        self
    }
    fn mode(&self) -> Mode {
        self.state.mode
    }
    fn took(&self, f: impl Fn(&Action) -> bool) -> bool {
        self.actions.iter().any(f)
    }
    fn clear(&mut self) {
        self.actions.clear();
    }
}

fn fail() -> PoolEvent {
    PoolEvent::CentralCheck { ok: false, rtt_ms: 0 }
}
fn ok(rtt: u32) -> PoolEvent {
    PoolEvent::CentralCheck { ok: true, rtt_ms: rtt }
}

fn probing(r: &mut Run) {
    for t in 0..3 {
        r.at(t * 20_000, fail());
    }
    assert_eq!(r.mode(), Mode::Probing);
}

/// CENTRAL → PROBING → GATHERING at t = 120 000 (probing began at 40 000, window 60 000 → decision at 100 000).
fn gathering(r: &mut Run) -> u64 {
    probing(r);
    r.at(41_000, PoolEvent::LossReport { from: addr(2) }).at(42_000, PoolEvent::LossReport { from: addr(3) });
    r.at(100_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Gathering);
    100_000
}

/// Gathering with `n` members' reports in (including mine, number 1), then frozen after the max window.
fn freezing(r: &mut Run, n: u8) -> u64 {
    let start = gathering(r);
    for i in 1..=n {
        r.at(start + 1_000, PoolEvent::Report(report(i, start)));
    }
    let t = start + 600_000;
    r.at(t, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Freezing);
    t
}

fn electing(r: &mut Run, n: u8) -> u64 {
    let t = freezing(r, n) + 30_000;
    r.at(t, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Electing);
    t
}

fn my_hash(r: &Run) -> Hash32 {
    r.state.my_hash.expect("a role-list hash once electing")
}

fn ballot(from: u8, hash: Hash32) -> PoolEvent {
    PoolEvent::Ballot { from: addr(from), hash, envelope: env_from(from, MsgType::RoleBallot, 0) }
}

// ---- CENTRAL ----

#[test]
fn central_failed_checks_in_a_row_start_probing_and_publish_a_loss_report() {
    let mut r = Run::new();
    r.at(0, fail()).at(20_000, fail());
    assert_eq!(r.mode(), Mode::Central);
    assert!(!r.took(|a| matches!(a, Action::PublishLoss { .. })));
    r.at(40_000, fail());
    assert_eq!(r.mode(), Mode::Probing);
    assert!(r.took(|a| matches!(a, Action::PublishLoss { lost_since_ms: 40_000 })));
}

#[test]
fn a_healthy_check_resets_the_failure_count() {
    let mut r = Run::new();
    r.at(0, fail()).at(1, fail()).at(2, ok(10)).at(3, fail()).at(4, fail());
    assert_eq!(r.mode(), Mode::Central);
}

#[test]
fn network_interruptions_are_never_audited() {
    let mut r = Run::new();
    probing(&mut r);
    assert!(!r.took(|a| matches!(a, Action::Audit { .. })), "[P-41]");
}

// ---- PROBING ----

#[test]
fn probing_goes_back_to_central_when_central_is_healthy() {
    let mut r = Run::new();
    probing(&mut r);
    r.at(50_000, ok(20));
    assert_eq!(r.mode(), Mode::Central);
}

#[test]
fn probing_with_enough_loss_reports_gathers_and_publishes_my_report() {
    let mut r = Run::new();
    probing(&mut r);
    r.at(41_000, PoolEvent::LossReport { from: addr(2) });
    r.at(99_999, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Probing, "the probe window has not ended");
    r.at(42_000, PoolEvent::LossReport { from: addr(3) }).at(100_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Gathering, "3 reports (self included) reach start_reports");
    assert!(r.took(|a| matches!(a, Action::PublishReport)));
}

#[test]
fn probing_with_too_few_reports_returns_to_central() {
    let mut r = Run::new();
    probing(&mut r);
    r.at(41_000, PoolEvent::LossReport { from: addr(2) }).at(100_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Central, "2 reports < 3");
    // and the node keeps checking: three more failures start a new probe
    r.at(120_000, fail()).at(140_000, fail()).at(160_000, fail());
    assert_eq!(r.mode(), Mode::Probing);
}

#[test]
fn the_same_node_reporting_twice_counts_once() {
    let mut r = Run::new();
    probing(&mut r);
    r.at(41_000, PoolEvent::LossReport { from: addr(2) }).at(42_000, PoolEvent::LossReport { from: addr(2) }).at(100_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Central);
}

#[test]
fn loss_reports_from_before_the_probe_window_do_not_count() {
    let mut r = Run::new();
    // two reports arrive long before this node notices anything
    r.at(1_000, PoolEvent::LossReport { from: addr(2) }).at(2_000, PoolEvent::LossReport { from: addr(3) });
    for t in 0..3 {
        r.at(500_000 + t * 20_000, fail());
    }
    r.at(600_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Central, "old reports are stale");
}

#[test]
fn loss_reports_that_arrived_just_before_probing_still_count() {
    let mut r = Run::new();
    r.at(10_000, PoolEvent::LossReport { from: addr(2) }).at(11_000, PoolEvent::LossReport { from: addr(3) });
    r.at(20_000, fail()).at(40_000, fail()).at(60_000, fail());
    assert_eq!(r.mode(), Mode::Probing);
    r.at(120_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Gathering);
}

// ---- GATHERING ----

#[test]
fn gathering_returns_to_central_when_central_is_healthy() {
    let mut r = Run::new();
    gathering(&mut r);
    r.at(150_000, PoolEvent::Report(report(2, 150_000)));
    r.clear();
    r.at(160_000, ok(30));
    assert_eq!(r.mode(), Mode::Central);
    assert!(r.took(|a| matches!(a, Action::ReturnCentral)));
    assert!(r.state.reports.is_empty() && !r.state.pool_locked);
}

#[test]
fn gathering_freezes_after_the_minimum_window_when_no_one_new_joined_recently() {
    let mut r = Run::new();
    let start = gathering(&mut r);
    r.at(start + 10_000, PoolEvent::Report(report(2, start)));
    r.at(start + 299_999, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Gathering, "minimum window not over");
    r.clear();
    r.at(start + 300_000, PoolEvent::Tick); // 290 s since the last new member ≥ 60 s
    assert_eq!(r.mode(), Mode::Freezing);
    assert!(r.took(|a| matches!(a, Action::PublishMemberSet { .. })));
}

#[test]
fn gathering_waits_while_new_members_keep_arriving() {
    let mut r = Run::new();
    let start = gathering(&mut r);
    r.at(start + 280_000, PoolEvent::Report(report(2, start)));
    r.at(start + 300_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Gathering, "a member joined 20 s ago, less than the 60 s extension");
    r.at(start + 339_999, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Gathering);
    r.at(start + 340_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Freezing, "60 s without a new member");
}

#[test]
fn gathering_freezes_at_the_maximum_window_whatever_happens() {
    let mut r = Run::new();
    let start = gathering(&mut r);
    r.at(start + 599_000, PoolEvent::Report(report(2, start)));
    r.at(start + 599_999, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Gathering);
    r.at(start + 600_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Freezing);
}

#[test]
fn a_known_member_resending_a_report_is_not_a_new_member() {
    let mut r = Run::new();
    let start = gathering(&mut r);
    r.at(start + 10_000, PoolEvent::Report(report(2, start)));
    r.at(start + 290_000, PoolEvent::Report(report(2, start + 1))); // refreshed report, same node
    r.at(start + 300_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Freezing);
}

#[test]
fn member_sets_announced_by_others_are_merged() {
    let mut r = Run::new();
    let start = gathering(&mut r);
    r.at(start + 1_000, PoolEvent::MemberSet((1..=4).map(|i| report(i, start)).collect()));
    assert_eq!(r.state.reports.len(), 4);
}

// ---- FREEZING ----

#[test]
fn freezing_with_enough_members_elects_computes_roles_and_publishes_my_ballot() {
    let mut r = Run::new();
    let t = freezing(&mut r, 6);
    r.clear();
    r.at(t + 29_999, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Freezing, "settle time not over");
    r.at(t + 30_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Electing);
    let expected_id = sha256(&(1..=6u8).flat_map(|i| addr(i).0).collect::<Vec<u8>>());
    assert_eq!(r.state.pool_id, Some(expected_id), "SHA-256 of the sorted member addresses [P-05]");
    let roles = r.state.roles.clone().unwrap();
    assert_eq!(roles.pool_id, expected_id);
    assert!(r.took(|a| matches!(a, Action::PublishBallot { hash, pool_id } if *hash == my_hash(&r) && *pool_id == expected_id)));
    assert!(roles.validators.len() >= 1 && !roles.relayers.is_empty());
}

#[test]
fn freezing_with_too_few_members_goes_back_to_gathering_with_a_new_window() {
    let mut r = Run::new();
    let t = freezing(&mut r, 4); // min_members is 5
    r.at(t + 30_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Gathering);
    assert_eq!(r.state.gather_started_ms, t + 30_000, "a new window starts now");
    r.at(t + 30_000 + 299_999, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Gathering, "the minimum window of the new round has not passed");
    r.at(t + 30_000 + 300_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Freezing, "minimum window over and no new member");
}

#[test]
fn reports_arriving_while_freezing_still_count_towards_the_member_set() {
    let mut r = Run::new();
    let t = freezing(&mut r, 4);
    r.at(t + 10_000, PoolEvent::Report(report(5, t)));
    r.at(t + 30_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Electing);
}

#[test]
fn more_than_the_maximum_nodes_only_the_top_scored_form_the_pool() {
    let mut r = Run::new();
    let t = freezing(&mut r, 10); // production_max_nodes is 8; nodes 3..=10 score highest (bench grows with the number)
    r.at(t + 30_000, PoolEvent::Tick);
    // node 1 (me) and node 2 are the two lowest scores and are cut [P-05]
    assert_eq!(r.mode(), Mode::Gathering, "I was not among the top-scoring nodes");
    assert_eq!(r.state.pool_id, None);
}

#[test]
fn the_cap_keeps_exactly_the_top_scoring_nodes_when_i_am_one_of_them() {
    let mut r = Run::new();
    let start = gathering(&mut r);
    // my own report gets the best benchmark so that I stay in
    let mut mine = report(1, start);
    mine.report.bench_score = 99_999;
    r.at(start + 1_000, PoolEvent::Report(mine));
    for i in 2..=10 {
        r.at(start + 1_000, PoolEvent::Report(report(i, start)));
    }
    r.at(start + 600_000, PoolEvent::Tick);
    r.at(start + 630_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Electing);
    let members = r.state.members.clone();
    assert_eq!(members.len(), 8);
    assert!(members.contains(&me()));
    assert!(!members.contains(&addr(2)) && !members.contains(&addr(3)), "the two weakest are cut: {members:?}");
}

// ---- ELECTING ----

#[test]
fn electing_with_more_than_half_agreeing_enters_the_pool_locked() {
    let mut r = Run::new();
    let t = electing(&mut r, 6);
    let h = my_hash(&r);
    r.clear();
    r.at(t + 1_000, ballot(1, h)).at(t + 1_100, ballot(2, h)).at(t + 1_200, ballot(3, h));
    assert_eq!(r.mode(), Mode::Electing, "3 of 6 is exactly 50%, not more than 50%");
    r.at(t + 1_300, ballot(4, h));
    assert_eq!(r.mode(), Mode::Pooled);
    assert!(r.state.pool_locked, "[N-01]");
    let entered = r.actions.iter().find_map(|a| if let Action::EnterPool(e) = a { Some(e.clone()) } else { None }).expect("EnterPool");
    assert_eq!(entered.roles, r.state.roles.clone().unwrap());
    assert_eq!(entered.ballots.len(), 4, "every signed ballot envelope travels with EnterPool");
    assert!(r.took(|a| matches!(a, Action::Audit { kind: AuditKind::ElectionResult, .. })));
}

#[test]
fn ballots_for_another_role_list_do_not_count() {
    let mut r = Run::new();
    let t = electing(&mut r, 6);
    let h = my_hash(&r);
    for i in 1..=3 {
        r.at(t + 1_000, ballot(i, h));
    }
    for i in 4..=6 {
        r.at(t + 1_000, ballot(i, h_other()));
    }
    assert_eq!(r.mode(), Mode::Electing);
}

fn h_other() -> Hash32 {
    h32(250)
}

#[test]
fn a_ballot_from_a_non_member_is_ignored() {
    let mut r = Run::new();
    let t = electing(&mut r, 6);
    let h = my_hash(&r);
    for i in 20..30 {
        r.at(t + 1_000, ballot(i, h));
    }
    assert_eq!(r.mode(), Mode::Electing);
    assert!(r.state.ballots.is_empty());
}

#[test]
fn a_member_cannot_change_its_ballot() {
    let mut r = Run::new();
    let t = electing(&mut r, 6);
    let h = my_hash(&r);
    r.at(t + 1_000, ballot(2, h_other())).at(t + 1_100, ballot(2, h));
    assert_eq!(r.state.ballots[&addr(2)].0, h_other(), "the first ballot stands");
}

#[test]
fn failing_to_agree_the_first_time_remeasures_and_freezes_again() {
    let mut r = Run::new();
    let t = electing(&mut r, 6);
    r.clear();
    r.at(t + 29_999, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Electing);
    r.at(t + 30_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Freezing);
    assert!(r.took(|a| matches!(a, Action::Remeasure)));
    // the settle timer waits for the new measurements
    r.at(t + 100_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Freezing);
    r.clear();
    r.at(t + 110_000, PoolEvent::MeasurementsRefreshed);
    assert!(r.took(|a| matches!(a, Action::PublishReport)) && r.took(|a| matches!(a, Action::PublishMemberSet { .. })));
    r.at(t + 139_999, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Freezing);
    r.at(t + 140_000, PoolEvent::Tick);
    assert_eq!(r.mode(), Mode::Electing, "a second attempt");
}

#[test]
fn failing_twice_goes_back_to_gathering() {
    let mut r = Run::new();
    let t = electing(&mut r, 6);
    r.at(t + 30_000, PoolEvent::Tick); // first failure → FREEZING
    r.at(t + 40_000, PoolEvent::MeasurementsRefreshed);
    r.at(t + 70_000, PoolEvent::Tick); // → ELECTING again
    assert_eq!(r.mode(), Mode::Electing);
    r.at(t + 100_000, PoolEvent::Tick); // ballot window over again
    assert_eq!(r.mode(), Mode::Gathering);
    assert_eq!(r.state.gather_started_ms, t + 100_000);
}

// ---- POOLED and REINTEGRATING ----

fn pooled(r: &mut Run) -> u64 {
    let t = electing(r, 6);
    let h = my_hash(r);
    for i in 1..=4 {
        r.at(t + 1_000, ballot(i, h));
    }
    assert_eq!(r.mode(), Mode::Pooled);
    t + 1_000
}

#[test]
fn stable_fast_central_checks_start_reintegration() {
    let mut r = Run::new();
    let t = pooled(&mut r);
    r.clear();
    r.at(t + 1_000, ok(100)).at(t + 20_000, ok(120));
    assert_eq!(r.mode(), Mode::Pooled);
    r.at(t + 40_000, ok(149));
    assert_eq!(r.mode(), Mode::Reintegrating);
    assert!(r.took(|a| matches!(a, Action::StartReintegration)));
    assert!(r.state.pool_locked, "still locked until the sync is done");
}

#[test]
fn a_slow_or_failed_check_restarts_the_stability_count() {
    let mut r = Run::new();
    let t = pooled(&mut r);
    r.at(t + 1_000, ok(100)).at(t + 2_000, ok(100)).at(t + 3_000, ok(150)); // 150 is not under 150
    assert_eq!(r.mode(), Mode::Pooled);
    r.at(t + 4_000, ok(100)).at(t + 5_000, ok(100));
    assert_eq!(r.mode(), Mode::Pooled, "the slow check cleared the earlier ones");
    r.at(t + 6_000, fail()).at(t + 7_000, ok(100)).at(t + 8_000, ok(100));
    assert_eq!(r.mode(), Mode::Pooled, "a failure clears them too");
    r.at(t + 9_000, ok(100));
    assert_eq!(r.mode(), Mode::Reintegrating);
}

#[test]
fn checks_older_than_the_stability_window_do_not_count() {
    let mut r = Run::new();
    let t = pooled(&mut r);
    r.at(t + 1_000, ok(100)).at(t + 30_000, ok(100)).at(t + 61_001, ok(100));
    assert_eq!(r.mode(), Mode::Pooled, "the first check is more than 60 s old");
}

fn reintegrating(r: &mut Run, as_primary: bool) -> u64 {
    let t = pooled(r);
    if as_primary {
        // make me the primary: the role list is whatever the election produced, so patch it for this test
        let mut roles = r.state.roles.clone().unwrap();
        roles.primary = me();
        r.state.roles = Some(roles);
    }
    r.at(t + 1_000, ok(10)).at(t + 2_000, ok(10)).at(t + 3_000, ok(10));
    assert_eq!(r.mode(), Mode::Reintegrating);
    r.clear();
    t + 3_000
}

#[test]
fn the_primary_returns_to_central_when_central_acknowledged_the_sync() {
    let mut r = Run::new();
    let t = reintegrating(&mut r, true);
    r.at(t + 1_000, PoolEvent::SyncFinished);
    assert_eq!(r.mode(), Mode::Central);
    assert!(!r.state.pool_locked);
    assert!(r.took(|a| matches!(a, Action::ReturnCentral)));
    assert!(r.took(|a| matches!(a, Action::Audit { kind: AuditKind::SyncEvent, .. })));
}

#[test]
fn others_need_the_upload_and_a_balance_certificate_with_in_pool_false() {
    let mut r = Run::new();
    let t = reintegrating(&mut r, false);
    assert_ne!(r.state.roles.clone().unwrap().primary, me());
    r.at(t + 1_000, PoolEvent::SyncFinished);
    assert_eq!(r.mode(), Mode::Reintegrating, "history uploaded, certificate still missing");
    r.at(t + 2_000, PoolEvent::BalanceCertInPoolFalse);
    assert_eq!(r.mode(), Mode::Central);
    assert!(!r.state.pool_locked);
}

#[test]
fn the_certificate_may_arrive_before_the_upload_finishes() {
    let mut r = Run::new();
    let t = reintegrating(&mut r, false);
    r.at(t + 1_000, PoolEvent::BalanceCertInPoolFalse);
    assert_eq!(r.mode(), Mode::Reintegrating);
    r.at(t + 2_000, PoolEvent::SyncFinished);
    assert_eq!(r.mode(), Mode::Central);
}

#[test]
fn back_in_central_everything_about_the_old_pool_is_forgotten() {
    let mut r = Run::new();
    let t = reintegrating(&mut r, true);
    r.at(t + 1_000, PoolEvent::SyncFinished);
    let s = &r.state;
    assert!(s.reports.is_empty() && s.ballots.is_empty() && s.members.is_empty() && s.roles.is_none() && s.pool_id.is_none());
    assert_eq!(s.failed_checks, 0);
}

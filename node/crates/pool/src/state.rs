//! The node mode state machine (master 8.1, 8.2) as a pure function.
//!
//! Readings of the table where the master is silent are marked `[OPEN-057]` and listed in `docs/open-items.md`.
use std::collections::BTreeMap;

use bitmesh_consensus::{assign_roles, rank, role_list_hash, role_sizes, Candidate, RttMatrix};
use bitmesh_contracts::{sha256, Address, AuditKind, Envelope, Hash32, RoleList};

use crate::events::{Action, PoolEntry, PoolEvent, SignedCapabilityReport};
use crate::PoolParams;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Mode {
    Central,
    Probing,
    Gathering,
    Freezing,
    Electing,
    Pooled,
    Reintegrating,
}

impl Mode {
    pub fn name(&self) -> &'static str {
        match self {
            Mode::Central => "CENTRAL",
            Mode::Probing => "PROBING",
            Mode::Gathering => "GATHERING",
            Mode::Freezing => "FREEZING",
            Mode::Electing => "ELECTING",
            Mode::Pooled => "POOLED",
            Mode::Reintegrating => "REINTEGRATING",
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct PoolState {
    pub me: Address,
    pub mode: Mode,
    /// When the current mode (or, in FREEZING, the current settle period) began.
    pub entered_ms: u64,
    pub failed_checks: u32,
    /// Loss reports by sender, with the time they arrived.
    pub loss: BTreeMap<Address, u64>,
    pub reports: BTreeMap<Address, SignedCapabilityReport>,
    pub gather_started_ms: u64,
    pub last_new_member_ms: u64,
    /// The members the election runs over (after the production cap), sorted by address.
    pub members: Vec<Address>,
    pub pool_id: Option<Hash32>,
    pub roles: Option<RoleList>,
    pub my_hash: Option<Hash32>,
    /// Sender → (role-list hash, signed envelope). The first ballot of a member stands.
    pub ballots: BTreeMap<Address, (Hash32, Envelope)>,
    /// Failed elections since the last GATHERING window began.
    pub failed_elections: u8,
    /// FREEZING after a failed election: the settle timer waits for `MeasurementsRefreshed`.
    pub awaiting_remeasure: bool,
    pub pool_locked: bool,
    /// Times of the successful, fast central checks while POOLED.
    pub stable: Vec<u64>,
    pub sync_finished: bool,
    pub cert_cleared: bool,
}

impl PoolState {
    pub fn new(me: Address) -> PoolState {
        PoolState {
            me,
            mode: Mode::Central,
            entered_ms: 0,
            failed_checks: 0,
            loss: BTreeMap::new(),
            reports: BTreeMap::new(),
            gather_started_ms: 0,
            last_new_member_ms: 0,
            members: Vec::new(),
            pool_id: None,
            roles: None,
            my_hash: None,
            ballots: BTreeMap::new(),
            failed_elections: 0,
            awaiting_remeasure: false,
            pool_locked: false,
            stable: Vec::new(),
            sync_finished: false,
            cert_cleared: false,
        }
    }

    fn is_primary(&self) -> bool {
        self.roles.as_ref().is_some_and(|r| r.primary == self.me)
    }

    fn enter(&mut self, mode: Mode, now: u64, out: &mut Vec<Action>) {
        out.push(Action::Telemetry { kind: "mode_change", detail: format!("{} -> {}", self.mode.name(), mode.name()) });
        self.mode = mode;
        self.entered_ms = now;
    }

    /// Back to CENTRAL: forget everything about pool forming, unlock.
    fn return_central(&mut self, now: u64, out: &mut Vec<Action>) {
        self.enter(Mode::Central, now, out);
        self.failed_checks = 0;
        self.loss.clear();
        self.reports.clear();
        self.members.clear();
        self.pool_id = None;
        self.roles = None;
        self.my_hash = None;
        self.ballots.clear();
        self.failed_elections = 0;
        self.awaiting_remeasure = false;
        self.pool_locked = false;
        self.stable.clear();
        self.sync_finished = false;
        self.cert_cleared = false;
    }

    fn start_gathering(&mut self, now: u64, out: &mut Vec<Action>) {
        if self.mode != Mode::Gathering {
            self.enter(Mode::Gathering, now, out);
        }
        self.entered_ms = now;
        self.gather_started_ms = now;
        self.last_new_member_ms = now;
        self.members.clear();
        self.pool_id = None;
        self.roles = None;
        self.my_hash = None;
        self.ballots.clear();
        self.failed_elections = 0;
        self.awaiting_remeasure = false;
    }

    /// Adds or refreshes a report; returns true when the sender was not known.
    fn merge_report(&mut self, r: &SignedCapabilityReport) -> bool {
        match self.reports.get(&r.address()) {
            Some(old) if old.envelope.sent_ms >= r.envelope.sent_ms => false,
            Some(_) => {
                self.reports.insert(r.address(), r.clone());
                false
            }
            None => {
                self.reports.insert(r.address(), r.clone());
                true
            }
        }
    }
}

fn pool_id_of(sorted: &[Address]) -> Hash32 {
    sha256(&sorted.iter().flat_map(|a| a.0).collect::<Vec<u8>>())
}

fn candidates(reports: &BTreeMap<Address, SignedCapabilityReport>, only: Option<&[Address]>) -> Vec<Candidate> {
    reports
        .values()
        .filter(|r| only.is_none_or(|o| o.contains(&r.address())))
        .map(|r| Candidate { address: r.address(), report: r.report.clone() })
        .collect()
}

fn freeze(state: &mut PoolState, now: u64, out: &mut Vec<Action>) {
    state.enter(Mode::Freezing, now, out);
    state.awaiting_remeasure = false;
    announce(state, out);
}

fn announce(state: &PoolState, out: &mut Vec<Action>) {
    let sorted: Vec<Address> = state.reports.keys().copied().collect();
    out.push(Action::PublishMemberSet { pool_id: pool_id_of(&sorted), reports: state.reports.values().cloned().collect() });
}

/// FREEZING, settle time over: cap the member set, check the minimum, compute roles and ballot.
fn settle(state: &mut PoolState, now: u64, p: &PoolParams, out: &mut Vec<Action>) {
    let all: Vec<Address> = state.reports.keys().copied().collect(); // BTreeMap: sorted
    let mut members = all.clone();
    if all.len() > p.production_max_nodes {
        // [P-05] the top-scoring nodes form the pool, the rest return to GATHERING
        let ranked = rank(&candidates(&state.reports, None), &pool_id_of(&all), &p.weights, &p.role_params);
        members = ranked.iter().take(p.production_max_nodes).map(|r| r.address).collect();
        members.sort();
    }
    if !members.contains(&state.me) {
        state.start_gathering(now, out);
        out.push(Action::PublishReport);
        return;
    }
    if members.len() < p.min_members {
        state.start_gathering(now, out);
        out.push(Action::PublishReport);
        return;
    }
    let pool_id = pool_id_of(&members);
    let cands = candidates(&state.reports, Some(&members));
    let sizes = role_sizes(members.len(), &p.role_params);
    let ranked = rank(&cands, &pool_id, &p.weights, &p.role_params);
    match assign_roles(&ranked, &pool_id, &sizes, &RttMatrix::from_candidates(&cands)) {
        Ok(roles) => {
            let hash = role_list_hash(&roles);
            state.members = members;
            state.pool_id = Some(pool_id);
            state.roles = Some(roles);
            state.my_hash = Some(hash);
            state.ballots.clear();
            state.enter(Mode::Electing, now, out);
            out.push(Action::PublishBallot { pool_id, hash });
        }
        Err(_) => {
            // [OPEN-057] too few eligible members for the role sizes: the master has no row for it; gather again
            state.start_gathering(now, out);
            out.push(Action::PublishReport);
        }
    }
}

/// More than `election.agreement_percent` percent of the members signed the same role-list hash as mine.
fn agreed(state: &PoolState, p: &PoolParams) -> bool {
    let Some(mine) = state.my_hash else { return false };
    let same = state.ballots.values().filter(|(h, _)| *h == mine).count();
    same * 100 > p.agreement_percent as usize * state.members.len()
}

fn try_enter_pool(state: &mut PoolState, now: u64, p: &PoolParams, out: &mut Vec<Action>) {
    if state.mode != Mode::Electing || !agreed(state, p) {
        return;
    }
    state.enter(Mode::Pooled, now, out);
    state.pool_locked = true; // [N-01]
    state.failed_elections = 0;
    state.stable.clear();
    let (pool_id, roles) = (state.pool_id.expect("pool id while electing"), state.roles.clone().expect("roles while electing"));
    out.push(Action::EnterPool(PoolEntry {
        pool_id,
        roles,
        members: state.members.clone(),
        ballots: state.ballots.values().map(|(_, e)| e.clone()).collect(),
    }));
    out.push(Action::Audit { kind: AuditKind::ElectionResult, detail: format!("pool of {} members formed", state.members.len()) });
}

fn finish_reintegration(state: &mut PoolState, now: u64, out: &mut Vec<Action>) {
    let done = if state.is_primary() { state.sync_finished } else { state.sync_finished && state.cert_cleared };
    if !done {
        return;
    }
    out.push(Action::Audit { kind: AuditKind::SyncEvent, detail: "reintegration finished".to_string() });
    state.return_central(now, out);
    out.push(Action::ReturnCentral);
}

pub fn step(mut state: PoolState, event: PoolEvent, now: u64, p: &PoolParams) -> (PoolState, Vec<Action>) {
    let mut out = Vec::new();
    match event {
        PoolEvent::CentralCheck { ok, rtt_ms } => match state.mode {
            Mode::Central => {
                if ok {
                    state.failed_checks = 0;
                } else {
                    state.failed_checks += 1;
                    if state.failed_checks >= p.central_failed_checks {
                        state.enter(Mode::Probing, now, &mut out);
                        state.loss.insert(state.me, now); // self included
                        out.push(Action::PublishLoss { lost_since_ms: now });
                    }
                }
            }
            Mode::Probing if ok => {
                state.return_central(now, &mut out);
            }
            Mode::Gathering if ok => {
                state.return_central(now, &mut out);
                out.push(Action::ReturnCentral);
            }
            Mode::Pooled => {
                if ok && rtt_ms < p.stable_rtt_ms {
                    state.stable.push(now);
                    // [OPEN-057] only successes inside the window count; a failure or slow check starts the count over
                    state.stable.retain(|t| now.saturating_sub(*t) <= p.stable_window_ms);
                    if state.stable.len() >= p.stable_checks as usize {
                        state.enter(Mode::Reintegrating, now, &mut out);
                        state.sync_finished = false;
                        state.cert_cleared = false;
                        out.push(Action::StartReintegration);
                    }
                } else {
                    state.stable.clear();
                }
            }
            _ => {} // FREEZING, ELECTING, REINTEGRATING: the table has no row for a central check [OPEN-057]
        },
        PoolEvent::LossReport { from } => {
            if matches!(state.mode, Mode::Central | Mode::Probing) {
                state.loss.insert(from, now);
            }
        }
        PoolEvent::Report(r) => {
            if matches!(state.mode, Mode::Gathering | Mode::Freezing) && state.merge_report(&r) {
                state.last_new_member_ms = now;
            }
        }
        PoolEvent::MemberSet(list) => {
            if matches!(state.mode, Mode::Gathering | Mode::Freezing) {
                for r in &list {
                    if state.merge_report(r) {
                        state.last_new_member_ms = now;
                    }
                }
            }
        }
        PoolEvent::Ballot { from, hash, envelope } => {
            if state.mode == Mode::Electing && state.members.contains(&from) && !state.ballots.contains_key(&from) {
                state.ballots.insert(from, (hash, envelope));
                try_enter_pool(&mut state, now, p, &mut out);
            }
        }
        PoolEvent::MeasurementsRefreshed => {
            if state.mode == Mode::Freezing && state.awaiting_remeasure {
                state.awaiting_remeasure = false;
                state.entered_ms = now; // the settle period starts when the new measurements are in
                out.push(Action::PublishReport);
                announce(&state, &mut out);
            }
        }
        PoolEvent::SyncFinished => {
            if state.mode == Mode::Reintegrating {
                state.sync_finished = true;
                finish_reintegration(&mut state, now, &mut out);
            }
        }
        PoolEvent::BalanceCertInPoolFalse => {
            if state.mode == Mode::Reintegrating {
                state.cert_cleared = true;
                finish_reintegration(&mut state, now, &mut out);
            }
        }
        PoolEvent::Tick => match state.mode {
            Mode::Probing => {
                if now.saturating_sub(state.entered_ms) >= p.probe_ms {
                    let from = state.entered_ms.saturating_sub(p.probe_ms);
                    let count = state.loss.values().filter(|t| **t >= from).count();
                    if count >= p.start_reports {
                        state.start_gathering(now, &mut out);
                        out.push(Action::PublishReport);
                    } else {
                        state.return_central(now, &mut out); // keep checking
                    }
                }
            }
            Mode::Gathering => {
                let elapsed = now.saturating_sub(state.gather_started_ms);
                let quiet = now.saturating_sub(state.last_new_member_ms);
                if elapsed >= p.gather_max_ms || (elapsed >= p.gather_min_ms && quiet >= p.gather_extend_ms) {
                    freeze(&mut state, now, &mut out);
                }
            }
            Mode::Freezing => {
                if !state.awaiting_remeasure && now.saturating_sub(state.entered_ms) >= p.member_settle_ms {
                    settle(&mut state, now, p, &mut out);
                }
            }
            Mode::Electing => {
                if now.saturating_sub(state.entered_ms) >= p.ballot_ms && !agreed(&state, p) {
                    state.failed_elections += 1;
                    state.ballots.clear();
                    state.members.clear();
                    state.pool_id = None;
                    state.roles = None;
                    state.my_hash = None;
                    if state.failed_elections == 1 {
                        // first time: re-measure, then freeze again
                        state.enter(Mode::Freezing, now, &mut out);
                        state.awaiting_remeasure = true;
                        out.push(Action::Remeasure);
                    } else {
                        state.start_gathering(now, &mut out); // second time: a new gathering window
                        state.enter_gathering_actions(&mut out);
                    }
                }
            }
            Mode::Central | Mode::Pooled | Mode::Reintegrating => {}
        },
    }
    (state, out)
}

impl PoolState {
    fn enter_gathering_actions(&self, out: &mut Vec<Action>) {
        out.push(Action::PublishReport);
    }
}

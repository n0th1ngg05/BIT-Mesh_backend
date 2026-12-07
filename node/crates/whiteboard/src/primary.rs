//! Primary duties (master 8.3 steps 5-7, 8.4): tally votes, decide, sequence, replicate, cut blocks, beacons,
//! heartbeats, replace failed validators.
use bitmesh_auth::KeyStore;
use bitmesh_consensus::TallyState;
use bitmesh_contracts::{tx_id, Address, AuditKind, Block, Decision, Heartbeat, RoleChange, SignedTx, SignedVote, TimeBeacon};
use bitmesh_consensus::Tally;
use ssz::Encode;
use ssz_types::VariableList;

use crate::{Action, Pending, Publication, Whiteboard};

pub(crate) const KIND_DECISION: u8 = 2;
/// `ReplicaUpdate.kind` of a replicated block (master 6.2).
pub const KIND_BLOCK: u8 = 3;
pub(crate) const KIND_ROLE_CHANGE: u8 = 4;

impl Whiteboard {
    /// Everyone who must get a decision: validators, backups, sender and receiver; never this node.
    fn recipients(&self, tx: &SignedTx) -> Vec<Address> {
        let mut out: Vec<Address> = vec![];
        let all = self
            .roles
            .validators
            .iter()
            .chain(self.roles.backups.iter())
            .copied()
            .chain([tx.body.sender, tx.body.receiver]);
        for a in all {
            if a != self.me && !out.contains(&a) {
                out.push(a);
            }
        }
        out
    }

    pub(crate) fn on_request(&mut self, tx: SignedTx, now_ms: u64) -> Vec<Action> {
        if !self.primary_mode {
            return vec![];
        }
        let id = tx_id(&tx.body);
        if let Some(d) = self.decided.get(&id) {
            // already numbered: say the same thing again, never number it twice
            return vec![Action::SendDecision { to: self.recipients(&tx), decision: d.clone() }];
        }
        if self.pending.contains_key(&id) {
            return vec![];
        }
        let validators: Vec<Address> = self.roles.validators.iter().copied().collect();
        let tally = Tally::new(id, &validators, self.params.approvals);
        self.pending.insert(id, Pending { tx, tally, deadline_ms: now_ms + self.params.vote_deadline_ms });
        vec![]
    }

    pub(crate) fn on_vote(&mut self, vote: SignedVote, now_ms: u64) -> Vec<Action> {
        if !self.primary_mode {
            return vec![];
        }
        let id = vote.vote.tx_id;
        let Some(key) = self.keys.get(&vote.vote.validator).copied() else { return vec![] };
        let Some(p) = self.pending.get_mut(&id) else { return vec![] };
        match p.tally.add(&vote, &key) {
            TallyState::Pending => vec![],
            state => self.finalize(id, state == TallyState::Approved, now_ms),
        }
    }

    fn finalize(&mut self, id: bitmesh_contracts::Hash32, approved: bool, _now_ms: u64) -> Vec<Action> {
        let Some(p) = self.pending.remove(&id) else { return vec![] };
        let seq = self.next_seq;
        self.next_seq += 1;
        let decision = Decision {
            seq,
            pool_id: self.pool_id,
            tx: p.tx.clone(),
            approved,
            votes: VariableList::new(p.tally.votes().to_vec()).expect("at most 64 validators"),
        };
        self.decided.insert(id, decision.clone());
        self.builder.push(decision.clone());
        let kind = if approved { AuditKind::TxApproved } else { AuditKind::TxRejected };
        vec![
            Action::SendDecision { to: self.recipients(&p.tx), decision: decision.clone() },
            self.replicate(KIND_DECISION, decision.as_ssz_bytes()),
            Action::Audit { kind, detail: format!("seq {seq}") },
        ]
    }

    pub(crate) fn primary_tick(&mut self, now_ms: u64) -> Vec<Action> {
        let mut out = vec![];
        // vote deadlines: every missing vote counts as no
        let due: Vec<_> = self.pending.iter().filter(|(_, p)| now_ms >= p.deadline_ms).map(|(k, _)| *k).collect();
        for id in due {
            if let Some(p) = self.pending.get_mut(&id) {
                let state = p.tally.finish_at_deadline();
                out.extend(self.finalize(id, state == TallyState::Approved, now_ms));
            }
        }
        if now_ms.saturating_sub(self.last_hb_sent_ms) >= self.params.heartbeat_ms {
            self.last_hb_sent_ms = now_ms;
            self.hb_seq += 1;
            out.push(Action::Publish(Publication::Heartbeat(Heartbeat { pool_id: self.pool_id, seq: self.hb_seq })));
        }
        if now_ms.saturating_sub(self.last_beacon_ms) >= self.params.beacon_interval_ms {
            self.last_beacon_ms = now_ms;
            out.push(Action::Publish(Publication::TimeBeacon(TimeBeacon { pool_id: self.pool_id, pool_time_ms: now_ms })));
        }
        if self.builder.due(now_ms) {
            out.push(Action::BuildBlock);
        }
        out.extend(self.replace_failed_validators(now_ms));
        out
    }

    pub(crate) fn primary_cut_block(&mut self, ks: &dyn KeyStore, now_ms: u64, prev: Option<&Block>) -> Vec<Action> {
        if !self.primary_mode {
            return vec![];
        }
        let own_prev = self.last_block.clone();
        let Some(block) = self.builder.build(ks, now_ms, prev.or(own_prev.as_ref())) else { return vec![] };
        self.last_block = Some(block.clone());
        vec![
            self.replicate(KIND_BLOCK, block.as_ssz_bytes()),
            Action::Telemetry { kind: "block_built", detail: format!("height {}", block.height) },
        ]
    }

    /// Master 8.4: a validator unreachable for `validator_failure_ms` is replaced by the top stand-by member.
    fn replace_failed_validators(&mut self, now_ms: u64) -> Vec<Action> {
        let due: Vec<Address> = self
            .unreachable
            .iter()
            .filter(|(_, since)| now_ms.saturating_sub(**since) >= self.params.validator_failure_ms)
            .map(|(a, _)| *a)
            .collect();
        let mut out = vec![];
        for failed in due {
            if self.standby.is_empty() {
                if self.exhausted_reported.insert(failed) {
                    out.push(Action::Telemetry { kind: "standby_exhausted", detail: format!("no replacement for {failed:?}") });
                }
                continue;
            }
            let replacement = self.standby.remove(0);
            self.unreachable.remove(&failed);
            let rc = RoleChange {
                pool_id: self.pool_id,
                seq: self.log.len() as u64 + 1,
                failed,
                replacement,
                role: 1,
            };
            self.apply_role_change(&rc);
            out.push(Action::Publish(Publication::RoleChange(rc.clone())));
            out.push(self.replicate(KIND_ROLE_CHANGE, rc.as_ssz_bytes()));
            out.push(Action::Audit { kind: AuditKind::WhiteboardChange, detail: format!("validator {failed:?} replaced by {replacement:?}") });
        }
        out
    }

    /// Apply a role change to the role list and remember it. Role 1 = validator, role 3 = primary.
    pub(crate) fn apply_role_change(&mut self, rc: &RoleChange) {
        match rc.role {
            1 => {
                let v: Vec<Address> =
                    self.roles.validators.iter().map(|a| if *a == rc.failed { rc.replacement } else { *a }).collect();
                self.roles.validators = VariableList::new(v).expect("same length");
                self.standby.retain(|a| *a != rc.replacement);
            }
            3 => {
                self.failed_primaries.insert(rc.failed);
                self.roles.primary = rc.replacement;
                let b: Vec<Address> = self.roles.backups.iter().copied().filter(|a| *a != rc.replacement).collect();
                self.roles.backups = VariableList::new(b).expect("fewer");
            }
            _ => {}
        }
        self.role_changes.push(rc.clone());
    }
}

//! Failover (master 8.4): after `whiteboard.failover_missed` heartbeats are missed, or when a decision does
//! not recount, the highest-ranked live backup is the primary. Every backup works this out the same way from
//! the role list (backups are listed best first); only the chosen one publishes `RoleChange{role=3}`.
use bitmesh_contracts::{AuditKind, RoleChange};
use ssz::Encode;

use crate::primary::KIND_ROLE_CHANGE;
use crate::{Action, Publication, Whiteboard};

impl Whiteboard {
    pub(crate) fn failover(&mut self, now_ms: u64) -> Vec<Action> {
        let old = self.roles.primary;
        self.failed_primaries.insert(old);
        self.last_hb_seen_ms = now_ms;
        let Some(next) = self.roles.backups.iter().copied().find(|b| !self.failed_primaries.contains(b)) else {
            return vec![Action::Audit { kind: AuditKind::WhiteboardChange, detail: format!("primary {old:?} lost and no live backup is left") }];
        };
        let rc = RoleChange { pool_id: self.pool_id, seq: self.log.len() as u64 + 1, failed: old, replacement: next, role: 3 };
        if next != self.me {
            // somebody else is next; follow without announcing
            self.apply_role_change(&rc);
            return vec![Action::Telemetry { kind: "failover_follow", detail: format!("{next:?} takes over from {old:?}") }];
        }
        self.apply_role_change(&rc);
        self.promote(now_ms);
        vec![
            Action::Publish(Publication::RoleChange(rc.clone())),
            self.replicate(KIND_ROLE_CHANGE, rc.as_ssz_bytes()),
            Action::Audit { kind: AuditKind::WhiteboardChange, detail: format!("primary {old:?} replaced by {:?}", self.me) },
        ]
    }

    /// A replicated `RoleChange` from the primary: apply it unless already known.
    pub(crate) fn follow_role_change(&mut self, rc: RoleChange, now_ms: u64) -> Vec<Action> {
        let known = match rc.role {
            3 => self.roles.primary == rc.replacement,
            1 => !self.roles.validators.contains(&rc.failed),
            _ => true,
        };
        if known {
            return vec![];
        }
        self.apply_role_change(&rc);
        if rc.role == 3 && rc.replacement == self.me {
            self.promote(now_ms);
        }
        vec![]
    }

    /// Become the primary: unblocked decisions go to a fresh block builder; the sequence number resumes from
    /// the replicated decisions, so no transaction is numbered twice.
    fn promote(&mut self, now_ms: u64) {
        self.primary_mode = true;
        self.builder = bitmesh_ledger::BlockBuilder::new(
            self.pool_id,
            self.params.block_interval_ms,
            self.params.block_max_decisions,
            now_ms,
        );
        for d in std::mem::take(&mut self.unblocked) {
            self.builder.push(d);
        }
        self.last_hb_sent_ms = now_ms;
        self.last_beacon_ms = now_ms;
    }
}

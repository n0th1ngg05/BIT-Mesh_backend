//! Backup duties (master 8.4): store replicas in order, acknowledge, countersign blocks, recount decisions.
use std::collections::HashMap;

use bitmesh_consensus::verify_vote_certificate;
use bitmesh_contracts::{Address, AuditKind, Block, BlockAck, Decision, Hash32, ReplicaAck, ReplicaUpdate, RoleChange};
use bitmesh_ledger::{block_hash, verify_block};
use ssz::Decode;

use crate::directory::{KIND_DIRECTORY, KIND_MEMBER_JOINED};
use crate::primary::{KIND_BLOCK, KIND_DECISION, KIND_ROLE_CHANGE};
use crate::{Action, Whiteboard};

impl Whiteboard {
    fn ack(&self, to: Address) -> Action {
        Action::SendAck { to, ack: ReplicaAck { pool_id: self.pool_id, seq: self.log.len() as u64 } }
    }

    pub(crate) fn on_replica(&mut self, from: Address, update: ReplicaUpdate, now_ms: u64) -> Vec<Action> {
        if self.primary_mode || update.pool_id != self.pool_id || from != self.roles.primary {
            return vec![];
        }
        let have = self.log.len() as u64;
        if update.seq <= have {
            return vec![self.ack(from)];
        }
        if update.seq > have + 1 {
            // a gap: say what was applied so the primary re-sends the rest
            return vec![self.ack(from)];
        }
        let mut out = vec![];
        match update.kind {
            KIND_DIRECTORY => self.apply_directory(update.body.as_slice()),
            KIND_DECISION => {
                let Ok(d) = Decision::from_ssz_bytes(update.body.as_slice()) else {
                    out.push(Action::Audit { kind: AuditKind::Suspicious, detail: "undecodable decision replica".into() });
                    out.extend(self.failover(now_ms));
                    return out;
                };
                let keys: HashMap<_, _> = self.keys.clone();
                if let Err(e) = verify_vote_certificate(&d, &self.roles, &keys, self.params.approvals) {
                    out.push(Action::Audit { kind: AuditKind::Suspicious, detail: format!("decision {} recount failed: {e}", d.seq) });
                    out.extend(self.failover(now_ms));
                    return out;
                }
                self.next_seq = self.next_seq.max(d.seq + 1);
                self.decided.insert(bitmesh_contracts::tx_id(&d.tx.body), d.clone());
                self.unblocked.push(d);
            }
            KIND_BLOCK => {
                let Ok(b) = Block::from_ssz_bytes(update.body.as_slice()) else {
                    return vec![Action::Audit { kind: AuditKind::Suspicious, detail: "undecodable block replica".into() }];
                };
                let prev_hash: Hash32 = self.last_block.as_ref().map(block_hash).unwrap_or(Hash32([0; 32]));
                let Some(key) = self.keys.get(&self.roles.primary) else { return vec![] };
                if let Err(e) = verify_block(&b, &prev_hash, key) {
                    return vec![Action::Audit { kind: AuditKind::Suspicious, detail: format!("block {} refused: {e}", b.height) }];
                }
                let in_block: Vec<u64> = b.decisions.iter().map(|d| d.seq).collect();
                self.unblocked.retain(|d| !in_block.contains(&d.seq));
                out.push(Action::AckBlock {
                    to: from,
                    ack: BlockAck { pool_id: self.pool_id, height: b.height, block_hash: block_hash(&b) },
                });
                self.last_block = Some(b);
            }
            KIND_ROLE_CHANGE => {
                if let Ok(rc) = RoleChange::from_ssz_bytes(update.body.as_slice()) {
                    out.extend(self.follow_role_change(rc, now_ms));
                }
            }
            KIND_MEMBER_JOINED => {
                let b = update.body.as_slice();
                if b.len() == 20 {
                    let mut a = [0u8; 20];
                    a.copy_from_slice(b);
                    self.add_standby(Address(a));
                }
            }
            _ => {}
        }
        self.log.push(update);
        out.push(self.ack(from));
        out
    }

    /// Primary side: a backup's ack; anything after it is sent again, to that backup only.
    pub(crate) fn on_ack(&mut self, from: Address, ack: ReplicaAck) -> Vec<Action> {
        if !self.primary_mode || ack.pool_id != self.pool_id || !self.roles.backups.contains(&from) {
            return vec![];
        }
        let have = ack.seq as usize;
        if have >= self.log.len() {
            return vec![];
        }
        self.log[have..].iter().map(|u| Action::Replicate { to: vec![from], update: u.clone() }).collect()
    }

    pub(crate) fn backup_tick(&mut self, now_ms: u64) -> Vec<Action> {
        let limit = self.params.heartbeat_ms.saturating_mul(self.params.failover_missed);
        if now_ms.saturating_sub(self.last_hb_seen_ms) >= limit {
            return self.failover(now_ms);
        }
        vec![]
    }
}

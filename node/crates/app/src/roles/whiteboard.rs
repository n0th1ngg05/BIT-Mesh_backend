//! Whiteboard glue: feeds the pure `bitmesh_whiteboard::Whiteboard` with events and carries out its actions.
use std::collections::HashMap;

use bitmesh_consensus::{rank, standby, Candidate};
use bitmesh_contracts::{
    Address, AuditKind, ConsensusRequest, Envelope, Hash32, MsgType, ReplicaAck, ReplicaUpdate, RoleChange, RoleList, SignedVote,
};
use bitmesh_whiteboard::{Action, Publication, WbEvent, Whiteboard};
use bitmesh_audit::EventBody;
use bitmesh_network::Topic;
use ssz::{Decode, Encode};
use ssz_types::VariableList;

use crate::runtime::{role_change_of, Internal, Node};

/// Apply a role change to a role list the way the whiteboard does (role 1 = validator, role 3 = primary).
pub(crate) fn apply_to_roles(roles: &mut RoleList, rc: &RoleChange) {
    match rc.role {
        1 => {
            let v: Vec<Address> = roles.validators.iter().map(|a| if *a == rc.failed { rc.replacement } else { *a }).collect();
            roles.validators = VariableList::new(v).expect("same length");
        }
        3 => {
            roles.primary = rc.replacement;
            let b: Vec<Address> = roles.backups.iter().copied().filter(|a| *a != rc.replacement).collect();
            roles.backups = VariableList::new(b).expect("fewer");
        }
        _ => {}
    }
}

impl Node {
    pub(crate) fn make_whiteboard(&self, roles: &RoleList, members: &[Address], pool_id: Hash32, start_ms: u64) -> Option<Whiteboard> {
        if roles.primary != self.me && !roles.backups.contains(&self.me) {
            return None;
        }
        let cands: Vec<Candidate> =
            members.iter().filter_map(|a| self.known.get(a)).map(|r| Candidate { address: r.address(), report: r.report.clone() }).collect();
        let ranked = rank(&cands, &pool_id, &self.cfg.pool.weights, &self.cfg.pool.role_params);
        let stand = standby(&ranked, roles);
        let keys: HashMap<_, _> = members.iter().filter_map(|a| self.key_of(a).map(|k| (*a, k))).collect();
        let mut params = self.cfg.whiteboard.clone();
        params.approvals = self.cfg.approvals_for(roles.validators.len());
        // [OPEN-060] members enter POOLED one after another: a backup's heartbeat clock starts one ballot window after
        // the pool formed (the primary's own starts at once), so a backup that pooled first does not fail over from a primary that is still electing.
        let clock_start = if roles.primary == self.me { start_ms } else { start_ms.saturating_add(self.cfg.pool.ballot_ms) };
        Whiteboard::new(self.me, roles.clone(), stand, keys, params, clock_start).ok()
    }

    pub(crate) fn wb_tick(&mut self) {
        let now = self.now();
        let Some(wb) = self.ctx.as_mut().and_then(|c| c.wb.as_mut()) else { return };
        let actions = wb.handle(WbEvent::Tick, now);
        self.exec_wb(actions);
    }

    pub(crate) fn peer_failed(&mut self, a: Address) {
        let now = self.now();
        let Some(c) = self.ctx.as_mut() else { return };
        if !c.roles.validators.contains(&a) {
            return;
        }
        if let Some(wb) = c.wb.as_mut() {
            let actions = wb.handle(WbEvent::ValidatorUnreachable { address: a, since_ms: now }, now);
            self.exec_wb(actions);
        }
    }

    pub(crate) fn peer_ok(&mut self, a: Address) {
        let now = self.now();
        if let Some(wb) = self.ctx.as_mut().and_then(|c| c.wb.as_mut()) {
            wb.handle(WbEvent::ValidatorReachable { address: a }, now);
        }
    }

    pub(crate) fn on_consensus_request(&mut self, env: Envelope) -> Vec<Envelope> {
        let now = self.now();
        let Some(c) = self.ctx.as_mut() else { return vec![self.ok_reply(4)] };
        let Some(wb) = c.wb.as_mut().filter(|w| w.is_primary()) else { return vec![self.ok_reply(4)] };
        let Ok(req) = ConsensusRequest::from_ssz_bytes(env.payload.as_slice()) else { return vec![self.ok_reply(1)] };
        let Some(tx) = c.held_txs.get(&req.tx_id).cloned() else { return vec![self.ok_reply(1)] };
        if req.sender != env.sender || tx.body.sender != env.sender {
            return vec![self.ok_reply(2)];
        }
        let mut actions = wb.handle(WbEvent::ConsensusRequest { tx }, now);
        for sv in c.early_votes.remove(&req.tx_id).unwrap_or_default() {
            actions.extend(wb.handle(WbEvent::Vote(sv), now));
        }
        self.exec_wb(actions);
        vec![self.ok_reply(0)]
    }

    pub(crate) fn on_signed_vote(&mut self, env: Envelope) -> Vec<Envelope> {
        let now = self.now();
        let Some(c) = self.ctx.as_mut() else { return vec![self.ok_reply(4)] };
        let Ok(sv) = SignedVote::from_ssz_bytes(env.payload.as_slice()) else { return vec![self.ok_reply(1)] };
        if sv.vote.validator != env.sender || sv.vote.pool_id != c.pool_id {
            return vec![self.ok_reply(2)];
        }
        if let Some(wb) = c.wb.as_mut() {
            if wb.is_primary() && c.early_votes.len() < 1024 {
                // [OPEN-060] keep the vote in case the consensus request is still on its way
                let list = c.early_votes.entry(sv.vote.tx_id).or_default();
                if list.len() < 64 {
                    list.push(sv.clone());
                }
            }
            let actions = wb.handle(WbEvent::Vote(sv), now);
            self.exec_wb(actions);
        }
        vec![self.ok_reply(0)]
    }

    /// Backup side of `ReplicaUpdate→ReplicaAck` (master 6.5); a block replica is also answered with its `BlockAck`.
    pub(crate) fn on_replica_update(&mut self, from: Address, env: Envelope) -> Vec<Envelope> {
        let now = self.now();
        let Some(c) = self.ctx.as_mut() else { return vec![self.ok_reply(4)] };
        let Some(wb) = c.wb.as_mut() else { return vec![self.ok_reply(2)] };
        let Ok(update) = ReplicaUpdate::from_ssz_bytes(env.payload.as_slice()) else { return vec![self.ok_reply(1)] };
        let block = (update.kind == bitmesh_whiteboard::KIND_BLOCK).then(|| crate::roles::sync::block_of(update.body.as_slice())).flatten();
        let actions = wb.handle(WbEvent::Replica { from, update }, now);
        let mut replies = vec![];
        let mut rest = vec![];
        for a in actions {
            match a {
                Action::SendAck { ack, .. } => replies.push(self.seal(MsgType::ReplicaAck, ack.as_ssz_bytes())),
                Action::AckBlock { ack, .. } => {
                    if let Some(b) = &block {
                        let _ = self.store.put_block(b);
                    }
                    replies.push(self.seal(MsgType::BlockAck, ack.as_ssz_bytes()));
                }
                other => rest.push(other),
            }
        }
        self.exec_wb(rest);
        if replies.is_empty() {
            replies.push(self.ok_reply(0));
        }
        replies
    }

    pub(crate) fn on_replica_reply(&mut self, from: Address, envs: Vec<Envelope>) {
        let now = self.now();
        for e in envs {
            if e.msg_type().ok() == Some(MsgType::ReplicaAck) {
                if let (Ok(ack), Some(wb)) = (ReplicaAck::from_ssz_bytes(e.payload.as_slice()), self.ctx.as_mut().and_then(|c| c.wb.as_mut())) {
                    let actions = wb.handle(WbEvent::ReplicaAck { from, ack }, now);
                    self.exec_wb(actions);
                }
            }
        }
    }

    pub(crate) fn on_control_gossip(&mut self, t: MsgType, env: Envelope) {
        let now = self.now();
        if !self.signed_by_known(&env) {
            return;
        }
        let Some(c) = self.ctx.as_mut() else { return };
        match t {
            MsgType::Heartbeat => {
                if env.sender == c.roles.primary {
                    if let (Ok(h), Some(wb)) = (bitmesh_contracts::Heartbeat::from_ssz_bytes(env.payload.as_slice()), c.wb.as_mut()) {
                        wb.handle(WbEvent::Heartbeat(h), now);
                    }
                }
            }
            MsgType::RoleChange => {
                let Some(rc) = role_change_of(&env) else { return };
                let allowed = match rc.role {
                    1 => env.sender == c.roles.primary && c.roles.validators.contains(&rc.failed),
                    3 => env.sender == rc.replacement && c.roles.backups.contains(&rc.replacement),
                    _ => false,
                };
                if !allowed || rc.pool_id != c.pool_id {
                    return;
                }
                apply_to_roles(&mut c.roles, &rc);
                c.role_change_envs.push(env);
                self.tel(EventBody::WhiteboardChange { detail: Some(format!("role {} {:?} -> {:?}", rc.role, rc.failed, rc.replacement)) });
                self.persist_pool_pub();
            }
            _ => {}
        }
    }

    pub(crate) fn exec_wb(&mut self, actions: Vec<Action>) {
        for a in actions {
            match a {
                Action::SendDecision { to, decision } => {
                    let env = self.seal(MsgType::Decision, decision.as_ssz_bytes());
                    for peer in to {
                        let (net, e, tx) = (self.net.clone(), env.clone(), self.int_tx.clone());
                        tokio::spawn(async move {
                            let msg = match net.send(&peer, e).await {
                                Ok(()) => Internal::PeerOk(peer),
                                Err(_) => Internal::PeerFailed(peer),
                            };
                            let _ = tx.send(msg);
                        });
                    }
                    // the primary applies its own decision like everybody else
                    self.apply_decision(decision);
                }
                Action::Replicate { to, update } => {
                    if update.kind == bitmesh_whiteboard::KIND_BLOCK {
                        if let Some(b) = crate::roles::sync::block_of(update.body.as_slice()) {
                            let _ = self.store.put_block(&b);
                        }
                    }
                    let env = self.seal(MsgType::ReplicaUpdate, update.as_ssz_bytes());
                    for peer in to {
                        let (net, e, tx) = (self.net.clone(), env.clone(), self.int_tx.clone());
                        tokio::spawn(async move {
                            if let Ok(envs) = net.request(&peer, e).await {
                                let _ = tx.send(Internal::ReplicaReply { from: peer, envs });
                            }
                        });
                    }
                }
                Action::SendAck { .. } | Action::AckBlock { .. } => {}
                Action::Publish(p) => self.publish_control(p),
                Action::BuildBlock => {
                    let now = self.now();
                    let ks = self.ks.clone();
                    let more = self.ctx.as_mut().and_then(|c| c.wb.as_mut()).map(|wb| wb.cut_block(ks.as_ref(), now, None)).unwrap_or_default();
                    self.exec_wb(more);
                }
                Action::Audit { kind, detail } => {
                    if kind == AuditKind::Suspicious {
                        self.tel(EventBody::Suspicious { detail: detail.clone() });
                    }
                    self.record_audit(kind, &detail, self.me);
                }
                Action::Telemetry { kind, detail } => match kind {
                    "block_built" => {
                        let height = detail.trim_start_matches("height ").parse().unwrap_or(0);
                        self.tel(EventBody::BlockCreated { height, decisions: 0 });
                    }
                    _ => self.tel(EventBody::WhiteboardChange { detail: Some(format!("{kind}: {detail}")) }),
                },
            }
        }
    }

    fn publish_control(&mut self, p: Publication) {
        let Some(pool_id) = self.ctx.as_ref().map(|c| c.pool_id) else { return };
        let (t, payload, rc) = match p {
            Publication::TimeBeacon(b) => (MsgType::TimeBeacon, b.as_ssz_bytes(), None),
            Publication::Heartbeat(h) => (MsgType::Heartbeat, h.as_ssz_bytes(), None),
            Publication::RoleChange(r) => (MsgType::RoleChange, r.as_ssz_bytes(), Some(r)),
        };
        let env = self.seal(t, payload);
        let _ = self.net.publish(Topic::Control(pool_id), env.clone());
        if t == MsgType::Heartbeat {
            // [OPEN-060] master 8.4 says a validator "unreachable" is replaced but not how the primary finds out: the
            // heartbeat also goes straight to every validator, and a failed send is the unreachable signal.
            let targets: Vec<Address> = self.ctx.as_ref().map(|c| c.roles.validators.iter().copied().filter(|a| *a != self.me).collect()).unwrap_or_default();
            for peer in targets {
                let (net, e, tx) = (self.net.clone(), env.clone(), self.int_tx.clone());
                tokio::spawn(async move {
                    let msg = match net.send(&peer, e).await {
                        Ok(()) => Internal::PeerOk(peer),
                        Err(_) => Internal::PeerFailed(peer),
                    };
                    let _ = tx.send(msg);
                });
            }
        }
        if let Some(rc) = rc {
            if let Some(c) = self.ctx.as_mut() {
                apply_to_roles(&mut c.roles, &rc);
                c.role_change_envs.push(env.clone());
                if let Some(wb) = c.wb.as_mut() {
                    wb.keep_role_change_envelope(env);
                }
            }
            self.tel(EventBody::WhiteboardChange { detail: Some(format!("role {} {:?} -> {:?}", rc.role, rc.failed, rc.replacement)) });
            self.persist_pool_pub();
        }
    }

    pub(crate) fn persist_pool_pub(&self) {
        self.persist_pool();
    }
}

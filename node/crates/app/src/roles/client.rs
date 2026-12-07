//! Client: builds and sends transactions (master 8.3 steps 1-3) and applies decisions to the ledger copy (step 7, 9).
use std::collections::HashMap;
use std::time::Duration;

use bitmesh_auth::proofs::make_h1;
use bitmesh_consensus::verify_vote_certificate;
use bitmesh_contracts::{
    tx_id, Address, CentralTxReceipt, CentralTxSubmit, ConsensusRequest, Decision, DecisionFetch, DirectoryLookup, Envelope,
    Hash32, MsgType, Reason, SignedTx, TxRequest,
};
use bitmesh_audit::EventBody;
use bitmesh_ledger::ApplyOutcome;
use bitmesh_pool::Mode as PoolMode;
use bitmesh_storage::StoredAccount;
use bitmesh_transaction::build_tx;
use ssz::{Decode, Encode};
use tokio::sync::oneshot;

use crate::runtime::{Internal, Node, TxOutcome};

impl Node {
    pub(crate) fn cmd_submit(&mut self, receiver: Address, amount: u64, reply: oneshot::Sender<TxOutcome>) {
        if self.in_pool_mode() {
            let Some(c) = self.ctx.as_ref() else { return };
            let Some(key) = c.pool_key else {
                let _ = reply.send(TxOutcome::refused(Hash32::default(), 0, "pool key not received yet"));
                return;
            };
            let nonce = c.ledger.account(&self.me).map(|a| a.last_nonce).unwrap_or(self.balance_cert.last_nonce) + 1;
            let tx = build_tx(self.ks.as_ref(), receiver, amount, nonce, self.now(), Some((&key, &c.pool_id)), self.cfg.rotation_s);
            self.start_pool_tx(tx, reply);
        } else {
            self.cmd_submit_central(receiver, amount, reply);
        }
    }

    pub(crate) fn build_pool_tx(&self, receiver: Address, amount: u64, nonce: Option<u64>, time_offset_ms: i64) -> Option<SignedTx> {
        let c = self.ctx.as_ref()?;
        let key = c.pool_key?;
        let nonce = nonce.unwrap_or_else(|| c.ledger.account(&self.me).map(|a| a.last_nonce).unwrap_or(self.balance_cert.last_nonce) + 1);
        Some(build_tx(self.ks.as_ref(), receiver, amount, nonce, self.now().saturating_add_signed(time_offset_ms), Some((&key, &c.pool_id)), self.cfg.rotation_s))
    }

    pub(crate) fn cmd_submit_signed(&mut self, tx: SignedTx, reply: oneshot::Sender<TxOutcome>) {
        if self.in_pool_mode() {
            self.start_pool_tx(tx, reply);
        } else {
            let _ = reply.send(TxOutcome::refused(tx_id(&tx.body), 0, "not in a pool"));
        }
    }

    fn in_pool_mode(&self) -> bool {
        self.ctx.is_some() && matches!(self.pool.mode, PoolMode::Pooled | PoolMode::Reintegrating)
    }

    /// Master 8.3 steps 1-3 in a task of its own; the decision comes back through `apply_decision`.
    fn start_pool_tx(&mut self, tx: SignedTx, reply: oneshot::Sender<TxOutcome>) {
        let id = tx_id(&tx.body);
        let Some(c) = self.ctx.as_mut() else { return };
        if c.outcomes.contains_key(&id) {
            let _ = reply.send(TxOutcome::refused(id, 5, "this transaction is already waiting for a decision"));
            return;
        }
        let (otx, orx) = oneshot::channel();
        c.outcomes.insert(id, otx);
        let _ = self.store.put_my_tx(&id, bitmesh_storage::TxDirection::Sent, "pending", &tx);
        let validators: Vec<Address> = c.roles.validators.iter().copied().collect();
        let (primary, relayers) = (c.roles.primary, c.roles.relayers.iter().copied().collect::<Vec<_>>());
        let net = self.net.clone();
        let me = self.me;
        let wait = Duration::from_millis(self.cfg.decision_wait_ms);
        let request = |to: Address| {
            let h1 = net.session_mac_key(&to).map(|k| make_h1(&k, &tx.body)).unwrap_or_default();
            self.seal(MsgType::TxRequest, TxRequest { tx: tx.clone(), h1 }.as_ssz_bytes())
        };
        let to_validators: Vec<(Address, Envelope)> = validators.iter().map(|v| (*v, request(*v))).collect();
        let primary_tx = request(primary);
        let consensus = self.seal(MsgType::ConsensusRequest, ConsensusRequest { tx_id: id, sender: me }.as_ssz_bytes());
        let lookup = self.seal(MsgType::DirectoryLookup, DirectoryLookup { address: tx.body.receiver }.as_ssz_bytes());
        tokio::spawn(async move {
            // step 1: the receiver is looked up at a relayer (the answer is not needed to go on: validators know accounts)
            for r in relayers.iter().filter(|r| **r != me) {
                if net.request(r, lookup.clone()).await.is_ok() {
                    break;
                }
            }
            // step 3: the transaction to every validator, then to the primary, then the consensus request
            for (v, env) in to_validators {
                let net = net.clone();
                tokio::spawn(async move {
                    let _ = net.request(&v, env).await;
                });
            }
            let sent = match net.send(&primary, primary_tx).await {
                Ok(()) => net.send(&primary, consensus).await,
                Err(e) => Err(e),
            };
            if let Err(e) = sent {
                let _ = reply.send(TxOutcome::refused(id, 0, &format!("the primary could not be reached: {e}")));
                return;
            }
            let out = match tokio::time::timeout(wait, orx).await {
                Ok(Ok(o)) => o,
                _ => TxOutcome::refused(id, 0, "no decision in time"),
            };
            let _ = reply.send(out);
        });
    }

    pub(crate) fn cmd_submit_central(&mut self, receiver: Address, amount: u64, reply: oneshot::Sender<TxOutcome>) {
        if self.pool.pool_locked {
            let _ = reply.send(TxOutcome::refused(Hash32::default(), Reason::PoolLocked.code(), "pool-locked: central transactions are refused [N-01]"));
            return;
        }
        let tx = build_tx(self.ks.as_ref(), receiver, amount, self.balance_cert.last_nonce + 1, self.now(), None, self.cfg.rotation_s);
        let id = tx_id(&tx.body);
        let env = self.seal(MsgType::CentralTxSubmit, CentralTxSubmit { tx }.as_ssz_bytes());
        let (central, int_tx) = (self.central.clone(), self.int_tx.clone());
        tokio::spawn(async move {
            let (outcome, cert) = match central.call(env).await {
                Ok(r) if r.msg_type().ok() == Some(MsgType::CentralTxReceipt) => match CentralTxReceipt::from_ssz_bytes(r.payload.as_slice()) {
                    Ok(rc) => (
                        TxOutcome { tx_id: id, approved: rc.approved, reason: rc.reason, seq: None, detail: None },
                        Some(Box::new(rc.balance_cert)),
                    ),
                    Err(e) => (TxOutcome::refused(id, 0, &format!("bad receipt: {e:?}")), None),
                },
                Ok(_) => (TxOutcome::refused(id, 0, "central answered with something else"), None),
                Err(e) => (TxOutcome::refused(id, 0, &format!("central: {e}")), None),
            };
            let _ = int_tx.send(Internal::CentralTxDone { reply, outcome, cert });
        });
    }

    pub(crate) fn on_decision_msg(&mut self, env: Envelope) -> Vec<Envelope> {
        match Decision::from_ssz_bytes(env.payload.as_slice()) {
            Ok(d) => {
                if self.ctx.as_ref().is_some_and(|c| c.roles.primary == env.sender || c.roles.backups.contains(&env.sender)) {
                    self.apply_decision(d);
                    vec![self.ok_reply(0)]
                } else {
                    vec![self.ok_reply(2)]
                }
            }
            Err(_) => vec![self.ok_reply(1)],
        }
    }

    /// Master 8.3 steps 7 and 9: verify the vote certificate, apply or release, ask for missing decisions.
    pub(crate) fn apply_decision(&mut self, d: Decision) {
        let keys: HashMap<_, _> = self.ctx.as_ref().map(|c| c.members.iter().filter_map(|a| self.key_of(a).map(|k| (*a, k))).collect()).unwrap_or_default();
        let approvals = self.cfg.approvals_for(self.ctx.as_ref().map(|c| c.roles.validators.len()).unwrap_or(0));
        let Some(c) = self.ctx.as_mut() else { return };
        if d.pool_id != c.pool_id {
            return;
        }
        if let Err(e) = verify_vote_certificate(&d, &c.roles, &keys, approvals) {
            let detail = format!("decision {} refused: {e}", d.seq);
            self.tel(EventBody::Suspicious { detail: detail.clone() });
            self.record_audit(bitmesh_contracts::AuditKind::Suspicious, &detail, self.me);
            return;
        }
        let id = tx_id(&d.tx.body);
        match c.ledger.apply(&d) {
            Ok(ApplyOutcome::Applied) | Ok(ApplyOutcome::Released) => {
                c.decisions.insert(d.seq, d.clone());
                let _ = self.store.put_decision(&d);
                // my own transactions are kept with their outcome for the history upload [OPEN-052]
                let status = if d.approved { "approved" } else { "rejected" };
                if d.tx.body.sender == self.me {
                    let _ = self.store.put_my_tx(&id, bitmesh_storage::TxDirection::Sent, status, &d.tx);
                } else if d.tx.body.receiver == self.me {
                    let _ = self.store.put_my_tx(&id, bitmesh_storage::TxDirection::Received, status, &d.tx);
                }
                for a in [d.tx.body.sender, d.tx.body.receiver] {
                    if let Some(s) = c.ledger.account(&a) {
                        let _ = self.store.save_account(&a, &StoredAccount { balance: s.balance, last_nonce: s.last_nonce, pending_tx: s.pending, session_spent: s.session_spent });
                    }
                }
                let reason = d.votes.iter().find(|v| !v.vote.approve).map(|v| v.vote.reason).unwrap_or(0);
                let (yes, no) = (d.votes.iter().filter(|v| v.vote.approve).count() as u32, d.votes.iter().filter(|v| !v.vote.approve).count() as u32);
                let out = TxOutcome { tx_id: id, approved: d.approved, reason: if d.approved { 0 } else { reason }, seq: Some(d.seq), detail: None };
                if let Some(o) = c.outcomes.remove(&id) {
                    let _ = o.send(out);
                }
                c.held_txs.remove(&id);
                if c.roles.primary == self.me {
                    self.tel(EventBody::TxDecided { tx_id: id.to_hex(), approved: d.approved, reason: if d.approved { 0 } else { reason }, latency_ms: 0.0, yes, no });
                }
            }
            Ok(ApplyOutcome::Gap { missing_from }) => {
                c.decisions.insert(d.seq, d.clone());
                self.fetch_decisions(missing_from);
            }
            Ok(ApplyOutcome::Duplicate) => {
                // a replay of a decided transaction: whoever waits for it gets the decision that already exists [OPEN-060]
                let id = tx_id(&d.tx.body);
                let reason = d.votes.iter().find(|v| !v.vote.approve).map(|v| v.vote.reason).unwrap_or(0);
                if let Some(o) = c.outcomes.remove(&id) {
                    let _ = o.send(TxOutcome { tx_id: id, approved: d.approved, reason: if d.approved { 0 } else { reason }, seq: Some(d.seq), detail: None });
                }
            }
            Err(_) => {}
        }
        // decisions held back by a gap may now be next in line
        let next = self.ctx.as_ref().map(|c| c.ledger.next_seq()).unwrap_or(0);
        if let Some(held) = self.ctx.as_ref().and_then(|c| c.decisions.get(&next).cloned()) {
            if self.ctx.as_ref().is_some_and(|c| !c.ledger.account(&held.tx.body.sender).is_none()) {
                self.apply_decision(held);
            }
        }
    }

    fn fetch_decisions(&mut self, from_seq: u64) {
        let me = self.me;
        let Some(c) = self.ctx.as_ref() else { return };
        if c.fetching {
            return;
        }
        let pool_id = c.pool_id;
        let targets: Vec<Address> = std::iter::once(c.roles.primary).chain(c.roles.backups.iter().copied()).filter(|a| *a != me).collect();
        if let Some(c) = self.ctx.as_mut() {
            c.fetching = true;
        }
        let env = self.seal(MsgType::DecisionFetch, DecisionFetch { pool_id, from_seq, to_seq: from_seq + 63 }.as_ssz_bytes());
        let (net, tx) = (self.net.clone(), self.int_tx.clone());
        tokio::spawn(async move {
            for t in targets {
                if let Ok(envs) = net.request(&t, env.clone()).await {
                    let _ = tx.send(Internal::FetchedDecisions(envs));
                    return;
                }
            }
            let _ = tx.send(Internal::FetchedDecisions(vec![]));
        });
    }

    pub(crate) fn on_fetched(&mut self, envs: Vec<Envelope>) {
        if let Some(c) = self.ctx.as_mut() {
            c.fetching = false;
        }
        let mut ds: Vec<Decision> = envs.iter().filter_map(|e| Decision::from_ssz_bytes(e.payload.as_slice()).ok()).collect();
        ds.sort_by_key(|d| d.seq);
        for d in ds {
            self.apply_decision(d);
        }
    }

    pub(crate) fn on_decision_fetch(&mut self, env: Envelope) -> Vec<Envelope> {
        let Some(c) = self.ctx.as_ref() else { return vec![self.ok_reply(4)] };
        let Ok(f) = DecisionFetch::from_ssz_bytes(env.payload.as_slice()) else { return vec![self.ok_reply(1)] };
        if f.pool_id != c.pool_id || !c.members.contains(&env.sender) {
            return vec![self.ok_reply(2)];
        }
        let mut out: Vec<Envelope> = c
            .decisions
            .range(f.from_seq..=f.to_seq)
            .take(64)
            .map(|(_, d)| d.clone())
            .collect::<Vec<_>>()
            .iter()
            .map(|d| self.seal(MsgType::Decision, d.as_ssz_bytes()))
            .collect();
        if out.is_empty() {
            out.push(self.ok_reply(0));
        }
        out
    }
}

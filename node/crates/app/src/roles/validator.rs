//! Validator: checks a transaction in the order of master 8.3 step 4 and votes (reason code of the first failure).
use bitmesh_auth::proofs::check_h1;
use bitmesh_contracts::{tx_id, Envelope, MsgType, Reason, SignedVote, TxRequest, Vote};
use bitmesh_transaction::{check_stateless, StatelessParams};
use ssz::{Decode, Encode};

use crate::runtime::{Internal, Node};

impl Node {
    pub(crate) fn on_tx_request(&mut self, from: bitmesh_contracts::Address, env: Envelope) -> Vec<Envelope> {
        let Some(c) = self.ctx.as_ref() else { return vec![self.ok_reply(4)] };
        let Ok(req) = TxRequest::from_ssz_bytes(env.payload.as_slice()) else { return vec![self.ok_reply(1)] };
        let tx = req.tx.clone();
        let id = tx_id(&tx.body);
        if c.roles.primary == self.me {
            // The primary only keeps the transaction so that it can put it into the decision [OPEN-058].
            if tx.body.sender != from {
                return vec![self.ok_reply(2)];
            }
            if let Some(c) = self.ctx.as_mut() {
                c.held_txs.insert(id, tx);
            }
            return vec![self.ok_reply(0)];
        }
        if !c.roles.validators.contains(&self.me) {
            return vec![self.ok_reply(2)];
        }
        let (pool_id, primary) = (c.pool_id, c.roles.primary);
        let backups: Vec<_> = c.roles.backups.iter().copied().collect();
        let reason = self.vote_reason(from, &tx, &req.h1);
        let approve = reason == Reason::Ok;
        if approve {
            if let Some(c) = self.ctx.as_mut() {
                c.ledger.reserve(&tx);
            }
        }
        let vote = Vote { tx_id: id, pool_id, validator: self.me, approve, reason: reason.code() };
        let signature = self.ks.sign("vote", &vote.as_ssz_bytes());
        let sv = SignedVote { vote, signature };
        let venv = self.seal(MsgType::SignedVote, sv.as_ssz_bytes());
        for to in std::iter::once(primary).chain(backups) {
            let (net, e, tx) = (self.net.clone(), venv.clone(), self.int_tx.clone());
            tokio::spawn(async move {
                if net.send(&to, e).await.is_err() {
                    let _ = tx.send(Internal::PeerFailed(to));
                }
            });
        }
        vec![venv]
    }

    fn vote_reason(&self, from: bitmesh_contracts::Address, tx: &bitmesh_contracts::SignedTx, h1: &bitmesh_contracts::Hash32) -> Reason {
        let Some(c) = self.ctx.as_ref() else { return Reason::UnknownAccount };
        let Some(mac) = self.net.session_mac_key(&from) else { return Reason::BadH1 };
        if tx.body.sender != from || !check_h1(&mac, &tx.body, h1) {
            return Reason::BadH1;
        }
        let Some(cert) = self.cert_of(&tx.body.sender) else { return Reason::UnknownAccount };
        let Some(key) = c.pool_key else { return Reason::BadH2 };
        let p = StatelessParams { max_offset_ms: self.cfg.max_offset_ms, rotation_s: self.cfg.rotation_s, epoch_tolerance: self.cfg.epoch_tolerance };
        if let Err(r) = check_stateless(tx, &cert, Some((&key, &c.pool_id)), self.now(), &p) {
            return r;
        }
        match c.ledger.check_vote(tx) {
            Ok(()) => Reason::Ok,
            Err(r) => r,
        }
    }
}

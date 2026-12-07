//! Phase 4, task 7: whiteboard primary, backups and failover (master 8.3, 8.4).
use std::collections::HashMap;

use bitmesh_auth::standins::SoftwareKeyStore;
use bitmesh_auth::KeyStore;
use bitmesh_contracts::samples::{h32, signed_tx};
use bitmesh_contracts::{
    tx_id, Address, AuditKind, Block, ByteList, Decision, Heartbeat, PublicKeyBytes, ReplicaAck, ReplicaUpdate, RoleChange,
    RoleList, SignedTx, SignedVote, Vote,
};
use bitmesh_whiteboard::{Action, Publication, WbError, WbEvent, WbParams, Whiteboard};
use rand::rngs::StdRng;
use rand::SeedableRng;
use ssz::{Decode, Encode};
use ssz_types::VariableList;

const T0: u64 = 1_000_000;

fn params() -> WbParams {
    WbParams {
        approvals: 3,
        vote_deadline_ms: 1000,
        heartbeat_ms: 2000,
        failover_missed: 3,
        validator_failure_ms: 60_000,
        beacon_interval_ms: 10_000,
        block_interval_ms: 5000,
        block_max_decisions: 100,
    }
}

/// Keys 0..4 validators, 4 primary, 5 and 6 backups (6 ranks below 5), 7 and 8 stand-by.
struct Fx {
    keys: Vec<SoftwareKeyStore>,
    roles: RoleList,
    pool_id: bitmesh_contracts::Hash32,
    map: HashMap<Address, PublicKeyBytes>,
}

impl Fx {
    fn new() -> Fx {
        let mut rng = StdRng::seed_from_u64(7);
        let keys: Vec<_> = (0..9).map(|_| SoftwareKeyStore::generate(&mut rng)).collect();
        let a = |i: usize| keys[i].address();
        let pool_id = h32(70);
        let roles = RoleList {
            pool_id,
            validators: VariableList::new((0..4).map(a).collect()).unwrap(),
            relayers: VariableList::new(vec![a(4)]).unwrap(),
            primary: a(4),
            backups: VariableList::new(vec![a(5), a(6)]).unwrap(),
        };
        let map = keys.iter().map(|k| (k.address(), k.signing_key())).collect();
        Fx { keys, roles, pool_id, map }
    }
    fn a(&self, i: usize) -> Address {
        self.keys[i].address()
    }
    fn wb(&self, who: usize) -> Whiteboard {
        Whiteboard::new(self.a(who), self.roles.clone(), vec![self.a(7), self.a(8)], self.map.clone(), params(), T0).unwrap()
    }
    fn tx(&self, s: u8, sender: usize, receiver: usize) -> SignedTx {
        let mut t = signed_tx(s);
        t.body.sender = self.a(sender + 0);
        t.body.receiver = self.a(receiver);
        t
    }
    fn vote(&self, v: usize, tx: &SignedTx, approve: bool) -> SignedVote {
        let vote = Vote { tx_id: tx_id(&tx.body), pool_id: self.pool_id, validator: self.a(v), approve, reason: 0 };
        let signature = self.keys[v].sign("vote", &vote.as_ssz_bytes());
        SignedVote { vote, signature }
    }
}

fn decisions(actions: &[Action]) -> Vec<(&Vec<Address>, &Decision)> {
    actions.iter().filter_map(|a| if let Action::SendDecision { to, decision } = a { Some((to, decision)) } else { None }).collect()
}

fn replicas(actions: &[Action]) -> Vec<(&Vec<Address>, &ReplicaUpdate)> {
    actions.iter().filter_map(|a| if let Action::Replicate { to, update } = a { Some((to, update)) } else { None }).collect()
}

fn role_changes(actions: &[Action]) -> Vec<RoleChange> {
    actions.iter().filter_map(|a| if let Action::Publish(Publication::RoleChange(r)) = a { Some(r.clone()) } else { None }).collect()
}

fn request(w: &mut Whiteboard, tx: &SignedTx, now: u64) -> Vec<Action> {
    w.handle(WbEvent::ConsensusRequest { tx: tx.clone() }, now)
}

#[test]
fn three_yes_votes_decide_before_the_deadline() {
    let f = Fx::new();
    let mut w = f.wb(4);
    let tx = f.tx(1, 0, 1);
    request(&mut w, &tx, T0);
    assert!(decisions(&w.handle(WbEvent::Vote(f.vote(0, &tx, true)), T0 + 10)).is_empty());
    assert!(decisions(&w.handle(WbEvent::Vote(f.vote(1, &tx, true)), T0 + 20)).is_empty());
    let out = w.handle(WbEvent::Vote(f.vote(2, &tx, true)), T0 + 30);
    let d = decisions(&out);
    assert_eq!(d.len(), 1);
    assert!(d[0].1.approved);
    assert_eq!(d[0].1.seq, 1);
    assert_eq!(d[0].1.votes.len(), 3);
    assert!(out.iter().any(|a| matches!(a, Action::Audit { kind: AuditKind::TxApproved, .. })));
}

#[test]
fn too_many_no_votes_reject_early_and_silence_rejects_at_the_deadline() {
    let f = Fx::new();
    let mut w = f.wb(4);
    let tx = f.tx(1, 0, 1);
    request(&mut w, &tx, T0);
    w.handle(WbEvent::Vote(f.vote(0, &tx, false)), T0 + 10);
    let out = w.handle(WbEvent::Vote(f.vote(1, &tx, false)), T0 + 20);
    let d = decisions(&out);
    assert_eq!(d.len(), 1);
    assert!(!d[0].1.approved);
    assert!(out.iter().any(|a| matches!(a, Action::Audit { kind: AuditKind::TxRejected, .. })));

    // a second transaction with one yes vote and nothing else
    let tx2 = f.tx(2, 0, 1);
    request(&mut w, &tx2, T0 + 100);
    w.handle(WbEvent::Vote(f.vote(0, &tx2, true)), T0 + 110);
    assert!(decisions(&w.handle(WbEvent::Tick, T0 + 100 + 999)).is_empty());
    let out = w.handle(WbEvent::Tick, T0 + 100 + 1000);
    let d = decisions(&out);
    assert_eq!(d.len(), 1);
    assert!(!d[0].1.approved);
    assert_eq!(d[0].1.seq, 2);
}

#[test]
fn decision_goes_to_validators_backups_sender_and_receiver_only() {
    let f = Fx::new();
    let mut w = f.wb(4);
    // sender is an ordinary member (key 7), receiver another (key 8); neither is a validator or backup
    let tx = f.tx(1, 7, 8);
    request(&mut w, &tx, T0);
    for v in 0..3 {
        w.handle(WbEvent::Vote(f.vote(v, &tx, true)), T0 + 10);
    }
    let out = w.handle(WbEvent::Vote(f.vote(3, &tx, true)), T0 + 20);
    // the decision was sent when the third vote arrived; the fourth must not send a second one
    assert!(decisions(&out).is_empty());
    let mut w = f.wb(4);
    request(&mut w, &tx, T0);
    w.handle(WbEvent::Vote(f.vote(0, &tx, true)), T0);
    w.handle(WbEvent::Vote(f.vote(1, &tx, true)), T0);
    let out = w.handle(WbEvent::Vote(f.vote(2, &tx, true)), T0);
    let (to, _) = decisions(&out)[0];
    let mut want: Vec<Address> = (0..4).map(|i| f.a(i)).chain([f.a(5), f.a(6), f.a(7), f.a(8)]).collect();
    want.sort();
    let mut got = to.clone();
    got.sort();
    assert_eq!(got, want);
    assert!(!to.contains(&f.a(4)), "never to itself");
}

#[test]
fn a_replication_gap_makes_the_backup_ask_and_the_primary_resend() {
    let f = Fx::new();
    let mut p = f.wb(4);
    let mut b = f.wb(5);
    // three directory entries become replica updates 1, 2, 3
    let mut sent: Vec<ReplicaUpdate> = vec![];
    for i in 0..3u8 {
        let out = p.handle(WbEvent::DirectoryRegister { address: f.a(7), entry: vec![i] }, T0 + i as u64);
        sent.extend(replicas(&out).into_iter().map(|(_, u)| u.clone()));
    }
    assert_eq!(sent.iter().map(|u| u.seq).collect::<Vec<_>>(), vec![1, 2, 3]);
    // the backup gets 1, loses 2, then sees 3
    let out = b.handle(WbEvent::Replica { from: f.a(4), update: sent[0].clone() }, T0 + 10);
    assert!(out.iter().any(|a| matches!(a, Action::SendAck { ack, .. } if ack.seq == 1)));
    let out = b.handle(WbEvent::Replica { from: f.a(4), update: sent[2].clone() }, T0 + 20);
    let ack = out
        .iter()
        .find_map(|a| if let Action::SendAck { to, ack } = a { Some((*to, ack.clone())) } else { None })
        .expect("a gap is answered with an ack of what was applied");
    assert_eq!(ack.0, f.a(4));
    assert_eq!(ack.1.seq, 1);
    // the primary answers that ack with 2 and 3, to that backup only
    let out = p.handle(WbEvent::ReplicaAck { from: f.a(5), ack: ack.1 }, T0 + 30);
    let r = replicas(&out);
    assert_eq!(r.iter().map(|(_, u)| u.seq).collect::<Vec<_>>(), vec![2, 3]);
    assert!(r.iter().all(|(to, _)| **to == vec![f.a(5)]));
    // fed in order the backup catches up
    for u in &sent[1..] {
        b.handle(WbEvent::Replica { from: f.a(4), update: u.clone() }, T0 + 40);
    }
    assert_eq!(b.applied_replica_seq(), 3);
}

#[test]
fn lost_heartbeats_promote_the_highest_ranked_live_backup() {
    let f = Fx::new();
    let mut top = f.wb(5);
    let mut second = f.wb(6);
    let limit = 3 * 2000;
    // a heartbeat in time keeps the primary
    top.handle(WbEvent::Heartbeat(Heartbeat { pool_id: f.pool_id, seq: 1 }), T0 + 1000);
    assert!(role_changes(&top.handle(WbEvent::Tick, T0 + 1000 + limit - 1)).is_empty());
    assert!(!top.is_primary());
    // then silence
    let out_top = top.handle(WbEvent::Tick, T0 + 1000 + limit);
    let out_second = second.handle(WbEvent::Tick, T0 + limit);
    let rc = role_changes(&out_top);
    assert_eq!(rc.len(), 1);
    assert_eq!(rc[0].role, 3);
    assert_eq!(rc[0].failed, f.a(4));
    assert_eq!(rc[0].replacement, f.a(5));
    assert!(top.is_primary());
    assert!(out_top.iter().any(|a| matches!(a, Action::Audit { kind: AuditKind::WhiteboardChange, .. })));
    // the lower-ranked backup only follows
    assert!(role_changes(&out_second).is_empty());
    assert!(!second.is_primary());
    assert_eq!(second.primary(), f.a(5));
    // the new primary starts heartbeating
    let out = top.handle(WbEvent::Tick, T0 + 1000 + limit + 2000);
    assert!(out.iter().any(|a| matches!(a, Action::Publish(Publication::Heartbeat(_)))));
}

#[test]
fn a_validator_unreachable_long_enough_is_replaced_by_the_top_standby() {
    let f = Fx::new();
    let mut w = f.wb(4);
    w.handle(WbEvent::ValidatorUnreachable { address: f.a(1), since_ms: T0 }, T0 + 10);
    assert!(role_changes(&w.handle(WbEvent::Tick, T0 + 59_999)).is_empty());
    let out = w.handle(WbEvent::Tick, T0 + 60_000);
    let rc = role_changes(&out);
    assert_eq!(rc.len(), 1);
    assert_eq!((rc[0].role, rc[0].failed, rc[0].replacement), (1, f.a(1), f.a(7)));
    assert!(replicas(&out).iter().any(|(_, u)| u.kind == 4));
    assert!(w.roles().validators.contains(&f.a(7)));
    assert!(!w.roles().validators.contains(&f.a(1)));
    assert_eq!(w.roles().validators.len(), 4, "V does not change");
    // a second tick does not replace again
    assert!(role_changes(&w.handle(WbEvent::Tick, T0 + 61_000)).is_empty());
    // a validator that comes back in time is left alone
    w.handle(WbEvent::ValidatorUnreachable { address: f.a(2), since_ms: T0 + 61_000 }, T0 + 61_000);
    w.handle(WbEvent::ValidatorReachable { address: f.a(2) }, T0 + 70_000);
    assert!(role_changes(&w.handle(WbEvent::Tick, T0 + 130_000)).is_empty());
}

#[test]
fn a_transaction_never_gets_two_sequence_numbers_across_failover() {
    let f = Fx::new();
    let mut p = f.wb(4);
    let mut b = f.wb(5);
    let tx_a = f.tx(1, 7, 8);
    request(&mut p, &tx_a, T0);
    let mut all = vec![];
    for v in 0..3 {
        all.extend(p.handle(WbEvent::Vote(f.vote(v, &tx_a, true)), T0 + 10));
    }
    assert_eq!(decisions(&all)[0].1.seq, 1);
    // the backup receives every replica update, recounts, and the primary then goes silent
    for (_, u) in replicas(&all) {
        b.handle(WbEvent::Replica { from: f.a(4), update: u.clone() }, T0 + 20);
    }
    assert_eq!(b.next_decision_seq(), 2);
    let out = b.handle(WbEvent::Tick, T0 + 6000 + 20);
    assert_eq!(role_changes(&out).len(), 1);
    assert!(b.is_primary());
    // a new transaction continues at 2
    let tx_b = f.tx(2, 7, 8);
    request(&mut b, &tx_b, T0 + 7000);
    let mut out = vec![];
    for v in 0..3 {
        out.extend(b.handle(WbEvent::Vote(f.vote(v, &tx_b, true)), T0 + 7010));
    }
    assert_eq!(decisions(&out)[0].1.seq, 2);
    // the old transaction sent again is answered with its old decision, not a new number
    let out = request(&mut b, &tx_a, T0 + 8000);
    let d = decisions(&out);
    assert_eq!(d.len(), 1);
    assert_eq!(d[0].1.seq, 1);
    assert!(role_changes(&out).is_empty());
}

#[test]
fn a_backup_that_recounts_a_different_outcome_audits_and_fails_over() {
    let f = Fx::new();
    let mut p = f.wb(4);
    let mut b = f.wb(5);
    let tx = f.tx(1, 7, 8);
    request(&mut p, &tx, T0);
    let mut all = vec![];
    for v in 0..3 {
        all.extend(p.handle(WbEvent::Vote(f.vote(v, &tx, true)), T0 + 10));
    }
    // a lying primary flips the outcome
    let (_, upd) = replicas(&all).into_iter().find(|(_, u)| u.kind == 2).unwrap();
    let mut d = Decision::from_ssz_bytes(upd.body.as_slice()).unwrap();
    d.approved = false;
    let forged = ReplicaUpdate { pool_id: upd.pool_id, seq: 1, kind: 2, body: ByteList::new(d.as_ssz_bytes()).unwrap() };
    let out = b.handle(WbEvent::Replica { from: f.a(4), update: forged }, T0 + 20);
    assert!(out.iter().any(|a| matches!(a, Action::Audit { kind: AuditKind::Suspicious, .. })));
    assert_eq!(role_changes(&out).len(), 1);
    assert!(b.is_primary());
}

#[test]
fn blocks_are_cut_on_the_interval_and_replicated_and_backups_acknowledge() {
    let f = Fx::new();
    let mut p = f.wb(4);
    let mut b = f.wb(5);
    let tx = f.tx(1, 7, 8);
    request(&mut p, &tx, T0);
    let mut all = vec![];
    for v in 0..3 {
        all.extend(p.handle(WbEvent::Vote(f.vote(v, &tx, true)), T0 + 10));
    }
    for (_, u) in replicas(&all) {
        b.handle(WbEvent::Replica { from: f.a(4), update: u.clone() }, T0 + 20);
    }
    assert!(!p.handle(WbEvent::Tick, T0 + 4999).iter().any(|a| matches!(a, Action::BuildBlock)));
    assert!(p.handle(WbEvent::Tick, T0 + 5000).iter().any(|a| matches!(a, Action::BuildBlock)));
    let out = p.cut_block(&f.keys[4], T0 + 5000, None);
    let (_, upd) = replicas(&out).into_iter().find(|(_, u)| u.kind == 3).expect("block replicated");
    let block = Block::from_ssz_bytes(upd.body.as_slice()).unwrap();
    assert_eq!((block.height, block.decisions.len()), (1, 1));
    let out = b.handle(WbEvent::Replica { from: f.a(4), update: upd.clone() }, T0 + 5010);
    assert!(out.iter().any(|a| matches!(a, Action::AckBlock { ack, .. } if ack.height == 1)));
    // no second block without new decisions
    assert!(!p.handle(WbEvent::Tick, T0 + 20_000).iter().any(|a| matches!(a, Action::BuildBlock)));
}

#[test]
fn flush_blocks_cuts_every_pending_decision_before_the_interval_is_up() {
    let f = Fx::new();
    let mut p = f.wb(4);
    for (n, tx) in [f.tx(1, 7, 8), f.tx(2, 7, 8)].iter().enumerate() {
        request(&mut p, tx, T0 + n as u64);
        for v in 0..3 {
            p.handle(WbEvent::Vote(f.vote(v, tx, true)), T0 + 10);
        }
    }
    assert!(!p.handle(WbEvent::Tick, T0 + 100).iter().any(|a| matches!(a, Action::BuildBlock)), "the interval is not up");
    let out = p.flush_blocks(&f.keys[4], T0 + 100);
    let (_, upd) = replicas(&out).into_iter().find(|(_, u)| u.kind == 3).expect("block replicated");
    let block = Block::from_ssz_bytes(upd.body.as_slice()).unwrap();
    assert_eq!((block.height, block.decisions.len()), (1, 2));
    assert!(p.flush_blocks(&f.keys[4], T0 + 200).is_empty(), "nothing left to flush");
    assert!(f.wb(5).flush_blocks(&f.keys[5], T0 + 200).is_empty(), "a backup cuts nothing");
}

#[test]
fn timing_messages_and_roles() {
    let f = Fx::new();
    let mut p = f.wb(4);
    let out = p.handle(WbEvent::Tick, T0 + 2000);
    assert!(out.iter().any(|a| matches!(a, Action::Publish(Publication::Heartbeat(h)) if h.seq == 1)));
    assert!(!out.iter().any(|a| matches!(a, Action::Publish(Publication::TimeBeacon(_)))));
    let out = p.handle(WbEvent::Tick, T0 + 10_000);
    assert!(out.iter().any(|a| matches!(a, Action::Publish(Publication::TimeBeacon(b)) if b.pool_time_ms == T0 + 10_000)));
    assert!(matches!(
        Whiteboard::new(f.a(0), f.roles.clone(), vec![], f.map.clone(), params(), T0),
        Err(WbError::NotAWhiteboardMember)
    ));
    let _ = ReplicaAck { pool_id: f.pool_id, seq: 0 };
}

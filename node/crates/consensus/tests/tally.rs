//! Phase 2, task 5: tally and vote certificates (master 8.3 steps 5-8).
use std::collections::HashMap;

use bitmesh_auth::standins::SoftwareKeyStore;
use bitmesh_auth::KeyStore;
use bitmesh_consensus::*;
use bitmesh_contracts::samples::{addr, h32, signed_tx};
use bitmesh_contracts::{Address, Decision, Hash32, PublicKeyBytes, RoleList, SignedVote, Vote};
use rand::rngs::StdRng;
use rand::SeedableRng;
use ssz::Encode;
use ssz_types::VariableList;

struct Pool {
    keys: Vec<SoftwareKeyStore>,
    roles: RoleList,
    tx: bitmesh_contracts::SignedTx,
    pool_id: Hash32,
    key_map: HashMap<Address, PublicKeyBytes>,
}

fn pool(v: usize) -> Pool {
    let mut rng = StdRng::seed_from_u64(11);
    let keys: Vec<_> = (0..v + 2).map(|_| SoftwareKeyStore::generate(&mut rng)).collect();
    let pool_id = h32(60);
    let validators: Vec<Address> = keys[..v].iter().map(|k| k.address()).collect();
    let roles = RoleList {
        pool_id,
        validators: VariableList::new(validators).unwrap(),
        relayers: VariableList::new(vec![keys[v].address()]).unwrap(),
        primary: keys[v].address(),
        backups: VariableList::new(vec![]).unwrap(),
    };
    let key_map = keys.iter().map(|k| (k.address(), k.signing_key())).collect();
    Pool { keys, roles, tx: signed_tx(1), pool_id, key_map }
}

fn vote_by(p: &Pool, who: usize, approve: bool) -> SignedVote {
    let vote = Vote {
        tx_id: bitmesh_contracts::tx_id(&p.tx.body), pool_id: p.pool_id, validator: p.keys[who].address(), approve,
        reason: if approve { 0 } else { 6 },
    };
    let signature = p.keys[who].sign("vote", &vote.as_ssz_bytes());
    SignedVote { vote, signature }
}

fn tally(p: &Pool, approvals: usize) -> Tally {
    let validators: Vec<Address> = p.roles.validators.iter().copied().collect();
    Tally::new(bitmesh_contracts::tx_id(&p.tx.body), &validators, approvals)
}

fn add(t: &mut Tally, p: &Pool, v: &SignedVote) -> TallyState {
    t.add(v, &p.key_map[&v.vote.validator])
}

#[test]
fn approves_at_the_a_th_distinct_yes() {
    let p = pool(4); // A = 3
    let mut t = tally(&p, 3);
    assert_eq!(add(&mut t, &p, &vote_by(&p, 0, true)), TallyState::Pending);
    assert_eq!(add(&mut t, &p, &vote_by(&p, 1, true)), TallyState::Pending);
    assert_eq!(add(&mut t, &p, &vote_by(&p, 2, true)), TallyState::Approved);
}

#[test]
fn rejects_as_soon_as_no_exceeds_v_minus_a() {
    let p = pool(4); // V - A = 1, so two no votes reject
    let mut t = tally(&p, 3);
    assert_eq!(add(&mut t, &p, &vote_by(&p, 0, false)), TallyState::Pending);
    assert_eq!(add(&mut t, &p, &vote_by(&p, 1, false)), TallyState::Rejected);
}

#[test]
fn duplicate_validator_votes_count_once() {
    let p = pool(4);
    let mut t = tally(&p, 3);
    for _ in 0..5 {
        assert_eq!(add(&mut t, &p, &vote_by(&p, 0, true)), TallyState::Pending);
    }
    assert_eq!(t.votes().len(), 1);
    // a conflicting second vote from the same validator does not flip or add
    assert_eq!(add(&mut t, &p, &vote_by(&p, 0, false)), TallyState::Pending);
    assert_eq!(t.votes().len(), 1);
    assert!(t.votes()[0].vote.approve);
}

#[test]
fn votes_from_non_validators_are_ignored() {
    let p = pool(4);
    let mut t = tally(&p, 3);
    let outsider = vote_by(&p, 4, true); // keys[4] is the primary, not a validator
    assert_eq!(add(&mut t, &p, &outsider), TallyState::Pending);
    assert!(t.votes().is_empty());
    for i in 0..2 {
        add(&mut t, &p, &vote_by(&p, i, true));
    }
    assert_eq!(add(&mut t, &p, &outsider), TallyState::Pending, "outsider cannot be the decisive vote");
}

#[test]
fn forged_or_mismatched_votes_are_ignored() {
    let p = pool(4);
    let mut t = tally(&p, 3);
    let mut forged = vote_by(&p, 0, true);
    forged.signature.0[0] ^= 1;
    assert_eq!(t.add(&forged, &p.key_map[&forged.vote.validator]), TallyState::Pending);
    let mut wrong_tx = vote_by(&p, 1, true);
    wrong_tx.vote.tx_id = h32(1);
    wrong_tx.signature = p.keys[1].sign("vote", &wrong_tx.vote.as_ssz_bytes());
    assert_eq!(add(&mut t, &p, &wrong_tx), TallyState::Pending);
    // the key supplied must belong to the voting validator
    let ok = vote_by(&p, 2, true);
    assert_eq!(t.add(&ok, &p.key_map[&p.keys[3].address()]), TallyState::Pending);
    assert!(t.votes().is_empty());
}

#[test]
fn deadline_counts_missing_votes_as_no() {
    let p = pool(4);
    let mut t = tally(&p, 3);
    add(&mut t, &p, &vote_by(&p, 0, true));
    add(&mut t, &p, &vote_by(&p, 1, true));
    assert_eq!(t.finish_at_deadline(), TallyState::Rejected, "2 yes of 4, 3 needed");
    let mut t2 = tally(&p, 3);
    for i in 0..3 {
        add(&mut t2, &p, &vote_by(&p, i, true));
    }
    assert_eq!(t2.finish_at_deadline(), TallyState::Approved);
}

fn decision(p: &Pool, approved: bool, votes: Vec<SignedVote>) -> Decision {
    Decision { seq: 1, pool_id: p.pool_id, tx: p.tx.clone(), approved, votes: VariableList::new(votes).unwrap() }
}

#[test]
fn certificate_verifies_an_approved_decision() {
    let p = pool(4);
    let votes = (0..3).map(|i| vote_by(&p, i, true)).collect();
    assert_eq!(verify_vote_certificate(&decision(&p, true, votes), &p.roles, &p.key_map, 3), Ok(true));
}

#[test]
fn certificate_verifies_a_rejected_decision() {
    let p = pool(4);
    let votes = vec![vote_by(&p, 0, false), vote_by(&p, 1, false), vote_by(&p, 2, true)];
    assert_eq!(verify_vote_certificate(&decision(&p, false, votes), &p.roles, &p.key_map, 3), Ok(false));
}

#[test]
fn certificate_rejects_a_flag_that_disagrees_with_the_votes() {
    let p = pool(4);
    let yes: Vec<_> = (0..3).map(|i| vote_by(&p, i, true)).collect();
    assert_eq!(verify_vote_certificate(&decision(&p, false, yes), &p.roles, &p.key_map, 3), Err(ConsensusError::OutcomeMismatch));
    let no = vec![vote_by(&p, 0, false), vote_by(&p, 1, false)];
    assert_eq!(verify_vote_certificate(&decision(&p, true, no), &p.roles, &p.key_map, 3), Err(ConsensusError::OutcomeMismatch));
}

#[test]
fn certificate_counts_a_duplicated_validator_once() {
    let p = pool(4);
    let votes = vec![vote_by(&p, 0, true), vote_by(&p, 0, true), vote_by(&p, 0, true), vote_by(&p, 1, true)];
    // only 2 distinct yes votes: not enough for A = 3
    assert_eq!(verify_vote_certificate(&decision(&p, true, votes), &p.roles, &p.key_map, 3), Err(ConsensusError::OutcomeMismatch));
}

#[test]
fn certificate_ignores_votes_from_non_validators() {
    let p = pool(4);
    // 2 validators + 1 ordinary member's yes: remaining yes (2) < A (3), so an "approved" flag fails
    let votes = vec![vote_by(&p, 0, true), vote_by(&p, 1, true), vote_by(&p, 4, true)];
    assert_eq!(verify_vote_certificate(&decision(&p, true, votes), &p.roles, &p.key_map, 3), Err(ConsensusError::OutcomeMismatch));
}

#[test]
fn certificate_rejects_forged_signatures_and_foreign_votes() {
    let p = pool(4);
    let mut votes: Vec<_> = (0..3).map(|i| vote_by(&p, i, true)).collect();
    votes[1].signature.0[3] ^= 1;
    assert!(matches!(verify_vote_certificate(&decision(&p, true, votes), &p.roles, &p.key_map, 3), Err(ConsensusError::BadVoteSignature(_))));
    // a vote cast for another transaction
    let mut votes: Vec<_> = (0..3).map(|i| vote_by(&p, i, true)).collect();
    votes[0].vote.tx_id = h32(9);
    votes[0].signature = p.keys[0].sign("vote", &votes[0].vote.as_ssz_bytes());
    assert_eq!(verify_vote_certificate(&decision(&p, true, votes), &p.roles, &p.key_map, 3), Err(ConsensusError::VoteMismatch));
}

#[test]
fn certificate_needs_the_validator_key() {
    let p = pool(4);
    let votes: Vec<_> = (0..3).map(|i| vote_by(&p, i, true)).collect();
    let mut keys = p.key_map.clone();
    keys.remove(&p.keys[1].address());
    assert!(matches!(verify_vote_certificate(&decision(&p, true, votes), &p.roles, &keys, 3), Err(ConsensusError::UnknownValidatorKey(_))));
    let _ = addr(1);
}

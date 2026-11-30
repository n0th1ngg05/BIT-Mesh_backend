//! Phase 2, task 7: block building and verification (master 6.2 Block, 5 Merkle root, 8.4).
use bitmesh_auth::standins::SoftwareKeyStore;
use bitmesh_auth::KeyStore;
use bitmesh_contracts::samples::{decision, h32};
use bitmesh_contracts::{container_hash, merkle_root, Block, Decision, Hash32};
use bitmesh_ledger::{block_hash, verify_block, BlockBuilder, LedgerError};
use rand::rngs::StdRng;
use rand::SeedableRng;

fn ks(seed: u64) -> SoftwareKeyStore {
    SoftwareKeyStore::generate(&mut StdRng::seed_from_u64(seed))
}

fn decisions(n: u8) -> Vec<Decision> {
    (1..=n).map(|i| { let mut d = decision(i); d.seq = i as u64; d }).collect()
}

fn builder(max: usize) -> BlockBuilder {
    BlockBuilder::new(h32(5), 5000, max, 1_000)
}

#[test]
fn no_block_when_empty() {
    let mut b = builder(100);
    assert!(!b.due(1_000_000), "an empty builder is never due, however long it waits");
    assert!(b.build(&ks(1), 1_000_000, None).is_none());
}

#[test]
fn due_at_max_decisions_or_when_the_interval_has_passed() {
    let mut b = builder(3);
    for d in decisions(2) { b.push(d); }
    assert!(!b.due(1_000), "2 of 3 decisions, no time passed");
    assert!(!b.due(5_999), "interval counts from 1000, so due at 6000");
    assert!(b.due(6_000));
    let mut full = builder(3);
    for d in decisions(3) { full.push(d); }
    assert!(full.due(1_000), "max decisions reached");
}

#[test]
fn first_block_has_height_one_and_zero_prev_hash() {
    let mut b = builder(100);
    for d in decisions(2) { b.push(d); }
    let blk = b.build(&ks(1), 7_000, None).unwrap();
    assert_eq!((blk.height, blk.prev_hash, blk.time_ms, blk.pool_id), (1, Hash32([0; 32]), 7_000, h32(5)));
    assert_eq!(blk.decisions.len(), 2);
    assert!(!b.due(7_000) && !b.due(11_999), "the interval restarts at the block time");
}

#[test]
fn heights_are_consecutive_and_linked_by_hash() {
    let k = ks(1);
    let mut b = builder(100);
    for d in decisions(2) { b.push(d); }
    let one = b.build(&k, 7_000, None).unwrap();
    b.push(decisions(3).pop().unwrap());
    let two = b.build(&k, 13_000, Some(&one)).unwrap();
    assert_eq!((two.height, two.prev_hash), (2, block_hash(&one)));
    assert_ne!(block_hash(&one), block_hash(&two));
}

#[test]
fn a_full_builder_hands_out_max_decisions_per_block() {
    let k = ks(1);
    let mut b = builder(2);
    for d in decisions(3) { b.push(d); }
    let one = b.build(&k, 2_000, None).unwrap();
    assert_eq!(one.decisions.len(), 2);
    let two = b.build(&k, 3_000, Some(&one)).unwrap();
    assert_eq!(two.decisions.len(), 1);
    assert_eq!(two.decisions[0].seq, 3, "decisions keep their order");
}

#[test]
fn merkle_root_covers_the_decision_hashes_in_order() {
    let mut b = builder(100);
    for d in decisions(3) { b.push(d); }
    let blk = b.build(&ks(1), 7_000, None).unwrap();
    let leaves: Vec<Hash32> = blk.decisions.iter().map(container_hash).collect();
    assert_eq!(Some(blk.merkle_root), merkle_root(&leaves));
}

fn built(k: &SoftwareKeyStore) -> Block {
    let mut b = builder(100);
    for d in decisions(3) { b.push(d); }
    b.build(k, 7_000, None).unwrap()
}

#[test]
fn a_good_block_verifies() {
    let k = ks(1);
    let blk = built(&k);
    assert_eq!(verify_block(&blk, &Hash32([0; 32]), &k.signing_key()), Ok(()));
}

#[test]
fn wrong_previous_hash_is_refused() {
    let k = ks(1);
    assert_eq!(verify_block(&built(&k), &h32(9), &k.signing_key()), Err(LedgerError::BadPrevHash));
}

#[test]
fn an_altered_decision_breaks_the_merkle_check() {
    let k = ks(1);
    let mut blk = built(&k);
    blk.decisions[1].approved = !blk.decisions[1].approved;
    assert_eq!(verify_block(&blk, &Hash32([0; 32]), &k.signing_key()), Err(LedgerError::BadMerkleRoot));
}

#[test]
fn altered_header_or_foreign_signer_breaks_the_signature() {
    let k = ks(1);
    let mut blk = built(&k);
    blk.height += 1;
    assert_eq!(verify_block(&blk, &Hash32([0; 32]), &k.signing_key()), Err(LedgerError::BadBlockSignature));
    let good = built(&k);
    assert_eq!(verify_block(&good, &Hash32([0; 32]), &ks(2).signing_key()), Err(LedgerError::BadBlockSignature));
}

#[test]
fn a_block_without_decisions_is_refused() {
    let k = ks(1);
    let mut blk = built(&k);
    blk.decisions = ssz_types::VariableList::new(vec![]).unwrap();
    assert_eq!(verify_block(&blk, &Hash32([0; 32]), &k.signing_key()), Err(LedgerError::EmptyBlock));
}

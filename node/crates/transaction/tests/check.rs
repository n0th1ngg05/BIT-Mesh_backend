//! Phase 2, task 4: building and checking transactions.
use bitmesh_auth::standins::{SoftwareKeyStore, TestIssuer};
use bitmesh_auth::KeyStore;
use bitmesh_contracts::{Address, DeviceCertificate, Hash32, Reason, SignedTx};
use bitmesh_transaction::{build_tx, check_stateless, StatelessParams};
use rand::rngs::StdRng;
use rand::SeedableRng;

const NOW: u64 = 1_700_000_000_000;
const POOL_KEY: [u8; 32] = [7u8; 32];
const P: StatelessParams = StatelessParams { max_offset_ms: 30_000, rotation_s: 60, epoch_tolerance: 1 };

struct W {
    sender: SoftwareKeyStore,
    cert: DeviceCertificate,
    receiver: Address,
    pool_id: Hash32,
}

fn w() -> W {
    let mut rng = StdRng::seed_from_u64(1);
    let issuer = TestIssuer::new(&mut rng);
    let sender = SoftwareKeyStore::generate(&mut rng);
    let receiver = SoftwareKeyStore::generate(&mut rng).address();
    let cert = issuer.device_cert(&sender, NOW - 1000, NOW + 1_000_000);
    W { sender, cert, receiver, pool_id: Hash32([5u8; 32]) }
}

fn pool_tx(w: &W, amount: u64, now: u64) -> SignedTx {
    build_tx(&w.sender, w.receiver, amount, 1, now, Some((&POOL_KEY, &w.pool_id)), 60)
}

fn check(w: &W, tx: &SignedTx) -> Result<(), Reason> {
    check_stateless(tx, &w.cert, Some((&POOL_KEY, &w.pool_id)), NOW, &P)
}

#[test]
fn valid_pool_transaction_passes() {
    let w = w();
    assert_eq!(check(&w, &pool_tx(&w, 100, NOW)), Ok(()));
}

#[test]
fn valid_central_transaction_passes_with_zero_h2() {
    let w = w();
    let tx = build_tx(&w.sender, w.receiver, 100, 1, NOW, None, 60);
    assert_eq!(tx.h2, Hash32([0u8; 32]));
    assert_eq!(check_stateless(&tx, &w.cert, None, NOW, &P), Ok(()));
}

#[test]
fn built_transaction_fields() {
    let w = w();
    let tx = pool_tx(&w, 250, NOW);
    assert_eq!(tx.body.sender, w.sender.address());
    assert_eq!(tx.body.receiver, w.receiver);
    assert_eq!((tx.body.nonce, tx.body.amount, tx.body.timestamp_ms), (1, 250, NOW));
}

#[test]
fn reason_1_bad_signature() {
    let w = w();
    let mut tx = pool_tx(&w, 100, NOW);
    tx.h3.0[5] ^= 1;
    assert_eq!(check(&w, &tx), Err(Reason::BadSignature));
}

#[test]
fn reason_1_when_certificate_is_for_another_account() {
    let w = w();
    let mut rng = StdRng::seed_from_u64(2);
    let other = SoftwareKeyStore::generate(&mut rng);
    let issuer = TestIssuer::new(&mut rng);
    let other_cert = issuer.device_cert(&other, NOW - 1000, NOW + 1000);
    assert_eq!(check_stateless(&pool_tx(&w, 100, NOW), &other_cert, Some((&POOL_KEY, &w.pool_id)), NOW, &P), Err(Reason::BadSignature));
}

#[test]
fn reason_2_bad_h2() {
    let w = w();
    let mut tx = pool_tx(&w, 100, NOW);
    tx.h2.0[0] ^= 1;
    assert_eq!(check(&w, &tx), Err(Reason::BadH2));
    // computed with another pool key
    let wrong = build_tx(&w.sender, w.receiver, 100, 1, NOW, Some((&[9u8; 32], &w.pool_id)), 60);
    assert_eq!(check(&w, &wrong), Err(Reason::BadH2));
}

#[test]
fn reason_8_stale_timestamp_in_the_past_and_future() {
    let w = w();
    assert_eq!(check(&w, &pool_tx(&w, 100, NOW - 30_001)), Err(Reason::StaleTimestamp));
    assert_eq!(check(&w, &pool_tx(&w, 100, NOW + 30_001)), Err(Reason::StaleTimestamp));
    assert_eq!(check(&w, &pool_tx(&w, 100, NOW - 30_000)), Ok(()), "exactly at the limit is fine");
    assert_eq!(check(&w, &pool_tx(&w, 100, NOW + 30_000)), Ok(()));
}

#[test]
fn reason_11_same_sender_and_receiver() {
    let w = w();
    let tx = build_tx(&w.sender, w.sender.address(), 100, 1, NOW, Some((&POOL_KEY, &w.pool_id)), 60);
    assert_eq!(check(&w, &tx), Err(Reason::SameSenderReceiver));
}

#[test]
fn reason_12_zero_amount() {
    let w = w();
    assert_eq!(check(&w, &pool_tx(&w, 0, NOW)), Err(Reason::ZeroAmount));
}

#[test]
fn checks_run_in_master_8_3_order() {
    let w = w();
    // bad h3 and zero amount together: h3 first
    let mut tx = pool_tx(&w, 0, NOW);
    tx.h3.0[0] ^= 1;
    assert_eq!(check(&w, &tx), Err(Reason::BadSignature));
    // bad h2 and stale timestamp: h2 first
    let mut tx = pool_tx(&w, 100, NOW - 60_000);
    tx.h2.0[0] ^= 1;
    assert_eq!(check(&w, &tx), Err(Reason::BadH2));
    // stale and zero amount: stale first
    assert_eq!(check(&w, &pool_tx(&w, 0, NOW - 40_000)), Err(Reason::StaleTimestamp));
    // same sender/receiver and zero amount: same-sender first
    let tx = build_tx(&w.sender, w.sender.address(), 0, 1, NOW, Some((&POOL_KEY, &w.pool_id)), 60);
    assert_eq!(check(&w, &tx), Err(Reason::SameSenderReceiver));
}

#[test]
fn central_mode_ignores_h2() {
    let w = w();
    let mut tx = build_tx(&w.sender, w.receiver, 100, 1, NOW, None, 60);
    tx.h2.0[0] = 0xff; // ignored in central mode
    assert_eq!(check_stateless(&tx, &w.cert, None, NOW, &P), Ok(()));
}

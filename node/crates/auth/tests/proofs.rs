//! Phase 2, task 3: proofs H1/H2/H3 and pool key grants.
use bitmesh_auth::pool_key::{open_pool_key, seal_pool_key};
use bitmesh_auth::proofs::*;
use bitmesh_auth::standins::SoftwareKeyStore;
use bitmesh_auth::{AuthError, KeyStore};
use bitmesh_contracts::samples::{h32, tx_body};
use bitmesh_contracts::{Hash32, PoolKeyGrant, PublicKeyBytes, TxBody};
use rand::rngs::StdRng;
use rand::SeedableRng;

const ROT: u64 = 60; // auth.hash_rotation_seconds (baseline)
const EPOCH_MS: u64 = ROT * 1000;
const POOL_KEY: [u8; 32] = [7u8; 32];

fn pool_id() -> Hash32 {
    h32(99)
}

fn body_at(ts: u64) -> TxBody {
    TxBody { timestamp_ms: ts, ..tx_body(1) }
}

#[test]
fn epoch_of_boundaries() {
    assert_eq!(epoch_of(0, ROT), 0);
    assert_eq!(epoch_of(59_999, ROT), 0);
    assert_eq!(epoch_of(60_000, ROT), 1);
    assert_eq!(epoch_of(1_700_000_000_000, ROT), 28_333_333);
}

#[test]
fn epoch_keys_differ_by_epoch_pool_and_key() {
    let k = epoch_key(&POOL_KEY, &pool_id(), 5);
    assert_eq!(k, epoch_key(&POOL_KEY, &pool_id(), 5));
    assert_ne!(k, epoch_key(&POOL_KEY, &pool_id(), 6));
    assert_ne!(k, epoch_key(&POOL_KEY, &h32(98), 5));
    assert_ne!(k, epoch_key(&[8u8; 32], &pool_id(), 5));
}

#[test]
fn h2_accepted_at_epochs_minus1_0_plus1_and_rejected_at_plus_minus_2() {
    let e = 1_000_000u64;
    let now = e * EPOCH_MS; // first millisecond of epoch e
    let cases = [
        (e - 2) * EPOCH_MS + 59_999, // epoch -2, last ms
        (e - 1) * EPOCH_MS,          // epoch -1, first ms
        e * EPOCH_MS - 1,            // epoch -1, last ms
        e * EPOCH_MS,                // epoch 0, first ms
        e * EPOCH_MS + 59_999,       // epoch 0, last ms
        (e + 1) * EPOCH_MS,          // epoch +1, first ms
        (e + 1) * EPOCH_MS + 59_999, // epoch +1, last ms
        (e + 2) * EPOCH_MS,          // epoch +2, first ms
    ];
    let expected = [false, true, true, true, true, true, true, false];
    for (ts, want) in cases.iter().zip(expected) {
        let body = body_at(*ts);
        let h2 = make_h2(&POOL_KEY, &pool_id(), &body, ROT);
        assert_eq!(check_h2(&POOL_KEY, &pool_id(), &body, &h2, now, ROT, 1), want, "timestamp {ts}");
    }
}

#[test]
fn h2_fails_for_wrong_key_pool_or_body() {
    let now = 1_700_000_000_000;
    let body = body_at(now);
    let h2 = make_h2(&POOL_KEY, &pool_id(), &body, ROT);
    assert!(check_h2(&POOL_KEY, &pool_id(), &body, &h2, now, ROT, 1));
    assert!(!check_h2(&[8u8; 32], &pool_id(), &body, &h2, now, ROT, 1));
    assert!(!check_h2(&POOL_KEY, &h32(98), &body, &h2, now, ROT, 1));
    let mut other = body.clone();
    other.amount += 1;
    assert!(!check_h2(&POOL_KEY, &pool_id(), &other, &h2, now, ROT, 1));
    let mut flipped = h2;
    flipped.0[0] ^= 1;
    assert!(!check_h2(&POOL_KEY, &pool_id(), &body, &flipped, now, ROT, 1));
}

#[test]
fn h1_needs_the_session_key() {
    let body = body_at(5);
    let h1 = make_h1(&[1u8; 32], &body);
    assert!(check_h1(&[1u8; 32], &body, &h1));
    assert!(!check_h1(&[2u8; 32], &body, &h1), "another session's key");
    assert!(!check_h1(&[1u8; 32], &body_at(6), &h1));
}

#[test]
fn h3_is_the_account_signature() {
    let ks = SoftwareKeyStore::generate(&mut StdRng::seed_from_u64(1));
    let body = body_at(5);
    let h3 = make_h3(&ks, &body);
    assert!(check_h3(&ks.signing_key(), &body, &h3));
    assert!(!check_h3(&SoftwareKeyStore::generate(&mut StdRng::seed_from_u64(2)).signing_key(), &body, &h3));
    assert!(!check_h3(&ks.signing_key(), &body_at(6), &h3));
}

#[test]
fn pool_key_grant_opens_only_for_its_recipient() {
    let mut rng = StdRng::seed_from_u64(5);
    let alice = SoftwareKeyStore::generate(&mut rng);
    let bob = SoftwareKeyStore::generate(&mut rng);
    let grant = seal_pool_key(&mut rng, &POOL_KEY, &pool_id(), alice.address(), &alice.encryption_key());
    assert_eq!(grant.recipient, alice.address());
    assert_eq!(grant.pool_id, pool_id());
    assert_eq!(open_pool_key(&alice, &grant), Ok(POOL_KEY));
    assert_eq!(open_pool_key(&bob, &grant), Err(AuthError::Decrypt));
}

#[test]
fn pool_key_grant_rejects_tampering_and_bad_points() {
    let mut rng = StdRng::seed_from_u64(6);
    let alice = SoftwareKeyStore::generate(&mut rng);
    let grant = seal_pool_key(&mut rng, &POOL_KEY, &pool_id(), alice.address(), &alice.encryption_key());
    let mut bad: PoolKeyGrant = grant.clone();
    let mut ct = bad.ciphertext.as_slice().to_vec();
    ct[0] ^= 1;
    bad.ciphertext = bitmesh_contracts::ByteList::new(ct).unwrap();
    assert_eq!(open_pool_key(&alice, &bad), Err(AuthError::Decrypt));
    let mut other_pool = grant.clone();
    other_pool.pool_id = h32(1);
    assert_eq!(open_pool_key(&alice, &other_pool), Err(AuthError::Decrypt), "pool id is the HKDF salt");
    let mut junk = grant.clone();
    // find a value with a valid tag that is not a point on the curve (about half of all x values)
    let not_a_point = (0u8..=255)
        .map(|i| {
            let mut k = [i; 33];
            k[0] = 2;
            PublicKeyBytes(k)
        })
        .find(|k| !bitmesh_auth::pool_key::is_valid_public_key(k))
        .expect("some x is not on the curve");
    junk.ephemeral_key = not_a_point;
    assert_eq!(open_pool_key(&alice, &junk), Err(AuthError::BadKey));
    let mut short_nonce = grant;
    short_nonce.nonce = bitmesh_contracts::ByteList::new(vec![0; 5]).unwrap();
    assert_eq!(open_pool_key(&alice, &short_nonce), Err(AuthError::Decrypt));
}

//! Phase 2, task 1: key store, signatures, envelopes.
use bitmesh_auth::standins::SoftwareKeyStore;
use bitmesh_auth::{open_envelope, seal_envelope, verify, AuthError, KeyStore};
use bitmesh_contracts::{address_from_key, Attestation, MsgType, SignatureBytes};
use ssz::Encode;
use rand::rngs::StdRng;
use rand::SeedableRng;

fn store(seed: u64) -> SoftwareKeyStore {
    SoftwareKeyStore::generate(&mut StdRng::seed_from_u64(seed))
}

/// The curve order n of P-256, big endian.
const N: [u8; 32] = [
    0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xbc, 0xe6, 0xfa,
    0xad, 0xa7, 0x17, 0x9e, 0x84, 0xf3, 0xb9, 0xca, 0xc2, 0xfc, 0x63, 0x25, 0x51,
];

fn sub_from_n(s: &[u8]) -> [u8; 32] {
    let mut out = [0u8; 32];
    let mut borrow = 0i16;
    for i in (0..32).rev() {
        let mut d = N[i] as i16 - s[i] as i16 - borrow;
        if d < 0 {
            d += 256;
            borrow = 1;
        } else {
            borrow = 0;
        }
        out[i] = d as u8;
    }
    out
}

#[test]
fn sign_and_verify_round_trip() {
    let ks = store(1);
    let sig = ks.sign("tx", b"hello");
    assert!(verify(&ks.signing_key(), "tx", b"hello", &sig));
}

#[test]
fn wrong_domain_fails() {
    let ks = store(1);
    let sig = ks.sign("tx", b"hello");
    assert!(!verify(&ks.signing_key(), "vote", b"hello", &sig));
}

#[test]
fn flipped_byte_fails() {
    let ks = store(1);
    let mut sig = ks.sign("tx", b"hello");
    sig.0[10] ^= 1;
    assert!(!verify(&ks.signing_key(), "tx", b"hello", &sig));
    let good = ks.sign("tx", b"hello");
    assert!(!verify(&ks.signing_key(), "tx", b"hellp", &good));
}

#[test]
fn wrong_key_fails() {
    let sig = store(1).sign("tx", b"m");
    assert!(!verify(&store(2).signing_key(), "tx", b"m", &sig));
}

#[test]
fn signatures_are_low_s_and_high_s_variant_is_rejected() {
    let ks = store(3);
    for i in 0..20u8 {
        let msg = [i; 8];
        let sig = ks.sign("tx", &msg);
        assert!(verify(&ks.signing_key(), "tx", &msg, &sig));
        // s -> n - s is also a mathematically valid signature, but must be refused (high-S).
        let mut high = sig.0;
        high[32..].copy_from_slice(&sub_from_n(&sig.0[32..]));
        assert!(!verify(&ks.signing_key(), "tx", &msg, &SignatureBytes(high)), "high-S accepted for message {i}");
    }
}

#[test]
fn malformed_key_or_signature_does_not_panic() {
    let ks = store(1);
    let mut bad_key = ks.signing_key();
    bad_key.0[0] = 0x05;
    assert!(!verify(&bad_key, "tx", b"m", &ks.sign("tx", b"m")));
    assert!(!verify(&ks.signing_key(), "tx", b"m", &SignatureBytes([0u8; 64])));
}

#[test]
fn address_equals_hash_of_signing_key() {
    let ks = store(4);
    assert_eq!(ks.address(), address_from_key(&ks.signing_key()));
    assert_eq!(ks.attestation(), Attestation::Simulated);
}

#[test]
fn same_seed_gives_same_keys_and_different_seeds_differ() {
    assert_eq!(store(5).signing_key(), store(5).signing_key());
    assert_ne!(store(5).signing_key(), store(6).signing_key());
    assert_ne!(store(5).signing_key(), store(5).encryption_key());
}

#[test]
fn ecdh_agreement_is_symmetric() {
    let (a, b) = (store(7), store(8));
    assert_eq!(a.agree(&b.encryption_key()), b.agree(&a.encryption_key()));
    assert_ne!(a.agree(&b.encryption_key()), a.agree(&store(9).encryption_key()));
}

#[test]
fn from_secrets_is_deterministic() {
    let a = SoftwareKeyStore::from_secrets([1u8; 32], [2u8; 32]);
    let b = SoftwareKeyStore::from_secrets([1u8; 32], [2u8; 32]);
    assert_eq!(a.signing_key(), b.signing_key());
    assert_eq!(a.encryption_key(), b.encryption_key());
}

#[test]
fn sealed_envelope_opens() {
    let ks = store(10);
    let env = seal_envelope(&ks, MsgType::Heartbeat, 1_700_000_000_000, vec![1, 2, 3]);
    assert_eq!(env.msg_type, MsgType::Heartbeat.code());
    assert_eq!(env.version, 1);
    assert_eq!(env.sender, ks.address());
    assert!(open_envelope(&env, &ks.signing_key()).is_ok());
    // the signature is over the envelope-domain signing bytes
    let unsigned = env.unsigned().as_ssz_bytes();
    assert!(verify(&ks.signing_key(), "envelope", &unsigned, &env.signature));
}

#[test]
fn tampered_envelope_fails() {
    let ks = store(10);
    let mut env = seal_envelope(&ks, MsgType::Heartbeat, 5, vec![1, 2, 3]);
    env.payload = bitmesh_contracts::ByteList::new(vec![1, 2, 4]).unwrap();
    assert_eq!(open_envelope(&env, &ks.signing_key()), Err(AuthError::BadSignature));
}

#[test]
fn envelope_from_other_sender_key_fails() {
    let (a, b) = (store(10), store(11));
    let env = seal_envelope(&a, MsgType::Heartbeat, 5, vec![9]);
    assert_eq!(open_envelope(&env, &b.signing_key()), Err(AuthError::SenderMismatch));
}

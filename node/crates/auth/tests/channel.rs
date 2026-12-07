//! Phase 2, task 3: secure-channel key schedule and frame cipher.
use bitmesh_auth::channel::{derive_channel_keys, rekey, FrameCipher};
use bitmesh_auth::AuthError;

const SECRET: [u8; 32] = [3u8; 32];

fn pair(rekey_messages: u64) -> (FrameCipher, FrameCipher) {
    let a = derive_channel_keys(SECRET, b"transcript", true);
    let b = derive_channel_keys(SECRET, b"transcript", false);
    (FrameCipher::new(a, rekey_messages), FrameCipher::new(b, rekey_messages))
}

#[test]
fn both_sides_derive_mirrored_keys() {
    let a = derive_channel_keys(SECRET, b"transcript", true);
    let b = derive_channel_keys(SECRET, b"transcript", false);
    assert_eq!(a.send, b.recv);
    assert_eq!(a.recv, b.send);
    assert_eq!(a.mac, b.mac);
    assert_ne!(a.send, a.recv);
    assert_ne!(a.send, a.mac);
}

#[test]
fn keys_depend_on_secret_and_transcript() {
    let a = derive_channel_keys(SECRET, b"transcript", true);
    assert_ne!(a.send, derive_channel_keys([4u8; 32], b"transcript", true).send);
    assert_ne!(a.send, derive_channel_keys(SECRET, b"other", true).send);
}

#[test]
fn frames_round_trip_both_ways() {
    let (mut a, mut b) = pair(1 << 20);
    let c = a.encrypt(b"hello");
    assert_ne!(c, b"hello");
    assert_eq!(b.decrypt(&c).unwrap(), b"hello");
    let c = b.encrypt(b"reply");
    assert_eq!(a.decrypt(&c).unwrap(), b"reply");
}

#[test]
fn replay_is_rejected() {
    let (mut a, mut b) = pair(1 << 20);
    let c = a.encrypt(b"once");
    assert!(b.decrypt(&c).is_ok());
    assert_eq!(b.decrypt(&c), Err(AuthError::Decrypt));
}

#[test]
fn reordered_frames_are_rejected_without_losing_sync() {
    let (mut a, mut b) = pair(1 << 20);
    let c1 = a.encrypt(b"one");
    let c2 = a.encrypt(b"two");
    assert_eq!(b.decrypt(&c2), Err(AuthError::Decrypt));
    assert_eq!(b.decrypt(&c1).unwrap(), b"one");
    assert_eq!(b.decrypt(&c2).unwrap(), b"two");
}

#[test]
fn tampered_frame_is_rejected() {
    let (mut a, mut b) = pair(1 << 20);
    let mut c = a.encrypt(b"data");
    c[0] ^= 1;
    assert_eq!(b.decrypt(&c), Err(AuthError::Decrypt));
}

#[test]
fn both_sides_keep_working_across_message_count_rekeys() {
    let (mut a, mut b) = pair(4);
    for i in 0..25u8 {
        let c = a.encrypt(&[i; 10]);
        assert_eq!(b.decrypt(&c).unwrap(), vec![i; 10], "a->b message {i}");
        let c = b.encrypt(&[i; 3]);
        assert_eq!(a.decrypt(&c).unwrap(), vec![i; 3], "b->a message {i}");
    }
}

#[test]
fn rekey_changes_the_key_deterministically() {
    let k = [9u8; 32];
    assert_ne!(rekey(&k), k);
    assert_eq!(rekey(&k), rekey(&k));
    assert_ne!(rekey(&rekey(&k)), rekey(&k));
}

#[test]
fn forced_rekey_must_happen_on_both_ends() {
    let (mut a, mut b) = pair(1 << 20);
    let c = a.encrypt(b"before");
    assert!(b.decrypt(&c).is_ok());
    a.force_rekey();
    b.force_rekey();
    let c = a.encrypt(b"after");
    assert_eq!(b.decrypt(&c).unwrap(), b"after");
    a.force_rekey(); // only one side
    let c = a.encrypt(b"lost");
    assert_eq!(b.decrypt(&c), Err(AuthError::Decrypt));
}

// ---- phase 4, task 4: handshake helpers used by the network crate ----
use bitmesh_auth::channel::{hello_transcript, Ephemeral};
use bitmesh_contracts::Address;
use rand::rngs::StdRng;
use rand::SeedableRng;

#[test]
fn ephemeral_keys_agree_on_one_secret() {
    let mut rng = StdRng::seed_from_u64(1);
    let (a, b) = (Ephemeral::new(&mut rng), Ephemeral::new(&mut rng));
    assert_ne!(a.public(), b.public());
    assert_eq!(a.agree(&b.public()).unwrap(), b.agree(&a.public()).unwrap());
}

#[test]
fn a_low_order_ephemeral_key_is_refused() {
    let mut rng = StdRng::seed_from_u64(2);
    let a = Ephemeral::new(&mut rng);
    assert_eq!(a.agree(&[0u8; 32]), Err(AuthError::BadKey));
}

#[test]
fn the_hello_transcript_is_the_four_fields_in_order() {
    let (ie, re) = ([1u8; 32], [2u8; 32]);
    let (ia, ra) = (Address([3; 20]), Address([4; 20]));
    let t = hello_transcript(&ie, &re, &ia, &ra);
    assert_eq!(t.len(), 32 + 32 + 20 + 20);
    assert_eq!(&t[..32], &ie);
    assert_eq!(&t[32..64], &re);
    assert_eq!(&t[64..84], &ia.0);
    assert_eq!(&t[84..], &ra.0);
}

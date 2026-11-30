//! The three proofs on a transaction (master blueprint 7.1) [P-17, P-18].
//! H1: HMAC with the session MAC key (checked only by the direct receiver).
//! H2: HMAC with the rotating pool epoch key (checked by every validator).
//! H3: the sender's ECDSA signature.
use bitmesh_contracts::{Hash32, PublicKeyBytes, SignatureBytes, TxBody};
use ssz::Encode;

use crate::kdf::{hkdf32, hmac, hmac_verify};
use crate::{sign::verify, KeyStore};

/// ⌊time_ms / (rotation_s × 1000)⌋ (master 5).
pub fn epoch_of(time_ms: u64, rotation_s: u64) -> u64 {
    time_ms / (rotation_s * 1000)
}

/// `HKDF-SHA256(ikm = pool_key, salt = pool_id, info = "BITMESH/v1/epoch" ‖ u64le(epoch), len 32)`.
pub fn epoch_key(pool_key: &[u8; 32], pool_id: &Hash32, epoch: u64) -> [u8; 32] {
    let mut info = b"BITMESH/v1/epoch".to_vec();
    info.extend_from_slice(&epoch.to_le_bytes());
    hkdf32(pool_key, Some(&pool_id.0), &info)
}

pub fn make_h1(mac_key: &[u8; 32], body: &TxBody) -> Hash32 {
    Hash32(hmac(mac_key, &body.as_ssz_bytes()))
}

/// The key used is the epoch of the transaction's own timestamp.
pub fn make_h2(pool_key: &[u8; 32], pool_id: &Hash32, body: &TxBody, rotation_s: u64) -> Hash32 {
    let key = epoch_key(pool_key, pool_id, epoch_of(body.timestamp_ms, rotation_s));
    Hash32(hmac(&key, &body.as_ssz_bytes()))
}

pub fn make_h3(ks: &dyn KeyStore, body: &TxBody) -> SignatureBytes {
    ks.sign("tx", &body.as_ssz_bytes())
}

pub fn check_h1(mac_key: &[u8; 32], body: &TxBody, h1: &Hash32) -> bool {
    hmac_verify(mac_key, &body.as_ssz_bytes(), &h1.0)
}

/// Accepted if the transaction's epoch is within `tolerance` epochs of the epoch of `now_ms`
/// (`auth.epoch_tolerance`, 1 = current epoch −1, 0, +1) and the HMAC verifies.
pub fn check_h2(
    pool_key: &[u8; 32],
    pool_id: &Hash32,
    body: &TxBody,
    h2: &Hash32,
    now_ms: u64,
    rotation_s: u64,
    tolerance: u64,
) -> bool {
    let tx_epoch = epoch_of(body.timestamp_ms, rotation_s);
    let now_epoch = epoch_of(now_ms, rotation_s);
    if tx_epoch.abs_diff(now_epoch) > tolerance {
        return false;
    }
    hmac_verify(&epoch_key(pool_key, pool_id, tx_epoch), &body.as_ssz_bytes(), &h2.0)
}

pub fn check_h3(sender_key: &PublicKeyBytes, body: &TxBody, sig: &SignatureBytes) -> bool {
    verify(sender_key, "tx", &body.as_ssz_bytes(), sig)
}

//! Pool key grants (master blueprint 7.3) [P-18, P-19].
//! `k = HKDF-SHA256(ikm = ECDH(E, member.encryption_key), salt = pool_id, info = "BITMESH/v1/pool-key", 32)`;
//! `ciphertext = ChaCha20-Poly1305(k, nonce, pool_key)`, no associated data.
use bitmesh_contracts::{Address, ByteList, Hash32, PoolKeyGrant, PublicKeyBytes};
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use p256::ecdsa::VerifyingKey;
use rand::Rng;

use crate::kdf::hkdf32;
use crate::{AuthError, KeyStore};

const INFO: &[u8] = b"BITMESH/v1/pool-key";

/// True if the bytes are a valid compressed P-256 point (tag 2 or 3).
pub fn is_valid_public_key(pk: &PublicKeyBytes) -> bool {
    matches!(pk.0[0], 2 | 3) && VerifyingKey::from_sec1_bytes(&pk.0).is_ok()
}

fn random_scalar(rng: &mut impl Rng) -> p256::SecretKey {
    loop {
        let mut bytes = [0u8; 32];
        rng.fill_bytes(&mut bytes);
        if let Ok(key) = p256::SecretKey::from_slice(&bytes) {
            return key;
        }
    }
}

fn cipher(shared: &[u8; 32], pool_id: &Hash32) -> ChaCha20Poly1305 {
    let k = hkdf32(shared, Some(&pool_id.0), INFO);
    ChaCha20Poly1305::new_from_slice(&k).expect("32-byte key")
}

/// Encrypt the pool key for one member using a fresh ephemeral key and nonce from `rng`.
pub fn seal_pool_key(
    rng: &mut impl Rng,
    pool_key: &[u8; 32],
    pool_id: &Hash32,
    recipient: Address,
    recipient_enc_key: &PublicKeyBytes,
) -> PoolKeyGrant {
    let ephemeral = random_scalar(rng);
    let peer = p256::PublicKey::from_sec1_bytes(&recipient_enc_key.0).expect("recipient encryption key is a valid point");
    let shared = p256::ecdh::diffie_hellman(ephemeral.to_nonzero_scalar(), peer.as_affine());
    let mut shared_bytes = [0u8; 32];
    shared_bytes.copy_from_slice(shared.raw_secret_bytes());
    let mut nonce = [0u8; 12];
    rng.fill_bytes(&mut nonce);
    let ciphertext = cipher(&shared_bytes, pool_id)
        .encrypt(&Nonce::try_from(&nonce[..]).expect("12-byte nonce"), &pool_key[..])
        .expect("encryption cannot fail");
    let point = VerifyingKey::from_affine(*ephemeral.public_key().as_affine()).expect("valid point").to_sec1_point(true);
    let mut ephemeral_key = [0u8; 33];
    ephemeral_key.copy_from_slice(point.as_bytes());
    PoolKeyGrant {
        pool_id: *pool_id,
        recipient,
        ephemeral_key: PublicKeyBytes(ephemeral_key),
        nonce: ByteList::new(nonce.to_vec()).expect("12 bytes"),
        ciphertext: ByteList::new(ciphertext).expect("48 bytes"),
    }
}

/// Decrypt a grant with this device's encryption key. `BadKey` for an invalid ephemeral point,
/// `Decrypt` for a wrong recipient, wrong pool, bad nonce length or tampering.
pub fn open_pool_key(ks: &dyn KeyStore, grant: &PoolKeyGrant) -> Result<[u8; 32], AuthError> {
    if !is_valid_public_key(&grant.ephemeral_key) {
        return Err(AuthError::BadKey);
    }
    if grant.nonce.len() != 12 {
        return Err(AuthError::Decrypt);
    }
    let shared = ks.agree(&grant.ephemeral_key);
    let nonce = Nonce::try_from(grant.nonce.as_slice()).map_err(|_| AuthError::Decrypt)?;
    let plain = cipher(&shared, &grant.pool_id)
        .decrypt(&nonce, grant.ciphertext.as_slice())
        .map_err(|_| AuthError::Decrypt)?;
    plain.try_into().map_err(|_| AuthError::Decrypt)
}

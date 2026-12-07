//! Secure-channel key schedule and frame cipher (master blueprint 7.2) [P-16]. No I/O: the handshake
//! messages travel in `network`; this module only turns the shared secret and transcript into keys and
//! encrypts / decrypts frames.
use chacha20poly1305::aead::{Aead, KeyInit};
use chacha20poly1305::{ChaCha20Poly1305, Nonce};
use sha2::{Digest, Sha256};

use bitmesh_contracts::Address;
use rand::Rng;

use crate::kdf::{hkdf, hkdf32};
use crate::AuthError;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ChannelKeys {
    pub send: [u8; 32],
    pub recv: [u8; 32],
    /// Session MAC key used for H1.
    pub mac: [u8; 32],
}

/// `okm = HKDF-SHA256(ikm = secret, salt = SHA-256(transcript), info = "BITMESH/v1/channel", 96)`:
/// bytes 0–31 initiator→responder, 32–63 responder→initiator, 64–95 `mac`.
pub fn derive_channel_keys(secret: [u8; 32], transcript: &[u8], initiator: bool) -> ChannelKeys {
    let salt = Sha256::digest(transcript);
    let mut okm = [0u8; 96];
    hkdf(&secret, Some(&salt), b"BITMESH/v1/channel", &mut okm);
    let i2r: [u8; 32] = okm[..32].try_into().expect("32 bytes");
    let r2i: [u8; 32] = okm[32..64].try_into().expect("32 bytes");
    let mac: [u8; 32] = okm[64..].try_into().expect("32 bytes");
    if initiator {
        ChannelKeys { send: i2r, recv: r2i, mac }
    } else {
        ChannelKeys { send: r2i, recv: i2r, mac }
    }
}

/// `key' = HKDF-SHA256(ikm = key, salt = empty, info = "BITMESH/v1/rekey", 32)`.
pub fn rekey(key: &[u8; 32]) -> [u8; 32] {
    hkdf32(key, None, b"BITMESH/v1/rekey")
}

struct Direction {
    key: [u8; 32],
    counter: u64,
    /// frames sent/received under the current key
    used: u64,
}

impl Direction {
    fn new(key: [u8; 32]) -> Self {
        Direction { key, counter: 0, used: 0 }
    }
    fn nonce(&self) -> Nonce {
        let mut n = [0u8; 12];
        n[4..].copy_from_slice(&self.counter.to_le_bytes());
        Nonce::try_from(&n[..]).expect("12 bytes")
    }
    fn cipher(&self) -> ChaCha20Poly1305 {
        ChaCha20Poly1305::new_from_slice(&self.key).expect("32-byte key")
    }
    fn advance(&mut self, rekey_after: u64) {
        self.counter += 1;
        self.used += 1;
        if self.used >= rekey_after {
            self.rotate();
        }
    }
    fn rotate(&mut self) {
        self.key = rekey(&self.key);
        self.counter = 0;
        self.used = 0;
    }
}

/// Encrypts outgoing and decrypts incoming frames. Nonce = 4 zero bytes ‖ u64le counter (never sent).
/// Each direction rekeys after `rekey_messages` frames (`channel.rekey_messages`); the time-based rekey
/// (`channel.rekey_seconds`) is triggered by the caller with [`FrameCipher::force_rekey`] at the same
/// point of the stream on both ends.
pub struct FrameCipher {
    send: Direction,
    recv: Direction,
    rekey_messages: u64,
    mac: [u8; 32],
}

impl FrameCipher {
    pub fn new(keys: ChannelKeys, rekey_messages: u64) -> Self {
        assert!(rekey_messages > 0, "rekey_messages must be positive");
        FrameCipher { send: Direction::new(keys.send), recv: Direction::new(keys.recv), rekey_messages, mac: keys.mac }
    }

    pub fn mac_key(&self) -> [u8; 32] {
        self.mac
    }

    pub fn encrypt(&mut self, plaintext: &[u8]) -> Vec<u8> {
        let out = self.send.cipher().encrypt(&self.send.nonce(), plaintext).expect("encryption cannot fail");
        self.send.advance(self.rekey_messages);
        out
    }

    /// A frame that fails to decrypt (replayed, reordered, tampered, wrong key) leaves the state unchanged.
    pub fn decrypt(&mut self, ciphertext: &[u8]) -> Result<Vec<u8>, AuthError> {
        let plain = self.recv.cipher().decrypt(&self.recv.nonce(), ciphertext).map_err(|_| AuthError::Decrypt)?;
        self.recv.advance(self.rekey_messages);
        Ok(plain)
    }

    /// Rekey both directions now and reset the counters. Both ends must call it at the same point.
    pub fn force_rekey(&mut self) {
        self.send.rotate();
        self.recv.rotate();
    }
}

/// Bytes both sides sign in `SessionHello` (domain `hello`) and use as the HKDF transcript:
/// `initiator_eph ‖ responder_eph ‖ initiator_addr ‖ responder_addr` (master 7.2).
pub fn hello_transcript(initiator_eph: &[u8; 32], responder_eph: &[u8; 32], initiator: &Address, responder: &Address) -> Vec<u8> {
    let mut out = Vec::with_capacity(104);
    out.extend_from_slice(initiator_eph);
    out.extend_from_slice(responder_eph);
    out.extend_from_slice(&initiator.0);
    out.extend_from_slice(&responder.0);
    out
}

/// A fresh X25519 key pair for one handshake.
pub struct Ephemeral {
    secret: x25519_dalek::StaticSecret,
    public: [u8; 32],
}

impl Ephemeral {
    pub fn new(rng: &mut impl Rng) -> Self {
        let mut bytes = [0u8; 32];
        rng.fill_bytes(&mut bytes);
        let secret = x25519_dalek::StaticSecret::from(bytes);
        let public = x25519_dalek::PublicKey::from(&secret).to_bytes();
        Ephemeral { secret, public }
    }

    pub fn public(&self) -> [u8; 32] {
        self.public
    }

    /// `X25519(own_eph, peer_eph)`; a peer key of small order (all-zero result) is refused.
    pub fn agree(&self, peer: &[u8; 32]) -> Result<[u8; 32], AuthError> {
        let shared = self.secret.diffie_hellman(&x25519_dalek::PublicKey::from(*peer));
        if !shared.was_contributory() {
            return Err(AuthError::BadKey);
        }
        Ok(shared.to_bytes())
    }
}

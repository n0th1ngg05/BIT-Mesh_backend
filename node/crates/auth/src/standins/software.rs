//! Software key store: testbench stand-in, P-39; never used in production.
//! Real devices use the Android keystore (phase 8).
use bitmesh_contracts::{address_from_key, Address, Attestation, PublicKeyBytes, SignatureBytes};
use p256::ecdsa::{SigningKey, VerifyingKey};
use p256::{PublicKey, SecretKey};
use rand::Rng;

use crate::sign::sign_with;
use crate::KeyStore;

pub struct SoftwareKeyStore {
    sign_key: SigningKey,
    enc_key: SecretKey,
}

fn random_valid_secret(rng: &mut impl Rng) -> [u8; 32] {
    loop {
        let mut bytes = [0u8; 32];
        rng.fill_bytes(&mut bytes);
        if SecretKey::from_slice(&bytes).is_ok() {
            return bytes;
        }
    }
}

fn compressed(key: &VerifyingKey) -> PublicKeyBytes {
    let point = key.to_sec1_point(true);
    let mut out = [0u8; 33];
    out.copy_from_slice(point.as_bytes());
    PublicKeyBytes(out)
}

impl SoftwareKeyStore {
    /// Keys from an injected random source (tests use a seeded one).
    pub fn generate(rng: &mut impl Rng) -> Self {
        let sign = random_valid_secret(rng);
        let enc = random_valid_secret(rng);
        Self::from_secrets(sign, enc)
    }

    /// Panics if either secret is not a valid P-256 scalar (zero or ≥ n).
    pub fn from_secrets(sign: [u8; 32], enc: [u8; 32]) -> Self {
        SoftwareKeyStore {
            sign_key: SigningKey::from_slice(&sign).expect("valid signing secret"),
            enc_key: SecretKey::from_slice(&enc).expect("valid encryption secret"),
        }
    }
}

impl KeyStore for SoftwareKeyStore {
    fn address(&self) -> Address {
        address_from_key(&self.signing_key())
    }
    fn signing_key(&self) -> PublicKeyBytes {
        compressed(self.sign_key.verifying_key())
    }
    fn encryption_key(&self) -> PublicKeyBytes {
        compressed(&VerifyingKey::from_affine(*self.enc_key.public_key().as_affine()).expect("valid point"))
    }
    fn attestation(&self) -> Attestation {
        Attestation::Simulated
    }
    fn sign(&self, domain: &str, ssz: &[u8]) -> SignatureBytes {
        sign_with(&self.sign_key, domain, ssz)
    }
    fn agree(&self, peer: &PublicKeyBytes) -> [u8; 32] {
        let peer = PublicKey::from_sec1_bytes(&peer.0).expect("peer key must be a valid P-256 point");
        let shared = p256::ecdh::diffie_hellman(self.enc_key.to_nonzero_scalar(), peer.as_affine());
        let mut out = [0u8; 32];
        out.copy_from_slice(shared.raw_secret_bytes());
        out
    }
}

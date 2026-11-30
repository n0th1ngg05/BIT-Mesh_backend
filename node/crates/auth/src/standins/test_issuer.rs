//! Test issuer: plays the central server's root and issuer keys. Testbench and tests only (P-39).
use bitmesh_contracts::{
    address_from_key, sha256, Address, BalanceCertificate, DeviceCertificate, IssuerCertificate, List, PublicKeyBytes,
};
use rand::Rng;
use ssz::Encode;

use crate::certs::{balance_body, device_body, issuer_body};
use crate::standins::SoftwareKeyStore;
use crate::KeyStore;

pub struct TestIssuer {
    root: SoftwareKeyStore,
    issuer: SoftwareKeyStore,
}

impl TestIssuer {
    pub fn new(rng: &mut impl Rng) -> Self {
        TestIssuer { root: SoftwareKeyStore::generate(rng), issuer: SoftwareKeyStore::generate(rng) }
    }

    /// Fixed secrets, so test vectors are reproducible. Panics on an invalid scalar.
    pub fn from_secrets(root: [u8; 32], issuer: [u8; 32]) -> Self {
        TestIssuer {
            root: SoftwareKeyStore::from_secrets(root, [1; 32]),
            issuer: SoftwareKeyStore::from_secrets(issuer, [2; 32]),
        }
    }

    pub fn root_key(&self) -> PublicKeyBytes {
        self.root.signing_key()
    }

    /// Issuer certificate; `key_id` is SHA-256 of the issuer public key.
    pub fn issuer_cert(&self, valid_from_ms: u64, valid_until_ms: u64) -> IssuerCertificate {
        let public_key = self.issuer.signing_key();
        let mut cert = IssuerCertificate {
            key_id: sha256(&public_key.0),
            public_key,
            valid_from_ms,
            valid_until_ms,
            root_signature: bitmesh_contracts::SignatureBytes([0; 64]),
        };
        cert.root_signature = self.root.sign("issuer-cert", &issuer_body(&cert).as_ssz_bytes());
        cert
    }

    fn issuer_id(&self) -> bitmesh_contracts::Hash32 {
        sha256(&self.issuer.signing_key().0)
    }

    pub fn device_cert(&self, ks: &dyn KeyStore, issued_ms: u64, expires_ms: u64) -> DeviceCertificate {
        let signing_key = ks.signing_key();
        let cert = DeviceCertificate {
            address: address_from_key(&signing_key),
            signing_key,
            encryption_key: ks.encryption_key(),
            attestation: ks.attestation().code(),
            issued_ms,
            expires_ms,
            issuer_key_id: self.issuer_id(),
            signature: bitmesh_contracts::SignatureBytes([0; 64]),
        };
        self.resign_device(cert)
    }

    /// Re-sign a (possibly altered) device certificate; for building deliberately wrong certificates in tests.
    pub fn resign_device(&self, mut cert: DeviceCertificate) -> DeviceCertificate {
        cert.signature = self.issuer.sign("device-cert", &device_body(&cert).as_ssz_bytes());
        cert
    }

    pub fn balance_cert(
        &self,
        address: Address,
        balance: u64,
        last_nonce: u64,
        issued_ms: u64,
        in_pool: bool,
        revoked: Vec<Address>,
    ) -> BalanceCertificate {
        let cert = BalanceCertificate {
            address,
            balance,
            last_nonce,
            issued_ms,
            in_pool,
            revoked: List::new(revoked).expect("at most 1024 revoked addresses"),
            issuer_key_id: self.issuer_id(),
            signature: bitmesh_contracts::SignatureBytes([0; 64]),
        };
        self.resign_balance(cert)
    }

    pub fn resign_balance(&self, mut cert: BalanceCertificate) -> BalanceCertificate {
        cert.signature = self.issuer.sign("balance-cert", &balance_body(&cert).as_ssz_bytes());
        cert
    }
}

//! The key store interface (master blueprint 11.1). Production implementations live in the Android layer
//! (phase 8); the software stand-in in `standins` is for testbench only.
use bitmesh_contracts::{Address, Attestation, Hash32, PublicKeyBytes, SignatureBytes};

/// What a hardware key store carries when its keys were made for one enrolment (phase 9, decision 0007): the central
/// challenge they were bound to and the SSZ `AttestationEvidence`. Enrolment sends these instead of fetching a new challenge.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct EnrolmentProof {
    pub challenge: Hash32,
    pub evidence: Vec<u8>,
}

pub trait KeyStore: Send + Sync {
    fn address(&self) -> Address;
    /// P-256 signing public key, SEC1 compressed (33 bytes).
    fn signing_key(&self) -> PublicKeyBytes;
    /// P-256 key-agreement public key, SEC1 compressed (33 bytes) [P-29].
    fn encryption_key(&self) -> PublicKeyBytes;
    fn attestation(&self) -> Attestation;
    /// ECDSA P-256 over SHA-256 of `signing_bytes(domain, ssz)`; 64 bytes `r‖s`, low-S [P-29].
    fn sign(&self, domain: &str, ssz: &[u8]) -> SignatureBytes;
    /// ECDH with the encryption key; returns the 32-byte shared x-coordinate (callers run HKDF).
    fn agree(&self, peer: &PublicKeyBytes) -> [u8; 32];
    /// Present only for keys made for an enrolment with attestation 1 or 2; the stand-ins have none.
    fn enrolment_proof(&self) -> Option<EnrolmentProof> {
        None
    }
}

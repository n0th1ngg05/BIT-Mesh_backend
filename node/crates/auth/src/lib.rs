//! BIT-Mesh authentication: key store trait, signatures, envelopes (and, in later tasks, certificates,
//! proofs H1/H2/H3, pool key grants and the secure-channel key schedule). No I/O.
pub mod certs;
pub mod channel;
pub mod envelope;
mod kdf;
pub mod keys;
pub mod pool_key;
pub mod proofs;
pub mod sign;
pub mod standins;

pub use envelope::{open_envelope, seal_envelope};
pub use keys::KeyStore;
pub use sign::verify;

/// Errors from the authentication crate.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum AuthError {
    #[error("bad signature")]
    BadSignature,
    #[error("sender address does not match the key")]
    SenderMismatch,
    #[error("bad key material")]
    BadKey,
    #[error("decryption failed")]
    Decrypt,
}

//! Sealing and opening signed envelopes (master blueprint 6.1).
use bitmesh_contracts::{address_from_key, ByteList, Envelope, MsgType, PublicKeyBytes, SignatureBytes, ENVELOPE_VERSION};
use ssz::Encode;

use crate::{sign::verify, AuthError, KeyStore};

/// Build an envelope signed with domain `envelope`. Panics only if `payload` exceeds 1 MiB (a caller bug).
pub fn seal_envelope(ks: &dyn KeyStore, msg_type: MsgType, sent_ms: u64, payload: Vec<u8>) -> Envelope {
    let mut env = Envelope {
        msg_type: msg_type.code(),
        version: ENVELOPE_VERSION,
        sender: ks.address(),
        sent_ms,
        payload: ByteList::new(payload).expect("payload within the 1 MiB limit"),
        signature: SignatureBytes([0u8; 64]),
    };
    env.signature = ks.sign("envelope", &env.unsigned().as_ssz_bytes());
    env
}

/// Check that `sender_key` belongs to `env.sender` and signed the envelope.
pub fn open_envelope(env: &Envelope, sender_key: &PublicKeyBytes) -> Result<(), AuthError> {
    if address_from_key(sender_key) != env.sender {
        return Err(AuthError::SenderMismatch);
    }
    if verify(sender_key, "envelope", &env.unsigned().as_ssz_bytes(), &env.signature) {
        Ok(())
    } else {
        Err(AuthError::BadSignature)
    }
}

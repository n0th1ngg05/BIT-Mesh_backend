//! ECDSA P-256 signing and verification (master blueprint 5). Signers normalise to low-S; verifiers
//! reject high-S [P-29].
use bitmesh_contracts::{signing_bytes, PublicKeyBytes, SignatureBytes};
use p256::ecdsa::signature::{Signer, Verifier};
use p256::ecdsa::{Signature, SigningKey, VerifyingKey};

/// Sign `signing_bytes(domain, ssz)` deterministically (RFC 6979) and return `r‖s` in low-S form.
pub(crate) fn sign_with(key: &SigningKey, domain: &str, ssz: &[u8]) -> SignatureBytes {
    let sig: Signature = key.sign(&signing_bytes(domain, ssz));
    let low = sig.normalize_s();
    let mut out = [0u8; 64];
    out.copy_from_slice(&low.to_bytes());
    SignatureBytes(out)
}

/// True only if `sig` is a valid, low-S signature by `pk` over `signing_bytes(domain, ssz)`.
/// Malformed keys or signatures return false.
pub fn verify(pk: &PublicKeyBytes, domain: &str, ssz: &[u8], sig: &SignatureBytes) -> bool {
    // Only the canonical compressed encodings (tag 2 or 3) are accepted; the SEC1 decoder would also take
    // other tags (for example 5) for the same point, which would give one key several addresses.
    if !matches!(pk.0[0], 2 | 3) {
        return false;
    }
    let Ok(key) = VerifyingKey::from_sec1_bytes(&pk.0) else { return false };
    let Ok(signature) = Signature::from_slice(&sig.0) else { return false };
    if signature.normalize_s() != signature {
        return false; // high-S: malleable twin of a valid signature
    }
    key.verify(&signing_bytes(domain, ssz), &signature).is_ok()
}

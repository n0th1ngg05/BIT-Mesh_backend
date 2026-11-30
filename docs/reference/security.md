# Security: keys, certificates, proofs, channel

Built in `node/crates/auth` (`bitmesh-auth`, pure, no I/O). Sections are added as phase 2 tasks land.
Everything here that carries a `[P-xx]` tag is a proposal pending team review.

## Keys and signatures (phase 2 task 1) [P-29]
- `KeyStore` (file `keys.rs`) is the interface to a device's keys: `address`, `signing_key`, `encryption_key`,
  `attestation`, `sign(domain, ssz)`, `agree(peer)`. Signing and key agreement use two separate P-256 keys.
- `standins::SoftwareKeyStore` is the **testbench stand-in** (P-39; attestation `Simulated`; never used in
  production). `generate(rng)` takes an injected random source (`rand::Rng`; tests use a seeded one),
  `from_secrets(sign, enc)` builds fixed keys.
- A signature is ECDSA P-256 over SHA-256 of `signing_bytes(domain, ssz)` (see contracts.md), 64 bytes `r‖s`,
  deterministic (RFC 6979), always low-S.
- `verify(pk, domain, ssz, sig)` returns false for: wrong key, wrong domain, any changed byte, a **high-S** signature
  (the malleable twin `n − s`), a malformed key or signature, and any public key whose first byte is not 2 or 3
  (the SEC1 decoder would otherwise accept other tags for the same point).
- `agree` returns the raw 32-byte ECDH x-coordinate; callers derive keys with HKDF (task 3).
- `seal_envelope(ks, type, sent_ms, payload)` builds a version-1 envelope signed with domain `envelope`;
  `open_envelope(env, sender_key)` returns `SenderMismatch` if the key does not hash to `env.sender` and
  `BadSignature` if the signature does not verify.

Tests: `cargo test -p bitmesh-auth` (`tests/keys.rs`, 13 tests).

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

## Certificates (phase 2 task 2) [P-19, P-28]
File `certs.rs`. Chain: root key (`TrustAnchor`) → `IssuerCertificate` → `DeviceCertificate` / `BalanceCertificate`.
- Each signature covers the SSZ of the container **without its signature field**. Because the revocation list makes
  the balance certificate variable-length, the unsigned forms are explicit structs: `IssuerCertificateBody`,
  `DeviceCertificateBody`, `BalanceCertificateBody` (same field order as the full container, minus the signature).
  Domains: `issuer-cert`, `device-cert`, `balance-cert`.
- `verify_issuer(anchor, cert, now)`: root signature, then `valid_from ≤ now ≤ valid_until` (both inclusive).
- `verify_device(anchor, issuer, device, revoked, now)`, in this order: issuer root-signed and valid at the time the
  device certificate was issued, device names this issuer (`WrongIssuer`), signature, address = hash of signing key
  (`AddressMismatch`), `issued ≤ now ≤ expires`, not in the revoked set.
- `verify_balance(anchor, issuer, balance, device)`: same issuer rules, signature, address equals the device
  certificate's address. A balance certificate has no expiry of its own; callers refresh it by
  `certs.balance_refresh_seconds`.
- Errors (`CertError`): `BadSignature`, `Expired`, `NotYetValid`, `Revoked`, `WrongIssuer`, `AddressMismatch`.
- **Time ruling:** issuer certificates last 30 days but device certificates 365 [P-19, P-28]. If the issuer window were
  checked against "now", every device certificate would fail after 30 days. So a leaf is checked against the issuer
  window at the leaf's own `issued_ms`. Consequence for the team: a leaked old issuer key could sign certificates
  back-dated into its own window, so retired issuer keys must be destroyed or an issuer revocation rule added.
- `standins::TestIssuer` plays the central server's keys in tests and testbench (`key_id` = SHA-256 of the issuer key).

Tests: `cargo test -p bitmesh-auth` (`tests/certs.rs`, 8 tests).

## Proofs H1, H2, H3 (phase 2 task 3) [P-17, P-18]
File `proofs.rs`. All three cover the SSZ of the `TxBody`.
- **H3** = the sender's account signature, domain `tx` (`make_h3`, `check_h3`).
- **H2** = `HMAC-SHA256(epoch_key, SSZ(body))`. `epoch_key = HKDF-SHA256(ikm = pool_key, salt = pool_id,
  info = "BITMESH/v1/epoch" ‖ u64le(epoch))`, `epoch = ⌊timestamp_ms / (hash_rotation_seconds × 1000)⌋` of the **transaction's**
  timestamp. `check_h2(pool_key, pool_id, body, h2, now_ms, rotation_s, tolerance)` accepts only if the transaction's
  epoch is within `tolerance` (`auth.epoch_tolerance`, 1) of the epoch of `now_ms` **and** the HMAC verifies; so epochs
  −1, 0, +1 pass and ±2 fail, tested at the first and last millisecond of each epoch. (The blueprint signature of
  `check_h2` omitted the `h2` argument; it is a parameter here.)
- **H1** = `HMAC-SHA256(session mac_key, SSZ(body))`; checked only by the direct receiver (`make_h1`, `check_h1`).
- Tag comparisons are constant-time.

## Pool key grants (task 3) [P-18, P-19]
File `pool_key.rs`. `seal_pool_key(rng, pool_key, pool_id, recipient, recipient_enc_key)`: fresh ephemeral P-256 key E and
12-byte nonce from the injected rng; `k = HKDF-SHA256(ECDH(E, recipient key), salt = pool_id, info = "BITMESH/v1/pool-key")`;
ChaCha20-Poly1305 with no associated data (ciphertext is 48 bytes). `open_pool_key(ks, grant)` returns
`BadKey` for an ephemeral key that is not a valid point (checked first, so a bad network value cannot panic the key
store), and `Decrypt` for the wrong recipient, wrong pool id, bad nonce length or any tampering.
`is_valid_public_key` exposes the point check.

## Secure channel keys (task 3) [P-16]
File `channel.rs` (no I/O; the handshake messages belong to the network crate, phase 4).
- `derive_channel_keys(secret, transcript, initiator)`: HKDF-SHA256, salt = SHA-256(transcript), info `BITMESH/v1/channel`,
  160 bytes (decision 0005): initiator's requests, responder's replies, responder's requests, initiator's replies, shared
  `mac` key for H1. `ChannelKeys` holds `requests` and `replies` (each `StreamKeys {send, recv}`) and `mac`; each end's `send`
  is the other end's `recv` on the same pair. Requests and replies never share a counter, so a node's own request and a reply
  it sends to the same peer can arrive in either order.
- `FrameCipher` encrypts with ChaCha20-Poly1305, nonce = 4 zero bytes ‖ u64le counter (the counter is implicit and never sent).
  A frame that fails to decrypt (replayed, reordered, tampered) leaves the counters unchanged, so the right frame still works.
- Each direction rekeys (`rekey(key)` = HKDF, info `BITMESH/v1/rekey`) after `channel.rekey_messages` frames and resets its counter.
  The time-based rekey (`channel.rekey_seconds`) is `force_rekey()`, which must be called on both ends at the same point of
  the stream; the coordinating message belongs to phase 4.

Tests: `cargo test -p bitmesh-auth` (`tests/proofs.rs` 8, `tests/channel.rs` 14 after decision 0005 (two of the three new key-schedule tests were written after the code, no RED); 38 in the crate so far).

## Python verification (phase 2 task 8)
`bitmesh_contracts/crypto.py` repeats the verification rules in Python for the central server and the dashboard:
low-S only, compressed keys with tag 2 or 3 only, the same certificate order and error names, the same H2
epoch rule, block and vote-certificate checks. `sign` returns low-S `r‖s` but is randomised (not RFC 6979), so
Python signatures are never used as test vectors; Rust writes those. See `contracts.md` for the vectors.

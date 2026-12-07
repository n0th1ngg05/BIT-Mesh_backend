# Contracts (messages, encodings, identifiers)

Implements master blueprint sections 5 and 6 (decisions P-04, P-05, P-09, P-11, P-12, P-16 to P-20, P-26 to P-29, P-31,
P-37, N-01; proposals live in `docs/proposals/2026-11-30-gap-proposals.md`). Rust crate `bitmesh-contracts`
(`contracts/rust`) and its Python mirror `bitmesh_contracts` (`contracts/python/bitmesh_contracts`), proven equal by
shared test vectors.

## What is where
| File | Contents |
|---|---|
| `src/types.rs` | `Address` (20 bytes), `Hash32`, `PublicKeyBytes` (33), `SignatureBytes` (64), `Mac6`; `ByteList<N>`; `List<T, N>`; `ContractError` |
| `src/messages.rs` | Every container of master 6.2, same names, field order and limits |
| `src/envelope.rs` | `Envelope`, `EnvelopeUnsigned`, `encode_frame`, `decode_frame`, `signing_bytes` |
| `src/codes.rs` | `MsgType` (codes of master 6.3) and the enumerations of master 6.4 |
| `src/ids.rs` | `address_from_key`, `tx_id`, `pool_id`, `container_hash`, `merkle_root`, `sha256` |
| `src/samples.rs` | Fixed sample values for every container; used by tests and by the vector generator |
| `src/vectors.rs`, `src/bin/gen_vectors.rs` | Builds and writes `contracts/test-vectors/phase1.json` |

## Behaviour
- Encoding is SSZ (`ethereum_ssz`), integers little-endian, hashes SHA-256. A frame is
  `snappy_framed(SSZ(Envelope))`.
- Lists and byte lists have fixed maximum lengths. Decoding a longer value **fails**; nothing is truncated.
  `ByteList::new` / `List::new` also refuse values over the limit.
- `decode_frame` fails with a `ContractError` (wire error code 1, `malformed`; `ContractError::code()`) when the
  Snappy data is bad, the decoded data is larger than the largest valid envelope (1,048,674 bytes), the SSZ is
  malformed, `version` is not 1, or `msg_type` is unknown. Code 12 is reserved and counts as unknown.
  The decoder does **not** check the signature; that belongs to the `auth` crate (a frame with a valid
  signature and `version = 2` is still rejected here).
- `signing_bytes(domain, ssz)` is `b"BITMESH/v1/" + domain + 0x00 + ssz`.
- `Address::to_hex()` gives `0x` plus 40 lowercase hex digits; `from_hex` needs the prefix and the exact length.
- `merkle_root(&[])` is `None`; one leaf is its own root; an odd level duplicates its last node.
- `pool_id` sorts the member addresses first, so input order does not matter [P-05].
- Network interruptions are not an `AuditKind` [P-41].

## Serialisation to JSON
All types implement `serde::Serialize` (byte values as `0x…` hex strings). This is used only to write test vectors.

## Tests
```bash
cargo test -p bitmesh-contracts        # 15 contract tests + 2 vector tests
```
They cover round trips of every container and every message type frame, rejection of bad Snappy, version 2,
unknown/reserved type codes, oversize payload and oversize list, `pool_id` order independence, Merkle roots of
0, 1, 2 and 3 leaves, the `signing_bytes` prefix, address hex handling and enum conversions.

## Python mirror
`contracts/python/bitmesh_contracts`: `types.py` (byte types as remerkleable `ByteVector`, hex helpers, `ContractError`
with `code = 1`, `decode`, `from_json`/`to_json`), `messages.py` (every container, same field order and limits),
`envelope.py` (`Envelope`, `encode_frame`, `decode_frame`, `signing_bytes`, `message_class`), `codes.py` (`IntEnum`s),
`ids.py` (same helper names as Rust). `decode_frame` has the same rejection rules as the Rust one.
Python decodes the Snappy frame fully before checking its size (no streaming limit), so a service that accepts frames
from the network must also cap the incoming message size.

## Shared test vectors
`contracts/test-vectors/phase1.json` (`{"version": 1, "cases": [...]}`) is written by Rust and read by both
languages. Case kinds: `container` (one per container, with `input` JSON, `ssz_hex`), `frame` (one per message type,
with `frame_hex`), `id` (address, tx id, pool id, container hash, signing bytes) and `merkle` (1 to 5 leaves).
Hex in `input` has a `0x` prefix; `ssz_hex`, `frame_hex`, `output_hex` are plain hex. Inputs are fixed, never random.
Regenerate after any contract change:
```bash
cargo run -p bitmesh-contracts --bin gen_vectors      # rewrites contracts/test-vectors/phase1.json
cargo test -p bitmesh-contracts                        # fails if the file is stale
python -m pytest tests/test_contracts.py tests/test_vectors_phase1.py   # 137 tests
```
The Python tests check that Python encodes each `input` to exactly the Rust `ssz_hex`, decodes each `frame_hex`
and gets the same envelope and payload type, and reproduces every id and Merkle root. Only SSZ and decoding are
compared byte for byte; Snappy output itself may differ between libraries, and both accept either.

## Schema documents (phase 1 task 6)
- `contracts/schema/messages.md` – copy of master section 6, with a header saying the master wins on any difference.
- `contracts/schema/telemetry.schema.json` – JSON Schema (draft 2020-12) for the telemetry events of master 11.3.
  `mode` is the node state of master 8.1 (`CENTRAL` … `REINTEGRATING`); `roles` are `ordinary|validator|relayer|primary|backup`;
  `pool_id` is `null` or `0x` + 64 hex. Only `tx_decided` has fixed extra fields (`tx_id`, `approved`, `reason`,
  `latency_ms`, `yes`, `no`); other event kinds may carry further fields until the dashboard phase fixes them.
- `contracts/test-vectors/telemetry-samples.json` – one valid sample per event kind (14) and three invalid ones.
```bash
python -m pytest tests/test_telemetry_schema.py     # 21 tests
```

## Phase 2 vectors and Python verification
`contracts/test-vectors/phase2.json` (`{"version": 1, "cases": [...]}`) holds cases for the rules both languages
implement. Every case has `name`, `kind`, `input` (JSON, bytes as `0x…` hex) and `expect`:

| kind | input | expect |
|---|---|---|
| `sign` | public key, domain, SSZ hex, signature | `valid` / `invalid` (valid, high-S twin, wrong domain, tampered message, key tag 5, other key, zero signature) |
| `cert` | `fn` = `verify_issuer` / `verify_device` / `verify_balance`, root key, certificates, revoked list, `now_ms` | `ok` or the error name (`BadSignature`, `Expired`, `NotYetValid`, `Revoked`, `WrongIssuer`, `AddressMismatch`) |
| `h2` | pool key, pool id, body, h2, `now_ms`, rotation, tolerance | `valid` / `invalid` (epochs −2…+2 at the first and last millisecond, tolerance 0, wrong key/pool/body) |
| `h3` | public key, body, signature | `valid` / `invalid` (includes high-S) |
| `role_sizes` | N and parameters (production N = 3…100, testbench N = 1…12) | `{v, r, b, approvals}` |
| `vote_certificate` | role list, validator keys, decision, approvals | `{"ok": bool}` or `{"error": name}` |
| `block` | block, previous hash, primary key | `ok` or the error name |

Rust writes the file from the app crate (the contracts crate may not depend on the rule crates):
```bash
cargo run -p bitmesh-app --bin gen_phase2_vectors   # rewrites contracts/test-vectors/phase2.json
cargo test -p bitmesh-app --test phase2_vectors     # fails if the file is stale
python -m pytest tests/test_vectors_phase2.py       # 183 tests
```
`contracts/test-vectors/sync-batches.json` (phase 5 task 2) holds three whole `SyncBatch` messages of one seven-member pool (valid chain, broken Merkle root, forged vote) with the members' keys, written by `cargo run -p bitmesh-app --bin gen_sync_vectors` and checked by `cargo test -p bitmesh-app --test sync_vectors` and `tests/central/test_sync_intake.py`.

Generating the file runs the Rust rule on every case and panics if the result differs from the written `expect`,
so the file never holds a case Rust disagrees with. The Python tests then run the same cases through
`bitmesh_contracts/crypto.py` (`verify`, `sign`, `verify_issuer/device/balance`, `check_h2`, `check_h3`, `make_h2`,
`verify_block`, `verify_vote_certificate`, `role_sizes`, plus the body containers that certificates and blocks sign).
Python errors carry the Rust variant name in `.code`. Python verifies; it does not implement ranking, role assignment,
the ledger, pool key grants or the channel key schedule.

# Contracts (messages, encodings, identifiers)

Implements master blueprint sections 5 and 6 (decisions P-04, P-05, P-09, P-11, P-12, P-16 to P-20, P-26 to P-29, P-31,
P-37, N-01; proposals live in `docs/proposals/2026-11-30-gap-proposals.md`). Rust crate `bitmesh-contracts`
(`contracts/rust`). The Python mirror and the shared test vectors are added by phase 1 task 5.

## What is where
| File | Contents |
|---|---|
| `src/types.rs` | `Address` (20 bytes), `Hash32`, `PublicKeyBytes` (33), `SignatureBytes` (64), `Mac6`; `ByteList<N>`; `List<T, N>`; `ContractError` |
| `src/messages.rs` | Every container of master 6.2, same names, field order and limits |
| `src/envelope.rs` | `Envelope`, `EnvelopeUnsigned`, `encode_frame`, `decode_frame`, `signing_bytes` |
| `src/codes.rs` | `MsgType` (codes of master 6.3) and the enumerations of master 6.4 |
| `src/ids.rs` | `address_from_key`, `tx_id`, `pool_id`, `container_hash`, `merkle_root`, `sha256` |
| `src/samples.rs` | Fixed sample values for every container; used by tests and by the vector generator |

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
cargo test -p bitmesh-contracts        # 15 tests in contracts/rust/tests/contracts.rs
```
They cover round trips of every container and every message type frame, rejection of bad Snappy, version 2,
unknown/reserved type codes, oversize payload and oversize list, `pool_id` order independence, Merkle roots of
0, 1, 2 and 3 leaves, the `signing_bytes` prefix, address hex handling and enum conversions.

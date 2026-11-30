# Node crates

The Rust workspace (`Cargo.toml` at `app/backend`) has one crate per module of master section 4.
Package names are `bitmesh-<folder>`. At this point every crate is an empty skeleton that only declares
the dependencies master section 4 allows; behaviour arrives in the phases named in
[modules.md](../modules.md).

| Folder | Package | Allowed BIT-Mesh dependencies |
|---|---|---|
| `contracts/rust` | `bitmesh-contracts` | none |
| `node/crates/auth` | `bitmesh-auth` | contracts |
| `node/crates/transaction` | `bitmesh-transaction` | contracts, auth |
| `node/crates/consensus` | `bitmesh-consensus` | contracts, auth |
| `node/crates/ledger` | `bitmesh-ledger` | contracts, auth, transaction, consensus |
| `node/crates/pool` | `bitmesh-pool` | contracts, consensus |
| `node/crates/whiteboard` | `bitmesh-whiteboard` | contracts, auth, consensus, ledger |
| `node/crates/storage` | `bitmesh-storage` | contracts |
| `node/crates/network` | `bitmesh-network` | contracts, auth |
| `node/crates/sync` | `bitmesh-sync` | contracts, auth, ledger, storage |
| `node/crates/audit` | `bitmesh-audit` | contracts |
| `node/crates/app` | `bitmesh-app` (library `bitmesh_app`, binary `bitmesh-node`) | all except `ffi` |

`bitmesh-ffi` is added in phase 8. The binary `bitmesh-node` currently does nothing and exits 0.
Tests: `python -m pytest tests/test_repo_rules.py` checks the dependency table (see [operations.md](operations.md)).

## `bitmesh-auth` (phase 2, in progress)
Modules `keys`, `sign`, `envelope`, `standins`; see [security.md](security.md). Dependencies on crates:
`p256`, `sha2`, `hkdf`, `hmac`, `chacha20poly1305`, `x25519-dalek`, `rand`, `ethereum_ssz`, `thiserror`.
The trait for the random source is `rand::Rng` (the name `RngCore` in the blueprint is called `Rng` in rand 0.10).

## `bitmesh-transaction` (phase 2 task 4) [P-17, P-18, P-27]
Pure crate. `build_tx(ks, receiver, amount, nonce, now_ms, pool, rotation_s)` signs a `TxBody` (H3) and, with
`pool = Some((pool_key, pool_id))`, adds H2; with `None` (central mode) H2 is 32 zero bytes and is ignored.
`check_stateless(tx, sender_cert, pool, now_ms, params)` returns the first failing `Reason`, in master 8.3 order:
H3 against the sender certificate (also fails if the body's sender is not the certificate's address) → `BadSignature` (1);
H2, pool mode only → `BadH2` (2); `|timestamp − now| > clock.max_offset_ms` → `StaleTimestamp` (8) (exactly at the limit passes);
sender = receiver → `SameSenderReceiver` (11); amount 0 → `ZeroAmount` (12).
Not done here: H1 (network layer owns session keys), the certificate chain (`auth::certs`), and the stateful
reasons 4, 5, 6, 7, 9 (ledger). `StatelessParams { max_offset_ms, rotation_s, epoch_tolerance }` come from
`clock.max_offset_ms`, `auth.hash_rotation_seconds`, `auth.epoch_tolerance`.
Tests: `cargo test -p bitmesh-transaction` (11 tests in `tests/check.rs`: one per reason, central and pool success, check order).

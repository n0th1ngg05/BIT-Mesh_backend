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

# BIT-Mesh

A hybrid transaction system using a custom blockchain design: centralised while the central server is
reachable, with local decentralised pools during disruption. NTCC research-based project.

**Status:** blueprints locked; **phases 1 and 2 of 11 done** (phase 1: workspaces, configuration and mode switch, all messages in Rust and
Python with shared test vectors, dependency check; phase 2: keys, signatures, certificates, proofs, transaction checks, role election,
tally, ledger and blocks as pure rule crates, with Python verification and phase 2 vectors; see the [phase 1](docs/build-log/phase-01.md)
and [phase 2](docs/build-log/phase-02.md) build logs). Nothing runs as a system yet.
Build from [the master blueprint](docs/blueprints/00-master-blueprint.md) and the phase plans in order.
Proposal-based values are **pending team review** (decision 0002). Performance targets are unmeasured.

## Start here
| Question | Document |
|---|---|
| How does it work? | [Architecture](docs/architecture.md) |
| What does each module do? | [Modules](docs/modules.md) |
| What values are agreed? | [Parameters](docs/parameters.md) |
| What is undecided? | [Open items](docs/open-items.md) |
| Whom do I consult? | [Ownership](docs/ownership.md) |
| How do I change something locked? | [Change process](docs/change-process.md) |
| How do I build it? | [Blueprints](docs/blueprints/) |
| How does each built part work? | [Reference](docs/reference/): [contracts](docs/reference/contracts.md), [config and modes](docs/reference/config-and-modes.md), [node crates](docs/reference/node.md), [operations](docs/reference/operations.md) |
| What has been built so far? | [Build log](docs/build-log/) |
| What fills the undecided items? | [Proposals for team review](docs/proposals/2026-11-30-gap-proposals.md) |
| Why is it built this way? | [Decisions](docs/decisions/), [design](docs/design/) |

## Getting started
Needs Rust (stable), Python 3.11+, and later PostgreSQL 15+ and Node 20+ (details and install notes in
[operations](docs/reference/operations.md)). From this folder:
```bash
export CARGO_TARGET_DIR=$HOME/bitmesh-target                          # keep build output out of OneDrive
uv venv --python 3.11 $HOME/bitmesh-venv                              # once
uv pip install --python $HOME/bitmesh-venv/bin/python -e ".[dev]"     # once
cargo build --workspace
cargo test --workspace                       # 30 tests
python -m pytest tests                       # 191 tests (use the venv's python)
python tools/check_deps.py                   # crate dependency rules
cargo run -p bitmesh-contracts --bin gen_vectors   # only after changing a contract; rewrites the shared vectors
```
Nothing else runs yet: the node binary does nothing and the central server and dashboard do not exist.

## Map
```text
contracts/   shared message definitions and test vectors
config/      baseline.toml (team-agreed), working.toml (pending team review)
docs/        all project documents
node/        Rust pool node (crates/)
central/     Python central server
dashboard/   Python service behind the frontend
relay/       ESP32 + LoRa prototype
```
The dashboard UI lives in `app/frontend`, beside this folder and outside this repository folder.

## Where does my change go?
| Change | Place |
|---|---|
| Pool formation or election | `node/crates/pool` |
| Networking or encoding | `node/crates/network` |
| Whiteboard | `node/crates/whiteboard` |
| Authentication or encryption | `node/crates/auth` |
| Transaction / voting / balances | `node/crates/transaction`, `consensus`, `ledger` |
| Persistence | `node/crates/storage` or `central/records` |
| Reconnection | `node/crates/sync`, `central/sync_intake` |
| Node logging | `node/crates/audit` |
| Central behaviour | `central/` |
| Dashboard data or controls | `dashboard/` |
| A message between components | `contracts/` first |

## Working rules
- Check open items before coding. Never fill one in by assumption.
- Follow the dependency rules in the architecture document.
- All documents go in `docs/`. This project has two READMEs only: this one and the frontend's.
- `.gitkeep` files only keep empty folders in Git; remove one when its folder gets real files.

## Modes
`BITMESH_MODE=production` (default) or `testbench`. Any other value stops startup. The switch and the configuration
merge are implemented (see [config and modes](docs/reference/config-and-modes.md)); the rest of the mode differences
arrive with the phases that need them.

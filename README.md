# BIT-Mesh

A hybrid transaction system using a custom blockchain design: centralised while the central server is
reachable, with local decentralised pools during disruption. NTCC research-based project.

**Status:** blueprints locked; phase 11 (local connectivity on Android) is written, with its pure logic unit-tested and the phone code compiled but never run, see the [phase 11 build log](docs/build-log/phase-11.md); phase 10 (LoRa relay) is built and unit-tested on the host, never run on hardware, see the [phase 10 build log](docs/build-log/phase-10.md); phase 9 (attestation) is built and unit-tested with synthetic chains only, see the [phase 9 build log](docs/build-log/phase-09.md); **phases 1, 2, 3, 4 and 5 of 11 done** (phase 4, the node, is in the [phase 4 build log](docs/build-log/phase-04.md); phase 5, sync and reconciliation, in the [phase 5 build log](docs/build-log/phase-05.md); phase 6 is built but not closed: the dashboard service is in the [phase 6 build log](docs/build-log/phase-06.md) and the frontend in the [frontend build log](docs/build-log/phase-06-frontend.md); the live check with all pieces running is not done; phase 7, evaluation (metrics, scenario runner, nine scenarios, run reports), is built on the backend side and has not been run against a real stack, see the [phase 7 build log](docs/build-log/phase-07.md); its frontend Runs view is not built) (phase 1: workspaces, configuration and mode switch, all messages in Rust and
Python with shared test vectors, dependency check; phase 2: keys, signatures, certificates, proofs, transaction checks, role election,
tally, ledger and blocks as pure rule crates, with Python verification and phase 2 vectors; see the [phase 1](docs/build-log/phase-01.md)
and [phase 2](docs/build-log/phase-02.md) build logs; phase 3 added the central server: PostgreSQL records, enrolment, certificates, normal-mode transactions, WebSocket and read/admin API, see its [build log](docs/build-log/phase-03.md)). The central server runs on its own; nodes and the dashboard do not exist yet.
Build from [the master blueprint](docs/blueprints/00-master-blueprint.md) and the phase plans in order.
Proposal-based values are **pending team review** (decision 0002). Performance targets are unmeasured.

## Start here
| Question | Document |
|---|---|
| How does it work? | [Architecture](docs/architecture.md) |
| What does each module do? | [Modules](docs/modules.md) |
| What values are agreed? | [Parameters](docs/parameters.md) |
| What is undecided? | [Open items](docs/open-items.md) |
| What could go wrong, and what shows it? | [Threat model](docs/threat-model.md) (working draft) |
| How do I build the frontend in another chat? | [Frontend handoff](docs/frontend-handoff.md) |
| Whom do I consult? | [Ownership](docs/ownership.md) |
| How do I change something locked? | [Change process](docs/change-process.md) |
| How do I build it? | [Blueprints](docs/blueprints/) |
| How does each built part work? | [Reference](docs/reference/): [contracts](docs/reference/contracts.md), [config and modes](docs/reference/config-and-modes.md), [node crates](docs/reference/node.md), [installation](docs/reference/installation.md), [operations](docs/reference/operations.md) |
| What has been built so far? | [Build log](docs/build-log/) |
| What fills the undecided items? | [Proposals for team review](docs/proposals/2026-11-30-gap-proposals.md) |
| Why is it built this way? | [Decisions](docs/decisions/), [design](docs/design/) |

## Getting started
Needs Rust (stable), Python 3.11+, PostgreSQL 15+ and later Node 20+ (whole-project install guide, all phases: [installation](docs/reference/installation.md); more in
[operations](docs/reference/operations.md)). From this folder:
```bash
export CARGO_TARGET_DIR=$HOME/bitmesh-target                          # keep build output out of OneDrive
uv venv --python 3.11 $HOME/bitmesh-venv                              # once
uv pip install --python $HOME/bitmesh-venv/bin/python -e ".[dev]"     # once
cargo build --workspace
cargo test --workspace                       # 279 tests
tools/with-postgres.sh python -m pytest      # 596 tests; starts a throwaway PostgreSQL (needs pg_ctl on PATH)
python tools/check_deps.py                   # crate dependency rules
cargo run -p bitmesh-contracts --bin gen_vectors   # only after changing a contract; rewrites the shared vectors
```
Run the central server in testbench mode (needs a PostgreSQL database; see [operations](docs/reference/operations.md)):
```bash
BITMESH_MODE=testbench BITMESH_CENTRAL_DB_URL=postgresql+psycopg://user@host/db BITMESH_CENTRAL_ADMIN_TOKEN=choose-a-token bitmesh-central
curl localhost:8100/health        # then /root-key, /enrol/challenge; /api/* routes need the bearer token
```
The node binary does nothing yet and the dashboard does not exist.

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

## Relay Bluetooth service
The LoRa relay exposes one Bluetooth LE service that carries the same SLIP stream as its USB serial port (details in [docs/reference/relay.md](docs/reference/relay.md)):
service `6f0b0001-b7e5-4c0f-9a3e-2d5c1f7a0001`, RX (phone writes) `6f0b0002-b7e5-4c0f-9a3e-2d5c1f7a0001`, TX (relay notifies) `6f0b0003-b7e5-4c0f-9a3e-2d5c1f7a0001`.

## Working rules
- Check open items before coding. Never fill one in by assumption.
- Follow the dependency rules in the architecture document.
- All documents go in `docs/`. This project has two READMEs only: this one and the frontend's.
- `.gitkeep` files only keep empty folders in Git; remove one when its folder gets real files.

## Modes
`BITMESH_MODE=production` (default) or `testbench`. Any other value stops startup. The switch and the configuration
merge are implemented (see [config and modes](docs/reference/config-and-modes.md)); the rest of the mode differences
arrive with the phases that need them.

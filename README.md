# BIT-Mesh

A hybrid transaction system using a custom blockchain design: centralised while the central server is
reachable, with local decentralised pools during disruption. NTCC research-based project.

**Status:** blueprints locked; no product code yet. Build from [the master blueprint](docs/blueprints/00-master-blueprint.md)
and the phase plans in order. Proposal-based values are **pending team review** (decision 0002). Performance targets are unmeasured.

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
| How does each built part work? | [Reference](docs/reference/) (written as parts are built) |
| What has been built so far? | [Build log](docs/build-log/) |
| What fills the undecided items? | [Proposals for team review](docs/proposals/2026-11-30-gap-proposals.md) |
| Why is it built this way? | [Decisions](docs/decisions/), [design](docs/design/) |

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
`BITMESH_MODE=production` (default) or `testbench`. Any other value must stop startup.
This describes the required behaviour; it is not implemented yet.

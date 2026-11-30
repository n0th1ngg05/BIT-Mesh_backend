# Phase 1 build log: foundations

Plan: `docs/blueprints/01-foundations.md`. Built 2026-11-30 to 2026-12-01. Status: **done**.

## What was built
- Rust workspace (`Cargo.toml`) with 12 crate skeletons and the dependency check `tools/check_deps.py`.
- Python project (`pyproject.toml`, `requirements.lock`) with packages `central`, `dashboard`, `bitmesh_contracts`.
- Configuration loading and the production/testbench switch in Python and Rust (`docs/reference/config-and-modes.md`).
- Every message of master section 6 in Rust and Python, the Snappy-framed envelope, identifiers, enumerations
  (`docs/reference/contracts.md`), and the shared vector file `contracts/test-vectors/phase1.json`.
- `contracts/schema/messages.md`, `telemetry.schema.json` and telemetry samples.

## Commits (oldest first)
| Commit | Task |
|---|---|
| c201c4d | docs: blueprints and documentation rules committed before building |
| ee9ae51 | Task 1: Rust workspace, crate skeletons, dependency check |
| 0b25f89 | Task 2: Python project skeleton |
| e983e4f | Task 3: configuration loading and mode switch |
| 5844582 | Task 4: Rust contracts |
| dc83a1f | Task 5: Python contracts and shared vectors |
| e6fe840 | Task 6: message and telemetry schemas |

## Test results (final run, 2026-12-01)
| Command (from `app/backend`) | Result |
|---|---|
| `cargo build --workspace` | success |
| `cargo test --workspace` | 13 (config, mode) + 15 (contracts) + 2 (vectors) passed |
| `python -m pytest tests` | 191 passed |
| `python tools/check_deps.py` | `check_deps: ok` |

The review-focus cases of the plan are covered: bad `BITMESH_MODE` values, a `working.toml` that repeats a
baseline key, an overrides file in production (ignored, warning), an SSZ list or byte list over its limit
(decoding fails), and a frame with `version` = 2 (rejected with error code 1), in both languages.

## Choices the builder made (not in the blueprint)
- An overrides file that sets a key that exists nowhere is an error (typo protection).
- `decode_frame` also rejects an unknown or reserved `msg_type`, and data larger than the largest valid envelope.
- `Mac6` (6-byte `B6`) is an extra fixed type; contract types derive `serde::Serialize` so the generator can write JSON.
- Telemetry `mode` is the node state of master 8.1; `pool_id` may be `null`; only `tx_decided` has fixed extra fields.
- Vector files hold SSZ and frame bytes written by Rust; Python checks SSZ byte-for-byte and decodes the frames
  (Snappy output is not compared byte for byte).
- pytest's cache is switched off (`-p no:cacheprovider`) so no stray `README.md` appears.
- Working copy of the build: Rust output in `$HOME/bitmesh-target`, Python virtual environment in `$HOME/bitmesh-venv`,
  both outside OneDrive. Rust and PostgreSQL came from conda-forge because the Rust download host was blocked.

## Deviations
None. No master section 3–12 item, message or setting key was changed.

## Process notes
- For the Rust parts of Tasks 3 and 4 the implementation was written in the same step as its tests, so a failing
  run was not observed first. Substitute: deliberate breakages (weakened version check, broken Merkle odd-level rule,
  changed Python `Vote` field type) made the matching tests fail, and were reverted.
- Task 2's commit was made while `cargo` was not on `PATH` in that shell, so three repository-rule tests failed in
  that run; they pass with the toolchain on `PATH` (see `operations.md`), as confirmed right after.

## Known limits
- Crates are empty skeletons apart from `bitmesh-contracts` and the `bitmesh-app` configuration/mode modules.
- Python `decode_frame` decompresses before checking size; network-facing services must cap message size.
- No key, signature or certificate code exists yet (phase 2).

## What the next phase relies on
Phase 2 (`02-core-rules.md`) uses the contract types, `signing_bytes`, identifier helpers, configuration loading and
`tools/check_deps.py` as built here.

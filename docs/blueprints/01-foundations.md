# Phase 1: Foundations Implementation Plan

> **For agentic workers:** use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans, task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** working Rust and Python workspaces, configuration and mode switch, every message from master
section 6 in both languages with shared test vectors, and an enforced dependency check.
**Architecture:** Rust workspace at `backend/`; one Python project at `backend/`; contracts implemented
twice and proven equal by vectors generated from Rust.
**Tech stack:** master section 2.
**Spec:** `00-master-blueprint.md` (sections 2–6, 9, 13). Read it first.

## Global constraints
- Documentation: follow master section 14 after every task (reference documents) and at the end of the
  phase (`docs/build-log/phase-NN.md`, both READMEs, `modules.md`).
- Layout exactly as master section 3; crate names `bitmesh-<folder>`.
- No parameter values in code; values come from `backend/config/*.toml` (master 9).
- Run all commands from `app/backend` unless stated.
- Remove a folder's `.gitkeep` in the same commit that adds its first real file.

## Review focus
- `BITMESH_MODE` set to `Testbench`, `test`, empty string or with spaces: must stop startup with a clear error.
- `working.toml` repeating a baseline key: must stop startup, naming the key.
- Overrides file set in production: ignored, with a warning, never merged.
- An SSZ list longer than its limit: decoding must fail, not truncate.
- A frame with a valid signature but `version` = 2: rejected with error code 1.

---

### Task 1: Rust workspace, crate skeletons and dependency check

**Files:**
- Create: `Cargo.toml` (workspace members: `contracts/rust`, all `node/crates/*`), `rust-toolchain.toml` (stable),
  `.gitignore` (`target/`, `runs/`, `data/`, `__pycache__/`, `.venv/`, `*.db`)
- Create: `contracts/rust/Cargo.toml`, `contracts/rust/src/lib.rs`; for each crate in master section 4:
  `node/crates/<name>/Cargo.toml` and `src/lib.rs` (`app`: `src/main.rs` printing nothing, exit 0)
- Create: `tools/check_deps.py`, `tests/test_repo_rules.py`

**Interfaces:** Produces `python tools/check_deps.py` (exit 0 / 1 with messages) used by every later phase.

- [ ] **Step 1: Write the failing tests** in `tests/test_repo_rules.py`:
  - `test_crate_dependencies_follow_master_section4`: runs `cargo metadata --format-version 1 --no-deps`,
    maps each `bitmesh-*` package to its `bitmesh-*` dependencies, asserts each set ⊆ the allowed set
    (dictionary copied from master section 4 into `tools/check_deps.py` as `ALLOWED`).
  - `test_rule_crates_have_no_io_dependencies`: for `bitmesh-transaction`, `-consensus`, `-ledger`, `-pool`,
    `-whiteboard`, none of `tokio`, `libp2p`, `rusqlite`, `reqwest`, `axum`, `tokio-tungstenite` appear.
  - `test_exactly_two_readmes`: `README.md` files under `app/` (excluding `node_modules`, `target`) are
    exactly `backend/README.md` and `frontend/README.md`.
- [ ] **Step 2:** `pytest tests/test_repo_rules.py -v` → FAIL (no workspace).
- [ ] **Step 3:** Create the workspace and skeletons with the allowed dependencies only (master 4);
  implement `tools/check_deps.py` (`main()` returns non-zero and prints each violation).
- [ ] **Step 4:** `cargo build --workspace` succeeds; `pytest tests/test_repo_rules.py -v` → PASS.
- [ ] **Step 5:** Commit `chore: rust workspace, crate skeletons, dependency check`.

### Task 2: Python project skeleton

**Files:** Create `pyproject.toml` (setuptools; packages `central*`, `dashboard*`, and `bitmesh_contracts`
mapped from `contracts/python/bitmesh_contracts`; entry points from master 3; `requires-python >=3.11`),
`requirements.lock`, `__init__.py` in `central/` and each approved subpackage, same for `dashboard/`,
`contracts/python/bitmesh_contracts/__init__.py`, `tests/conftest.py`.

- [ ] **Step 1:** Write `tests/test_packages.py::test_packages_import` importing `central.processing`,
  `central.sync_intake`, `central.revalidation`, `central.review`, `central.records`, `dashboard.monitoring`,
  `dashboard.controls`, `bitmesh_contracts`.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Create files; `pip install -e .[dev]`.
- [ ] **Step 4:** Run → PASS. **Step 5:** Commit `chore: python project skeleton`.

### Task 3: Configuration and mode switch (Python and Rust)

**Files:**
- Create: `contracts/python/bitmesh_contracts/config.py`, `tests/test_config.py`
- Create: `node/crates/app/src/config.rs`, `node/crates/app/src/mode.rs`, tests in the same files
- Create: `config/testbench.overrides.example.toml` (shortened timings: gathering 0.5 min, probe 10 s,
  settle 5 s, ballot 5 s, stable window 10 s), `tests/fixtures/config/` (small baseline/working/override files)

**Interfaces:**
- Python: `class Mode(Enum): PRODUCTION="production"; TESTBENCH="testbench"`;
  `def read_mode(env: Mapping[str,str]) -> Mode` (raises `ConfigError`);
  `def load_config(config_dir: Path, mode: Mode, overrides: Path | None) -> Config`;
  `Config.get(key: str)` with dotted keys; `Config.overrides_applied: dict`; `Config.to_json() -> str`.
- Rust: `pub enum Mode { Production, Testbench }`; `pub fn read_mode(value: Option<&str>) -> Result<Mode, ConfigError>`;
  `pub fn load_config(dir: &Path, mode: Mode, overrides: Option<&Path>) -> Result<Config, ConfigError>`;
  `Config::get_u64/get_f64/get_bool(&self, key: &str) -> Result<_, ConfigError>`.

- [ ] **Step 1: Write failing tests** (same cases in both languages):
  - unset → production; `"testbench"` → testbench; `"Testbench"`, `""`, `"test"`, `" testbench"` → error.
  - merge: working adds keys; working repeating `roles.validator_percent` → error naming that key.
  - production with overrides path → overrides not applied, warning emitted (Python: `caplog`; Rust: returned warning list).
  - testbench with overrides → overridden value wins; `overrides_applied` lists it.
  - testbench: `get("pool.min_members")` returns `testbench.min_members` unless the overrides set `pool.min_members`.
  - missing key → error naming the key.
- [ ] **Step 2:** Run `pytest tests/test_config.py -v` and `cargo test -p bitmesh-app config` → FAIL.
- [ ] **Step 3:** Implement (Python `tomllib`; Rust `toml`).
- [ ] **Step 4:** Both → PASS. Also load the real `config/` directory in a test and read every key in master 9.2.
- [ ] **Step 5:** Commit `feat: configuration loading and mode switch`.

### Task 4: Contracts in Rust

**Files:** `contracts/rust/src/{lib.rs,types.rs,messages.rs,envelope.rs,codes.rs,ids.rs}`, tests in `contracts/rust/tests/`.

**Interfaces (produces):**
- Types `Address([u8;20])`, `Hash32([u8;32])`, `PublicKeyBytes([u8;33])`, `SignatureBytes([u8;64])`, with
  `Address::to_hex() -> String` (`0x…`) and `Address::from_hex`.
- Every container in master 6.2 as an SSZ-derived struct with the same field names and limits.
- `pub enum MsgType` with codes from master 6.3; `pub struct Envelope`; `EnvelopeUnsigned`.
- `pub fn encode_frame(env: &Envelope) -> Vec<u8>`; `pub fn decode_frame(bytes: &[u8]) -> Result<Envelope, ContractError>`.
- `pub fn signing_bytes(domain: &str, ssz: &[u8]) -> Vec<u8>`.
- `ids`: `address_from_key(&PublicKeyBytes) -> Address`, `tx_id(&TxBody) -> Hash32`,
  `pool_id(members: &[Address]) -> Hash32` (sorts first), `container_hash<T: Encode>(&T) -> Hash32`,
  `merkle_root(leaves: &[Hash32]) -> Option<Hash32>` (None for empty).
- Enumerations from master 6.4 as `#[repr(u8)]` enums with `TryFrom<u8>`.

- [ ] **Step 1: Write failing tests:** round-trip every container (encode→decode equality);
  `decode_frame` rejects bad Snappy, version ≠ 1, oversize list; `pool_id` is order-independent;
  `merkle_root` of 1 leaf = leaf, of 3 leaves = H(H(a‖b) ‖ H(c‖c)); `signing_bytes("tx", b"x") ==
  b"BITMESH/v1/tx\x00x"`; `Address::from_hex("0x" + "ab"*20)` round-trips; invalid hex rejected.
- [ ] **Step 2:** `cargo test -p bitmesh-contracts` → FAIL. **Step 3:** Implement.
- [ ] **Step 4:** → PASS. **Step 5:** Commit `feat: rust contracts`.

### Task 5: Contracts in Python and shared vectors

**Files:**
- Create: `contracts/rust/src/bin/gen_vectors.rs`, `contracts/test-vectors/phase1.json`
- Create: `contracts/python/bitmesh_contracts/{types.py,messages.py,envelope.py,codes.py,ids.py}`,
  `tests/test_contracts.py`, `tests/test_vectors_phase1.py`

**Interfaces:** Python mirrors Task 4 names in snake_case: `encode_frame(env) -> bytes`,
`decode_frame(b) -> Envelope`, `signing_bytes`, `address_from_key`, `tx_id`, `pool_id`, `container_hash`,
`merkle_root`. Containers are `remerkleable` `Container` classes with identical field order and limits.
Snappy framing via `cramjam.snappy.compress`/`decompress` (framed format).

Vector file format: `{"version":1,"cases":[{"name":…,"kind":"container"|"frame"|"id"|"merkle","input":…, "ssz_hex":…, "frame_hex":…, "output_hex":…}]}`.
`gen_vectors` writes at least one case for every container in 6.2, one envelope frame per message type,
the id functions and merkle roots of 1–5 leaves. Inputs are fixed values, never random.

- [ ] **Step 1: Write failing tests:** Python round-trips (same list as Task 4);
  `test_vectors_phase1`: for every case, Python encoding of `input` equals `ssz_hex`, decoding `frame_hex`
  gives the same container, id/merkle outputs equal `output_hex`. Rust test `vectors_are_current`: running
  the generator in memory equals the committed file.
- [ ] **Step 2:** Run both → FAIL. **Step 3:** Implement Python contracts and the generator; run
  `cargo run -p bitmesh-contracts --bin gen_vectors` to write the file.
- [ ] **Step 4:** `pytest tests -v` and `cargo test --workspace` → PASS.
- [ ] **Step 5:** Commit `feat: python contracts and shared phase 1 vectors`.

### Task 6: Schema documents and telemetry schema

**Files:** Create `contracts/schema/messages.md` (section 6 of the master, copied verbatim with a header
"copy of master section 6; master wins if they differ"), `contracts/schema/telemetry.schema.json`
(JSON Schema draft 2020-12 for master 11.3), `contracts/test-vectors/telemetry-samples.json`
(one valid sample per event kind, two invalid samples), `tests/test_telemetry_schema.py`.
Add `jsonschema` to the dev dependencies.

- [ ] **Step 1:** Tests: every valid sample validates; each invalid sample fails; a test asserts
  `messages.md` contains every message name from master 6.3.
- [ ] **Step 2:** Run → FAIL. **Step 3:** Write the files. **Step 4:** Run → PASS.
- [ ] **Step 5:** Update `docs/modules.md` status for `contracts`, `config`, `app` to "phase 1 done";
  commit `docs: message and telemetry schemas`.

**Phase done when:** the phase build log and README updates (master 14.2) are committed, master section 13 holds, and `cargo build --workspace`, `pytest tests`,
`python tools/check_deps.py` all succeed.

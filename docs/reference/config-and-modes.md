# Configuration and modes

Implements master blueprint sections 9 and 12 (mode switch only; the rest of section 12 arrives with the phases
that need it). Code: Python `contracts/python/bitmesh_contracts/config.py`, Rust `node/crates/app/src/{config,mode}.rs`.
Both implementations behave the same; each has its own tests built from the same fixture files in
`tests/fixtures/config/`.

## Files and merge order
1. `config/baseline.toml` – values the team agreed. Never edited except through `change-process.md`.
2. `config/working.toml` – proposal-based values **pending team review** ([P-xx] tags, decision 0002).
   It may not repeat a baseline key; if it does, startup stops with `working.toml repeats baseline key: <key>`.
3. Overrides file named by `BITMESH_OVERRIDES` – testbench only. It may change any key that already exists;
   a key that exists nowhere is an error (`overrides file sets unknown key: <key>`). In production the file is
   **not read**; a warning is logged (Python) / returned in `Config.warnings` (Rust) and nothing is merged.
   A ready-made example with shortened timings is `config/testbench.overrides.example.toml`.

Keys are dotted (`pool.probe_seconds`). Asking for a key that does not exist fails and names the key.

## Mode
`BITMESH_MODE` unset → `production`. The only other accepted value is exactly `testbench`.
Anything else (`Testbench`, `test`, an empty string, a value with spaces) stops startup with an error that names
`BITMESH_MODE`. Python: `read_mode(env)`; Rust: `read_mode(Option<&str>)`.

| Difference implemented so far | production | testbench |
|---|---|---|
| Overrides file | ignored, warning | read and applied; applied keys listed in `overrides_applied` |
| `pool.min_members` | `pool.min_members` from `working.toml` (10) | `testbench.min_members` (3), unless the overrides file sets `pool.min_members` |

## Interfaces
- Python: `Mode`, `read_mode(env)`, `load_config(config_dir, mode, overrides) -> Config`, `Config.get(key)`,
  `Config.overrides_applied`, `Config.warnings`, `Config.to_json()` (mode, all merged values, overrides applied).
- Rust: `Mode`, `read_mode(Option<&str>)`, `load_config(dir, mode, overrides) -> Config`,
  `Config::get_u64/get_f64/get_bool`, `Config.overrides_applied`, `Config.warnings`.
- `ConfigError` in both languages.

## Tests
```bash
python -m pytest tests/test_config.py        # 21 tests
cargo test -p bitmesh-app                    # 13 tests (config + mode)
```
Both load the real `config/` directory and check that every key listed in master section 9.2 exists.

## Settings status
All values in `working.toml` are proposals (P-xx tags in the file) awaiting team review; see
`docs/proposals/2026-11-30-gap-proposals.md`. Environment variables other than `BITMESH_MODE` and
`BITMESH_OVERRIDES` are documented here once the code that reads them exists.

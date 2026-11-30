# Operations

How to install what BIT-Mesh needs, build it and run its checks. Updated after each task; only things
that have been run are listed. Run every command from `app/backend` unless stated.

## Prerequisites (as used for the build; Linux)
| Tool | Version used | Needed for |
|---|---|---|
| Rust (stable, `rust-toolchain.toml`) | 1.100 | node crates and contracts |
| Python | 3.11+ (3.11.18 used) | central, dashboard, contracts, tests |
| PostgreSQL | 15+ (19.0 used) | central server (phase 3) |
| Node.js | 20+ (22 used) | frontend (phase 6) |

The build machine reached `static.rust-lang.org` neither through `rustup` nor directly, so Rust and PostgreSQL
were installed from conda-forge with micromamba into an environment outside the project folder
(`$HOME/bitmesh-env`). Python 3.11 came from `uv venv --python 3.11 $HOME/bitmesh-venv`. Any other way of
getting the same versions works.

## Keep build output out of OneDrive
```bash
export PATH=$HOME/bitmesh-env/bin:$PATH
export CARGO_TARGET_DIR=$HOME/bitmesh-target      # Rust build output
# Python virtual environment lives at $HOME/bitmesh-venv
```

## Build and check (phase 1, task 1)
```bash
cargo build --workspace                       # builds all crate skeletons
python tools/check_deps.py                    # prints "check_deps: ok" or each violation (exit 1)
python -m pytest tests/test_repo_rules.py -p no:cacheprovider
```
`check_deps.py` enforces the crate dependency table of master section 4, the rule that pure crates
(`transaction`, `consensus`, `ledger`, `pool`, `whiteboard`) use no I/O crates, and rule 5
(no bridge between Rust and Python).

## Python environment (phase 1, task 2)
```bash
uv venv --python 3.11 $HOME/bitmesh-venv                       # once
uv pip install --python $HOME/bitmesh-venv/bin/python -e ".[dev]"   # from app/backend
$HOME/bitmesh-venv/bin/python -m pytest tests                  # all Python tests
```
`pyproject.toml` defines one project with packages `central`, `dashboard` and `bitmesh_contracts`
(the last one lives in `contracts/python/bitmesh_contracts`). `requirements.lock` records the exact
versions that were installed (`uv pip freeze`). The entry points `bitmesh-central` and `bitmesh-dashboard`
are declared but their modules arrive in phases 3 and 6.

## PostgreSQL for the central server (phase 3)
The central server and its tests need PostgreSQL 15 or newer (19.0 was used; installed from conda-forge into the build
environment, `initdb`, `pg_ctl` and `psql` on `PATH`). `tools/with-postgres.sh <command>` starts a throwaway local server
(data in `~/bitmesh-pg`, port 5433, socket in `/tmp/bitmesh-pgsock`; override with `BITMESH_PG_DATA`, `BITMESH_PG_PORT`,
`BITMESH_PG_SOCK`), creates the database `bitmesh_test`, sets `BITMESH_TEST_DB_URL=postgresql+psycopg://bitmesh@127.0.0.1:5433/bitmesh_test`,
runs the command and stops the server again:
```bash
tools/with-postgres.sh python -m pytest tests          # the whole Python suite, including tests/central
```
Use your own server instead by setting `BITMESH_TEST_DB_URL` yourself. The local server uses trust authentication and listens
on 127.0.0.1 only; it is for development.

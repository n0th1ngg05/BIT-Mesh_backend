# Installation: everything needed to run BIT-Mesh

What to install, in order, to build and run everything that exists today (phases 1 to 3: Rust workspace, Python
contracts, central server, tests). Written from the environment the project was built and tested in
(Linux x86-64). Anything not run there is marked **not verified**. Day-to-day build commands are in
[operations](operations.md); this page is only about getting a machine ready.

## 1. What you need

| # | Software | Version built and tested with | Why | Needed now? |
|---|---|---|---|---|
| 1 | Linux x86-64 shell (on Windows: WSL2 with Ubuntu) | build VM, Linux | all commands below | yes |
| 2 | C compiler and linker (`gcc`/`g++`, `make`, `cmake`) | gcc 15.3 | Rust links with it (cmake and openssl came with the build environment; whether every one is strictly required was not tested) | yes |
| 3 | Rust (stable, set by `rust-toolchain.toml`) with `cargo` | 1.100.0 | node crates, contracts, vector generators | yes |
| 4 | Python | 3.11.18 (3.11 or newer) | central server, dashboard service, contracts, tests | yes |
| 5 | `uv` (Python package and venv tool) | 0.13.8 | creates the venv, installs packages | yes (or use plain `pip`) |
| 6 | PostgreSQL | 19.0 (15 or newer) | central server records and all `tests/central` tests | yes |
| 7 | Node.js | 22 (20 or newer) | dashboard frontend, phases 6 and 7 | no, not until phase 6 |
| 8 | Android toolchain (Android Studio, SDK, NDK) | not chosen yet | Android app, phase 8 | no |
| 9 | Git | any recent | version control | yes |

The dashboard frontend framework is undecided (OPEN-036), so there are no frontend packages to install yet.

## 2. Install the host software

Two routes. **Route A is the one that was actually used and run.** Route B uses your operating system's own packages and has
**not been verified**.

### Route A: micromamba with conda-forge (no admin rights, no system changes)
```bash
# 1. micromamba: see https://mamba.readthedocs.io/en/latest/installation/micromamba-installation.html
# 2. one environment, kept outside the project folder (and outside OneDrive):
micromamba create -y -p $HOME/bitmesh-env -c conda-forge rust postgresql gcc gxx make cmake openssl
```
This is the package set found in the build environment (rust 1.100.0, postgresql 19.0, gcc 15.3, make, cmake, openssl, libpq).
The exact original command was not recorded, so the line above is rebuilt from what was installed. It provides `cargo`,
`rustc`, `initdb`, `pg_ctl`, `psql` and the compiler. **In every new shell** put it on the path:
```bash
export PATH=$HOME/bitmesh-env/bin:$PATH
```
Then install `uv` (`curl -LsSf https://astral.sh/uv/install.sh | sh`, or `pip install uv`) and Git (`sudo apt install git` on Ubuntu).

### Route B: system packages (not verified)
- Rust: `rustup` from https://rustup.rs (`rust-toolchain.toml` picks the stable channel by itself).
- Ubuntu/Debian: `sudo apt install build-essential cmake pkg-config libssl-dev postgresql postgresql-contrib git python3.11 python3.11-venv`.
  The test helper needs `initdb` and `pg_ctl`; on Debian they live in `/usr/lib/postgresql/<version>/bin` and must be added to `PATH`.
- If the Debian packages start a PostgreSQL service you do not need it: the helper starts its own server on port 5433.

### Windows
Use WSL2 with Ubuntu and follow this page inside it. Native Windows (PowerShell) has **not been tried**: `tools/with-postgres.sh`
is a bash script and the paths in the docs are Linux paths. Keep the project on the Windows side if you like
(`/mnt/c/Users/<you>/OneDrive/...` inside WSL2), but keep build output and virtual environments in your Linux home folder
(section 3), because OneDrive syncing build folders is slow and breaks things.

PostgreSQL's server refuses to run as root, so do not run the tests with `sudo`.

## 3. Folders kept outside the project
Build output and virtual environments are large and change constantly; they must not live in the OneDrive project folder.

| What | Where | Created by |
|---|---|---|
| Rust build output | `$HOME/bitmesh-target` | `export CARGO_TARGET_DIR=$HOME/bitmesh-target` |
| Python virtual environment | `$HOME/bitmesh-venv` | `uv venv` (section 4) |
| conda-forge environment (Route A) | `$HOME/bitmesh-env` | `micromamba create` |
| Throwaway test database | `$HOME/bitmesh-pg` | `tools/with-postgres.sh` |
| Central server data (testbench keys) | `./data` or `BITMESH_DATA_DIR` | the server |

## 4. Python virtual environment
From `app/backend`:
```bash
export PATH=$HOME/bitmesh-env/bin:$PATH          # Route A only
uv venv --python 3.11 $HOME/bitmesh-venv         # once. uv downloads Python 3.11 if it is missing.
uv pip install --python $HOME/bitmesh-venv/bin/python -e ".[dev]"
```
Without `uv`: `python3.11 -m venv $HOME/bitmesh-venv && $HOME/bitmesh-venv/bin/pip install -e ".[dev]"`.

Packages installed from `pyproject.toml` (all versions come from PyPI; the exact set that was tested is `requirements.lock`):

| Group | Packages |
|---|---|
| runtime | fastapi, uvicorn[standard], sqlalchemy (2 or newer), psycopg[binary] (3 or newer), remerkleable, cramjam, cryptography, httpx |
| `dev` extra | pytest, pytest-asyncio, jsonschema |

To reproduce the tested versions exactly: `uv pip install --python $HOME/bitmesh-venv/bin/python -r requirements.lock` and then the
`-e .` line above with `--no-deps`. Installing the project also creates the commands `bitmesh-central` and `bitmesh-dashboard`
in `$HOME/bitmesh-venv/bin` (the dashboard service arrives in phase 6).

## 5. Rust dependencies
Nothing to install by hand: `cargo build --workspace` downloads the crates listed in `Cargo.lock` from crates.io on first use
(internet access to crates.io and `static.crates.io` is needed once). Build output goes to `CARGO_TARGET_DIR`.

## 6. PostgreSQL
Two ways, pick one:
1. **Tests and quick runs, nothing to set up:** `tools/with-postgres.sh <command>` starts a throwaway server in `~/bitmesh-pg` on port 5433
   (127.0.0.1 only, trust authentication, development only), creates the database `bitmesh_test`, sets `BITMESH_TEST_DB_URL`, runs your
   command and stops the server. It needs `initdb` and `pg_ctl` on `PATH` and must not run as root.
2. **Your own server** (for running the central server for longer): create a database and user, then set
   `BITMESH_CENTRAL_DB_URL=postgresql+psycopg://USER:PASSWORD@HOST:5432/DBNAME`. The server creates its tables on start.

## 7. Check the installation
From `app/backend`:
```bash
export PATH=$HOME/bitmesh-env/bin:$PATH CARGO_TARGET_DIR=$HOME/bitmesh-target
cargo --version && python3 --version && pg_ctl --version      # tools found
cargo test --workspace                                         # 139 passed (the first run compiles for several minutes)
tools/with-postgres.sh $HOME/bitmesh-venv/bin/python -m pytest # 442 passed
$HOME/bitmesh-venv/bin/python tools/check_deps.py              # check_deps: ok
```

## 8. Run the central server (testbench)
Environment variables (master 9.3):

| Variable | Needed | Meaning |
|---|---|---|
| `BITMESH_MODE` | yes | `testbench` or `production` |
| `BITMESH_CENTRAL_DB_URL` | yes | SQLAlchemy URL of the PostgreSQL database |
| `BITMESH_CENTRAL_ADMIN_TOKEN` | yes | bearer token for `/api/*` and `/admin/*` |
| `BITMESH_DATA_DIR` | no | key storage folder, default `./data`; production needs `keys/root.pem` there |
| `BITMESH_CONFIG_DIR` | no | default `config/` next to the code |
| `BITMESH_OVERRIDES` | no | overrides file, read in testbench only |

```bash
BITMESH_MODE=testbench \
BITMESH_CENTRAL_DB_URL=postgresql+psycopg://bitmesh@127.0.0.1:5433/mydb \
BITMESH_CENTRAL_ADMIN_TOKEN=choose-a-token \
$HOME/bitmesh-venv/bin/bitmesh-central           # listens on 0.0.0.0:8100
curl localhost:8100/health
```
To try it with the throwaway database, put the variables and the `bitmesh-central` line in a script and run
`tools/with-postgres.sh bash that-script.sh`, with `BITMESH_CENTRAL_DB_URL=$BITMESH_TEST_DB_URL` (the database stops when the script ends).

## 9. Not installable yet
- **Node.js and frontend packages:** phase 6; the framework is undecided (OPEN-036).
- **Android Studio, SDK, NDK, a physical Android phone for hardware attestation:** phases 8 and 9; versions are not chosen.
- **Production keys:** production mode needs a root key file made outside this repository; how it is made is not decided here.

## 10. Troubleshooting
| Symptom | Cause and fix |
|---|---|
| `pg_ctl: command not found` | the PATH line (Route A) or the PostgreSQL `bin` folder is not on `PATH` in this shell |
| tests fail with `BITMESH_TEST_DB_URL is not set` | run them through `tools/with-postgres.sh`; database tests are required, never skipped |
| `initdb: cannot be run as root` | run as a normal user |
| `cargo` cannot download crates | no access to crates.io from this machine; fix the network or proxy first |
| everything slow or odd while building | build output or venv inside OneDrive; move them as in section 3 |

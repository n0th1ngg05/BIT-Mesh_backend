# Installation: everything needed for the whole project (phases 1 to 11)

What to install, in order, to build, run and test every part of BIT-Mesh: the Rust node, the Python central server and
dashboard service, the web dashboard, the Android library, the attestation checks and the ESP32/LoRa relay.
Sources: the master blueprint section 2 (toolchain) and the phase plans 01 to 11.

**How to read the status marks**
- **Verified**: installed and run in the build environment (Linux x86-64) during phases 1 to 3.
- **Specified**: the blueprint names it, but no phase has needed it yet, so nothing here was run. Install steps for these are
  the standard ones from each tool's own documentation and **not verified**; versions are not chosen by the team yet
  (the builder of that phase pins them, master section 2) unless a version is shown.
- Anything marked "proposal" comes from the team proposals (pending team review, decision 0002).

Day-to-day build and run commands are in [operations](operations.md); this page is only about getting a machine ready.

## 1. What each phase needs

| Phase | Needs (beyond the earlier phases) | Status |
|---|---|---|
| 1 Foundations | Rust, Python 3.11 + `uv`, C compiler, Git | verified |
| 2 Core rules | nothing new | verified |
| 3 Central server | PostgreSQL 15+ | verified |
| 4 Node runtime | nothing to install by hand; `cargo` downloads `libp2p`, `tokio`, `rusqlite` (bundled SQLite), `axum`, `tokio-tungstenite`, `reqwest` and the rest | specified |
| 5 Sync and reconciliation | nothing new | specified |
| 6 Dashboard | Node.js 20+ with npm; web packages Vite, React, TypeScript, Vitest (+ Testing Library) from `package.json` (proposal P-36; OPEN-036 still open) | specified |
| 7 Evaluation | nothing new | specified |
| 8 Android node | Android Studio / SDK (API 31+), NDK, JDK, Gradle, Rust Android targets, `cargo-ndk`, `uniffi-bindgen`; an API 31+ emulator and one real phone | specified |
| 9 Attestation | Python packages `pyasn1`, `pyasn1-modules`; Google attestation root certificates (PEM); a real phone, ideally one with StrongBox | specified |
| 10 Relay | ESP-IDF 5.x, ESP32 + SX1262 boards, USB cables, antennas; `tokio-serial` crate (automatic) | specified |
| 11 Local transports | nothing to install; two or more Android phones and a Wi-Fi router for field tests | specified |

## 2. Hardware you will need eventually
| Item | Phase | Notes |
|---|---|---|
| A laptop or desktop able to run the central server, dashboard and simulated nodes (Linux, or Windows with WSL2) | all | 8 to 50 simulated nodes run on one machine |
| Two or more Android phones, Android 12 (API 31) or newer, arm64 | 8, 9, 11 | at least one with hardware keystore; StrongBox is optional (without it keys fall back to TEE and report attestation 1) |
| USB cable and developer mode / USB debugging enabled on the phones | 8, 9, 11 | |
| A Wi-Fi router (internet not required) | 8, 11 | mixed phone and laptop pool tests |
| ESP32 boards with an SX1262 LoRa radio (at least two; the exact board is not chosen: radio pins are set in Kconfig) | 10 | board model is an open choice for the relay builder |
| LoRa antennas for the 865-867 MHz band, USB cables | 10 | check current Indian rules for the band before field use (relay plan) |

## 3. Core host software (phases 1 to 7) 

| # | Software | Version used | Why | Status |
|---|---|---|---|---|
| 1 | Linux x86-64 shell (on Windows: WSL2 with Ubuntu) | Linux | all commands on this page are bash | verified |
| 2 | C compiler and linker (`gcc`/`g++`), `make`, `cmake`, OpenSSL | gcc 15.3 | Rust links with it; `rusqlite` (bundled SQLite) compiles C in phase 4 | verified (compiler); bundled SQLite build not yet run |
| 3 | Rust stable with `cargo`, `rustfmt`, `clippy` | 1.100.0 | node crates, contracts, vector generators | verified |
| 4 | Python | 3.11.18 (3.11 or newer) | central server, dashboard service, contracts, tests | verified |
| 5 | `uv` | 0.13.8 | creates the venv, installs packages (plain `pip` works too) | verified |
| 6 | PostgreSQL | 19.0 (15 or newer) | central server and all `tests/central` tests | verified |
| 7 | Git | any recent | version control | verified |
| 8 | Node.js with npm | 22 (20 or newer) | dashboard frontend, phase 6 | specified (22 was present on the build machine) |

### Route A: micromamba with conda-forge (used for the build; no admin rights)
```bash
# 1. install micromamba: https://mamba.readthedocs.io/en/latest/installation/micromamba-installation.html
# 2. one environment, kept outside the project folder (and outside OneDrive):
micromamba create -y -p $HOME/bitmesh-env -c conda-forge rust postgresql gcc gxx make cmake openssl nodejs
```
`rust`, `postgresql`, `gcc`, `gxx`, `make`, `cmake` and `openssl` is the package set found in the build environment (rust 1.100.0,
postgresql 19.0, gcc 15.3). The original command was not recorded, so this line is rebuilt from what was installed, and
`nodejs` was added for phase 6 (not verified from conda-forge; Node can also come from https://nodejs.org or `nvm`).
**In every new shell:**
```bash
export PATH=$HOME/bitmesh-env/bin:$PATH
```
Then install `uv` (`curl -LsSf https://astral.sh/uv/install.sh | sh`, or `pip install uv`) and Git (`sudo apt install git` on Ubuntu).

### Route B: system packages (not verified)
- Rust: `rustup` from https://rustup.rs (`rust-toolchain.toml` selects stable; `rustup` also gives you `rustup target add` for phase 8).
- Ubuntu/Debian: `sudo apt install build-essential cmake pkg-config libssl-dev postgresql postgresql-contrib git python3.11 python3.11-venv nodejs npm`.
  The test helper needs `initdb` and `pg_ctl`; on Debian they live in `/usr/lib/postgresql/<version>/bin`, add that to `PATH`.
  If the packages start a PostgreSQL service, you do not need it: the helper starts its own server on port 5433.

### Windows
Use WSL2 with Ubuntu and follow this page inside it. Native PowerShell has **not been tried**: `tools/with-postgres.sh` is a bash
script and the docs use Linux paths. You may keep the project on the Windows side (`/mnt/c/Users/<you>/OneDrive/...`), but keep build
output and virtual environments in your Linux home folder (section 4). PostgreSQL's server refuses to run as root: never use `sudo` for tests.
Android Studio and the phones' USB drivers are Windows-side programs; see section 9 for how that fits.

## 4. Folders kept outside the project
Build output and virtual environments are large and change constantly; they must not live in the OneDrive project folder.

| What | Where | Created by |
|---|---|---|
| Rust build output | `$HOME/bitmesh-target` | `export CARGO_TARGET_DIR=$HOME/bitmesh-target` |
| Python virtual environment | `$HOME/bitmesh-venv` | `uv venv` (section 5) |
| conda-forge environment (Route A) | `$HOME/bitmesh-env` | `micromamba create` |
| Throwaway test database | `$HOME/bitmesh-pg` | `tools/with-postgres.sh` |
| Central server data (testbench keys) | `./data` or `BITMESH_DATA_DIR` | the server |
| Run recordings (testbench) | `backend/runs` or `BITMESH_RUN_DIR` | phase 4 onwards |
| Frontend packages | `frontend/node_modules` (git-ignored) | `npm install` (phase 6) |

## 5. Python virtual environment (verified)
From `app/backend`:
```bash
export PATH=$HOME/bitmesh-env/bin:$PATH          # Route A only
uv venv --python 3.11 $HOME/bitmesh-venv         # once. uv downloads Python 3.11 if it is missing.
uv pip install --python $HOME/bitmesh-venv/bin/python -e ".[dev]"
```
Without `uv`: `python3.11 -m venv $HOME/bitmesh-venv && $HOME/bitmesh-venv/bin/pip install -e ".[dev]"`.

| Group | Packages (from `pyproject.toml`) |
|---|---|
| runtime | fastapi, uvicorn[standard], sqlalchemy (2+), psycopg[binary] (3+), remerkleable, cramjam, cryptography, httpx |
| `dev` extra | pytest, pytest-asyncio, jsonschema |
| added in phase 9 (not installed yet) | pyasn1, pyasn1-modules (to read the Android Key Description certificate extension) |

The exact tested versions are in `requirements.lock`. To reproduce them: `uv pip install --python $HOME/bitmesh-venv/bin/python -r requirements.lock`
then `uv pip install --python $HOME/bitmesh-venv/bin/python -e . --no-deps` (this sequence was run and imports cleanly).
Installing the project creates the commands `bitmesh-central` and `bitmesh-dashboard` in the venv's `bin` (the dashboard service arrives in phase 6).

## 6. Rust dependencies (automatic)
`cargo build --workspace` downloads every crate in `Cargo.lock` on first use (needs access to crates.io once). Crates named in the
master blueprint for later phases (`libp2p`, `tokio`, `tracing`, `rusqlite` bundled, `axum`, `tokio-tungstenite`, `reqwest`, `snap`,
`p256`, `x25519-dalek`, `hkdf`, `hmac`, `sha2`, `chacha20poly1305`, `rand`, `serde`, `serde_json`, `toml`, `thiserror`, `anyhow`,
`uniffi`, `tokio-serial`) arrive with the phase that needs them; nothing is installed by hand. The first build takes several minutes.
`tokio-serial` may need the system `libudev` development package on Linux (`sudo apt install libudev-dev`); not verified.

## 7. PostgreSQL (verified)
1. **Tests and quick runs:** `tools/with-postgres.sh <command>` starts a throwaway server in `~/bitmesh-pg` on port 5433 (127.0.0.1 only,
   trust authentication, development only), creates the database `bitmesh_test`, sets `BITMESH_TEST_DB_URL`, runs the command and stops
   the server. It needs `initdb` and `pg_ctl` on `PATH` and must not run as root.
2. **Your own server** (to keep the central server running): create a database and user, then set
   `BITMESH_CENTRAL_DB_URL=postgresql+psycopg://USER:PASSWORD@HOST:5432/DBNAME`. The server creates its tables on start.
Nodes use SQLite through the bundled `rusqlite` crate: no database to install for them.

## 8. Web dashboard (phase 6, specified)
Node.js 20 or newer with npm (section 3). Per the master blueprint (proposal P-36) the frontend is a Vite + React + TypeScript project in
`app/frontend` tested with Vitest; the packages come from `frontend/package.json` and `package-lock.json` once phase 6 creates them:
```bash
cd app/frontend
npm install       # downloads packages into node_modules
npm test          # Vitest
npm run dev       # dev server on port 5173
```
The frontend framework is still listed as open (OPEN-036); if the team changes it, this section changes with it.

## 9. Android toolchain (phase 8, specified, not verified)
Needed to build the Android library `app/android` (decision 0006) and run its instrumented tests. Minimum SDK 31 (Android 12); ABIs `arm64-v8a` (phones)
and `x86_64` (emulator). Versions are not chosen yet; the phase 8 builder pins them.

| What | Notes |
|---|---|
| Android Studio (or the Android command-line tools) | brings the SDK Manager, emulator and adb |
| Android SDK Platform 31 or newer, Platform-Tools (adb), Emulator | install through the SDK Manager |
| Android NDK (side by side) and CMake from the SDK Manager | for the native Rust library |
| JDK | Gradle and the Android build need one; Android Studio ships its own, the version is not chosen by the team |
| Gradle | through the project's Gradle wrapper (`./gradlew`), nothing to install separately |
| Rust Android targets `aarch64-linux-android` and `x86_64-linux-android` | with rustup: `rustup target add aarch64-linux-android x86_64-linux-android`; with Route A the matching conda-forge `rust-std-*` packages would be needed (not verified) |
| `cargo-ndk` | `cargo install cargo-ndk` |
| `uniffi-bindgen` | generates the Kotlin bindings (a cargo-installed tool or a small crate in the workspace; the phase 8 builder decides) |
| An API 31+ `x86_64` emulator image | for the instrumented tests |
| One real phone, Android 12+, USB debugging on | final check of phase 8 (and phases 9 and 11) |

Where to install it: Android Studio is normally a Windows program, while `cargo ndk` builds are easiest inside Linux/WSL2. The simplest
setup is to run the whole phase 8 build (SDK, NDK, Gradle, Rust) on one operating system. Which one is the phase 8 builder's call (not decided or tested).
Environment variables you may need: `ANDROID_HOME` (SDK folder) and `ANDROID_NDK_HOME` (NDK folder).

## 10. Attestation (phase 9, specified)
- Python packages `pyasn1` and `pyasn1-modules` (section 5), added to `pyproject.toml` in phase 9.
- Google hardware attestation root certificates: PEM files kept in `central/processing/attestation_roots/`. Updating them is an operator task
  described in the backend README at phase 9. Google's revocation status list is a file refreshed by the operator.
- Test material: recorded certificate chains from an emulator and a StrongBox phone (stored under `tests/fixtures/attestation/`), made once during phase 9.
- `BITMESH_ATTESTATION_ROOTS` (testbench only) points to emulator test roots; production refuses it.
- Production also needs a real root key and issuer key. On an offline machine: `bitmesh-central keys create-root --out <dir>`, then
  `bitmesh-central keys issue --root <dir> --out <dir>/issued`. Copy `root.pub` and the `issuer-*.pem` / `issuer-*.cert` files into
  `<data_dir>/keys/` on the server (not `root.pem`), and give the `root.pub` content to nodes as `BITMESH_CENTRAL_ROOT_PUB`. Issue a new
  issuer before the old one expires (30 days by default); central does not make one itself without the root key.

## 11. ESP32 + LoRa relay (phase 10, specified, not verified)
| What | Notes |
|---|---|
| ESP-IDF 5.x | Espressif's own installer (`install.sh`, then `. ./export.sh`); brings its own Python environment, `cmake`, `ninja` and the Xtensa/RISC-V toolchain. Firmware language is C. |
| Host-side firmware tests | `idf.py --preview set-target linux && idf.py build` runs the Unity unit tests on your PC (needs the normal `gcc`) |
| ESP32 board with SX1262 radio, USB cable, antenna | exact board is not chosen; the SPI/GPIO pins are set in Kconfig |
| USB-serial driver | on Linux add yourself to the `dialout` group to open `/dev/ttyUSB0`; under WSL2 the USB device must be attached to WSL (for example with `usbipd`), which has not been tried |
| `tokio-serial` | Rust crate, comes with cargo (section 6) |
Radio defaults: 866.0 MHz, SF7, 125 kHz bandwidth, CR 4/5, 14 dBm; keep to the rules for the 865-867 MHz band in India.

## 12. Local transports (phase 11)
No software: the Android library from phase 8 provides Wi-Fi Direct and local-only hotspot support. For testing, phones need the location /
nearby-devices permission granted; field results are written to `docs/design/` and the field checklist.

## 13. Environment variables and ports (master 9.3)
| Variable | Used by | Default |
|---|---|---|
| `BITMESH_MODE` | all | `production`; only `production` or `testbench` are accepted |
| `BITMESH_CONFIG_DIR` | all | `backend/config` |
| `BITMESH_OVERRIDES` | all (testbench) | unset |
| `BITMESH_DATA_DIR` | node, central | `./data` |
| `BITMESH_CENTRAL_DB_URL` | central | required |
| `BITMESH_CENTRAL_ADMIN_TOKEN` | central, dashboard | required |
| `BITMESH_CENTRAL_URL` | node, dashboard | `http://127.0.0.1:8100` |
| `BITMESH_CENTRAL_ROOT_PUB` | node (production) | required in production |
| `BITMESH_DASHBOARD_URL` | node | `http://127.0.0.1:8200` |
| `BITMESH_CONTROL_URL` | dashboard (testbench) | `http://127.0.0.1:8300` |
| `BITMESH_SIM_NODES` | node (testbench) | `testbench.sim_nodes_default` |
| `BITMESH_LISTEN_PORT` | node | 9000 (simulated node i uses 9000 + i) |
| `BITMESH_CONTROL_PORT` | node (testbench) | 8300 |
| `BITMESH_RUN_DIR` | node, dashboard (testbench) | `backend/runs` |
| `BITMESH_NODE_TOKEN`, `BITMESH_VIEWER_TOKEN`, `BITMESH_OPERATOR_TOKEN` | dashboard, node | required |

Ports: central 8100, dashboard service 8200, testbench control 8300, nodes 9000 and up, frontend dev server 5173. Make sure nothing else on the machine uses them.
Only phases 1 to 3 exist today; the rest of the table applies as each phase lands.

## 14. Check the installation today (phases 1 to 3, verified)
From `app/backend`:
```bash
export PATH=$HOME/bitmesh-env/bin:$PATH CARGO_TARGET_DIR=$HOME/bitmesh-target
cargo --version && python3 --version && pg_ctl --version      # tools found
cargo test --workspace                                         # 139 passed (the first run compiles for several minutes)
tools/with-postgres.sh $HOME/bitmesh-venv/bin/python -m pytest # 442 passed
$HOME/bitmesh-venv/bin/python tools/check_deps.py              # check_deps: ok
```
Run the central server (testbench):
```bash
BITMESH_MODE=testbench \
BITMESH_CENTRAL_DB_URL=postgresql+psycopg://bitmesh@127.0.0.1:5433/mydb \
BITMESH_CENTRAL_ADMIN_TOKEN=choose-a-token \
$HOME/bitmesh-venv/bin/bitmesh-central           # listens on 0.0.0.0:8100
curl localhost:8100/health
```
To try it against the throwaway database, put the variables and the `bitmesh-central` line in a script and run
`tools/with-postgres.sh bash that-script.sh` with `BITMESH_CENTRAL_DB_URL=$BITMESH_TEST_DB_URL`.
Production mode additionally needs `BITMESH_DATA_DIR/keys/root.pem`.

## 15. Troubleshooting
| Symptom | Cause and fix |
|---|---|
| `pg_ctl: command not found` | the PATH line (Route A) or the PostgreSQL `bin` folder is not on `PATH` in this shell |
| tests fail with `BITMESH_TEST_DB_URL is not set` | run them through `tools/with-postgres.sh`; database tests are required, never skipped |
| `initdb: cannot be run as root` | run as a normal user |
| `cargo` cannot download crates | no access to crates.io from this machine; fix the network or proxy first |
| everything slow or odd while building | build output or venv inside OneDrive; move them as in section 4 |
| port already in use | another program uses 8100, 8200, 8300, 5173 or 9000+; stop it or change the port variable |

## 16. Keeping this page honest
Each phase's builder updates this page when the phase lands: mark the lines it ran as verified, pin the versions it chose, and correct
anything that turned out wrong. Until then every "specified" line above is the blueprint's plan, not a tested instruction.

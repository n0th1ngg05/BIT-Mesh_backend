# Module Reference

Section numbers refer to the Claude baseline document. IDs are in `open-items.md` (shown without the `OPEN-` prefix).
Crate-to-crate dependencies beyond the rules in `architecture.md` are recorded when module code starts.
The dashboard sections come from the project brief, not from the baseline documents.

## `backend/contracts`
- **Purpose:** Language-neutral message definitions
- **Belongs:** Shapes of messages crossing components
- **Does not belong:** Logic, language-specific code
- **May depend on:** None
- **Decisions:** Fields (arch.), Snappy + SSZ
- **Open items:** 030
- **Consult:** Farhan for communication; otherwise unassigned
- **Status:** phase 1 done (Rust and Python messages, schema documents)

## `backend/contracts/test-vectors`
- **Purpose:** Shared inputs and expected results
- **Belongs:** Cases both languages must pass
- **Does not belong:** Implementation code
- **May depend on:** Contract definitions
- **Decisions:** Rule 6
- **Open items:** 030, 038
- **Consult:** Unassigned
- **Status:** phase 2 done (phase1.json, phase2.json: signatures, certificates, proofs, role sizes, vote certificates, blocks; telemetry samples)

## `backend/config`
- **Purpose:** Settings
- **Belongs:** Agreed baseline; test overrides in a separate file
- **Does not belong:** Secrets, undecided values
- **May depend on:** None
- **Decisions:** parameters.md
- **Open items:** 001, 002
- **Consult:** Unassigned
- **Status:** phase 1 done (loading and mode switch in Python and Rust)

## `backend/node/crates/pool`
- **Purpose:** Mode switching, pool formation, election
- **Belongs:** Outage check, gathering, role election, no rotation
- **Does not belong:** Networking or storage code
- **May depend on:** Interfaces only for network/storage
- **Decisions:** 1.3-1.6, 5.1, 5.2
- **Open items:** 002, 005-010, 057
- **Consult:** Unassigned
- **Status:** done (phase 4 task 6): mode state machine with 33 tests; open readings in OPEN-057

## `backend/node/crates/network`
- **Purpose:** Communication
- **Belongs:** libp2p, QUIC discovery, TCP, RLPx/BIP324, Snappy + SSZ
- **Does not belong:** Transaction or voting rules
- **May depend on:** Contracts
- **Decisions:** 3
- **Open items:** 016, 030, 035, 054, 055, 056
- **Consult:** Farhan
- **Status:** phase 11: `connectivity` and `report_connectivity` (tested); phase 10: relay frame, SLIP, `RelayTransport` and a relay route (synthetic peer) in `Libp2pNetwork`, 11 loopback tests (OPEN-110, 111); libp2p transport done and tested (phase 4 task 3: TCP, optional QUIC/mDNS, request-response, gossip, admission); secure channel done (task 4; requests and replies on separate counter streams since decision 0005); testbench condition layer done (task 5)

## `backend/node/crates/whiteboard`
- **Purpose:** Directory and whiteboard records
- **Belongs:** IP/MAC directory, whiteboard data
- **Built (phase 4, task 7):** `Whiteboard::handle(WbEvent, now) -> Vec<Action>`: primary (tally, sequencing, replication, blocks, beacons, heartbeats, validator replacement), backup (ordered replicas, recount, block ack) and failover. Open items: 058
- **Does not belong:** Independent approval
- **May depend on:** Contracts, interfaces
- **Decisions:** 3.5, 9.3
- **Open items:** 002-004, 011
- **Consult:** Unassigned
- **Status:** not started

## `backend/node/crates/auth`
- **Purpose:** Identity and security
- **Belongs:** Rotating hash, 3-way hashing, HMAC, ChaCha20, nonce, keys, hardware security
- **Does not belong:** Invented key or hash schemes
- **May depend on:** Contracts, interfaces
- **Decisions:** 6, 7, 8.3
- **Open items:** 017-020, 031-034
- **Consult:** Unassigned (hardware aspects: Mizan)
- **Status:** phase 2 done (key store trait and software/test-issuer stand-ins, signatures, envelopes, certificates, proofs H1/H2/H3, pool key grants, channel key schedule); real hardware key store not started

## `backend/node/crates/transaction`
- **Purpose:** Transaction fields and lifecycle
- **Belongs:** Six fields, lifecycle steps
- **Does not belong:** Concrete networking or storage
- **May depend on:** Interfaces only for network/storage
- **Decisions:** 4
- **Open items:** 013, 015, 025, 029
- **Consult:** Prameya
- **Status:** phase 2 done (build, stateless checks)

## `backend/node/crates/consensus`
- **Purpose:** Validator voting
- **Belongs:** Votes, counting, more-than-70% threshold
- **Does not belong:** Concrete networking or storage
- **May depend on:** Interfaces only for network/storage
- **Decisions:** 2.3, 5
- **Open items:** 004, 006, 007, 026
- **Consult:** Unassigned
- **Status:** phase 2 done (role sizes, scoring and ranking, role assignment, stand-by list, tally, vote certificates)

## `backend/node/crates/ledger`
- **Purpose:** Balances and chain
- **Belongs:** Account balances; chain structure when decided
- **Does not belong:** Concrete networking or storage
- **May depend on:** Interfaces only for network/storage
- **Decisions:** 4.1, 9.2
- **Open items:** 012, 014, 015, 025, 028
- **Consult:** Unassigned
- **Status:** phase 2 done (accounts, vote checks, reservations, applying decisions, blocks)

## `backend/node/crates/storage`
- **Purpose:** Storage interface
- **Belongs:** Interface for persistence
- **Does not belong:** A chosen engine before it is decided
- **May depend on:** Contracts
- **Decisions:** 9
- **Open items:** 022
- **Consult:** Unassigned
- **Status:** phase 4 task 1 done: `NodeStore` trait and SQLite store (bundled SQLite, WAL)

## `backend/node/crates/sync`
- **Purpose:** Reintegration
- **Belongs:** Connection check, authenticated WebSocket, full transfer, offline history
- **Does not belong:** Central revalidation
- **May depend on:** Contracts, interfaces
- **Decisions:** 10
- **Open items:** 037, 063, 064
- **Consult:** Unassigned
- **Status:** phase 4 task 2 done: central link (health, WebSocket call), enrolment and balance refresh client; phase 5 task 1 done: batch sizing (`next_batch`), chain upload with resume (`SyncEngine::run_primary`), device history chunks (`build_history`), history upload; the central side is `central/sync_intake`

## `backend/node/crates/audit`
- **Purpose:** Node event logging
- **Belongs:** The agreed logged events
- **Does not belong:** Network interruption/reconnection logging
- **May depend on:** Contracts, interfaces
- **Decisions:** Audit log
- **Built (phase 4, task 8):** `AuditLog::record`, `audit_kind_for` (telemetry kind to master 6.4 audit kind, none for network interruptions [P-41]), `TelemetryEvent`/`EventBody` (the 14 kinds of master 11.3), `TelemetrySink`, `HttpTelemetrySink` (1 s batches of at most 500, queue of 10,000 drops oldest), `NullSink`. Open items: 059
- **Open items:** 041
- **Consult:** Unassigned
- **Status:** not started

## `backend/node/crates/app`
- **Purpose:** Runnable node
- **Belongs:** Startup, mode, wiring crates
- **Does not belong:** Business rules
- **May depend on:** All node crates
- **Decisions:** Rule 2, modes
- **Open items:** 039, 040, 060, 061, 062
- **Consult:** Unassigned
- **Status:** phase 8 task 1 done: `platform.rs` (platform-neutral runtime API, `config::load_config_from_contents`; unit tests only); phase 1 done for configuration and mode switch; phase 2 added the phase 2 vector generator; phase 4 task 9 added the node runtime (pool formation, key grant, transactions, failover) with 10 passing integration tests; phase 4 task 10 added the testbench launcher and control API with an end-to-end test (real central, ten nodes, outage, approved transaction); phase 5 task 1 added node reintegration (`roles/sync.rs`); phase 5 task 5 added the end-to-end reintegration tests (`tests/e2e_reintegration.rs`, 3 tests) and the `BalanceRefreshFailed` fix

## `backend/central/processing`
- **Purpose:** Normal-mode transactions
- **Belongs:** Central transaction handling
- **Does not belong:** An assumed flow
- **May depend on:** Contracts
- **Decisions:** 1.1
- **Open items:** 027-029
- **Consult:** Unassigned
- **Status:** phase 3 done: server, WebSocket, enrolment, certificates, normal-mode transactions; settlement of pool results not started (phase 5); phase 9 built: Android Key Attestation verifier (`attestation.py`, synthetic chains only), `/health` attestation fields, offline root key CLI (`records/keys.py`); no real device chain or Google root was available (OPEN-105, 106)

## `backend/central/sync_intake`
- **Purpose:** Receiving pool data
- **Belongs:** Authenticated WebSocket, intake
- **Does not belong:** Node code
- **May depend on:** Contracts
- **Decisions:** 10.1, 10.3
- **Open items:** 030, 037, 065, 066, 067
- **Consult:** Unassigned
- **Status:** phase 5 task 2 done: `SyncIntake` (`intake.py`, `verify.py`) verifies and stores uploaded pool chains, SyncAck/SyncComplete/DeviceHistory handlers on the WebSocket; replay is task 3

## `backend/central/revalidation`
- **Purpose:** Later validation
- **Belongs:** One-by-one validation as nodes connect
- **Does not belong:** Node code
- **May depend on:** Contracts, central records
- **Decisions:** 4.5
- **Open items:** 014, 015, 068
- **Consult:** Unassigned
- **Status:** phase 5 task 3 done: `replay_pool` (master 8.5 replay, flags, holds, lock release); open items 068

## `backend/central/review`
- **Purpose:** Conflict review
- **Belongs:** Flag, re-confirm, cross-check, hold, manual review
- **Does not belong:** Automatic reversal
- **May depend on:** Contracts, central records
- **Decisions:** 11
- **Open items:** 015, 069
- **Consult:** Unassigned
- **Status:** phase 5 task 4 done: `open_review`, `decide` (approve/reject/hold) and the decision route; open items 069

## `backend/central/records`
- **Purpose:** Central records
- **Belongs:** All transaction records, audit intake
- **Does not belong:** A chosen engine before it is decided
- **May depend on:** Contracts
- **Decisions:** 7.5, audit
- **Open items:** 022
- **Consult:** Unassigned
- **Status:** phase 3 done: eight tables, repository, key manager, read and admin API; tests need PostgreSQL (tools/with-postgres.sh)

## `backend/dashboard/monitoring`
- **Purpose:** Dashboard views (service)
- **Belongs:** Pools, nodes, elections, votes, sync, audit
- **Does not belong:** Editing balances, votes, records
- **May depend on:** Contracts
- **Decisions:** Rules 3-4
- **Open items:** 036, 040, 041, 073, 093, 094, 095, 096
- **Consult:** Unassigned
- **Status:** phase 6 task 5 done (`live.py`, `build_from_env`, `main`); phase 6 task 2 done: telemetry intake (`intake.py`), `LiveState` (`state.py`) and the read routes (`routes.py`); phase 6 task 3 done: `CentralClient`, `/api/audit`, `/api/reviews`, `/api/central/status`, review decisions (`controls/reviews.py`); phase 7 task 1 done: run metrics (`metrics.py`)

## `backend/dashboard/controls`
- **Purpose:** System and simulation controls
- **Belongs:** Central connectivity, status; simulation in testbench only
- **Does not belong:** Simulation in production; editing records
- **May depend on:** Contracts
- **Decisions:** Rule 4, modes
- **Open items:** 036, 038, 040, 072, 074, 075, 097, 098, 099
- **Consult:** Unassigned
- **Status:** phase 7 task 4 backend done: run list and run reports (`runs.py`, `GET /api/testbench/runs`), frontend Runs view not built; phase 7 task 3 done: the nine scenario files (`scenarios/*.json`); phase 7 task 2 done: scenario schema and runner (`scenarios/schema.json`, `scenarios/runner.py`, `bitmesh-dashboard run-scenario`); phase 6 tasks 1 and 4 done (testbench conditions, launcher forwarding, credit, run recording: `testbench.py`, `runs.py`); task 1:: bearer tokens and roles (`auth.py`), service skeleton and `/api/status` (`dashboard/app.py`), production gate for `/api/testbench/*`

## `backend/relay`
- **Purpose:** ESP32 + LoRa prototype relay
- **Belongs:** Relaying and range extension
- **Does not belong:** Ledger or consensus logic
- **May depend on:** Contracts, if needed
- **Decisions:** 8.1
- **Open items:** 021, 035, 108, 112
- **Consult:** Mizan
- **Status:** phase 10: firmware and host-side logic built and unit-tested on the host; not built for a board, never run on hardware; see `docs/reference/relay.md`

## `frontend/pools-nodes`
- **Purpose:** Active pools and connected nodes
- **Belongs:** Screens for this section
- **Does not belong:** Direct access to node or central; mobile-app screens
- **May depend on:** Dashboard service only
- **Decisions:** Project brief (dashboard), rule 3
- **Open items:** 036, 040
- **Consult:** Unassigned
- **Status:** built (phase 6 task 7), component tests pass, rendered from documents captured from the running service (sample telemetry only); not yet run with central, launcher and nodes

## `frontend/elections-voting`
- **Purpose:** Elections, roles, voting results
- **Belongs:** Screens for this section
- **Does not belong:** Direct access to node or central; mobile-app screens
- **May depend on:** Dashboard service only
- **Decisions:** Project brief (dashboard), rule 3
- **Open items:** 036, 040
- **Consult:** Unassigned
- **Status:** built (phase 6 task 7), component tests pass, rendered from documents captured from the running service (sample telemetry only); not yet run with central, launcher and nodes

## `frontend/transactions-sync`
- **Purpose:** Approvals, rejections, synchronisation
- **Belongs:** Screens for this section
- **Does not belong:** Direct access to node or central; mobile-app screens
- **May depend on:** Dashboard service only
- **Decisions:** Project brief (dashboard), rule 3
- **Open items:** 036, 040
- **Consult:** Unassigned
- **Status:** built (phase 6 task 7), component tests pass, rendered from documents captured from the running service (sample telemetry only); not yet run with central, launcher and nodes

## `frontend/security-audit`
- **Purpose:** Suspicious activity and audit logs
- **Belongs:** Screens for this section
- **Does not belong:** Direct access to node or central; mobile-app screens
- **May depend on:** Dashboard service only
- **Decisions:** Project brief (dashboard), rule 3
- **Open items:** 036, 040
- **Consult:** Unassigned
- **Status:** built (phase 6 task 7), component tests pass, rendered from documents captured from the running service (sample telemetry only); not yet run with central, launcher and nodes

## `frontend/system-status`
- **Purpose:** Central connectivity and system status
- **Belongs:** Screens for this section
- **Does not belong:** Direct access to node or central; mobile-app screens
- **May depend on:** Dashboard service only
- **Decisions:** Project brief (dashboard), rule 3
- **Open items:** 036, 040, 100, 101
- **Consult:** Unassigned
- **Status:** built (phase 6 task 7), component tests pass, rendered from documents captured from the running service (sample telemetry only); not yet run with central, launcher and nodes. Runs view (`Runs.tsx`, plan 07 task 4) built with hand-written fixtures; **not checked with real report data**

## `frontend/simulation`
- **Purpose:** Test-mode parameter and condition controls
- **Belongs:** Screens for this section
- **Does not belong:** Direct access to node or central; mobile-app screens
- **May depend on:** Dashboard service only
- **Decisions:** Project brief (dashboard), rule 3
- **Open items:** 036, 040, 038
- **Consult:** Unassigned
- **Status:** built (phase 6 task 8), component tests pass; routes and bodies checked against the service's models by review; not yet run with the launcher

## `backend/contracts/rust and contracts/python`
- **Purpose:** Rust crate and Python package implementing the contracts
- **Belongs:** Encoding, IDs, verification helpers (Python)
- **Does not belong:** Business rules
- **May depend on:** None (Python: standard libraries)
- **Decisions:** Master blueprint 5–7 (decision 0002)
- **Open items:** 030
- **Consult:** Unassigned
- **Status:** phase 1 done (messages); phase 2 added Python verification (`crypto.py`)

## `backend/contracts/schema`
- **Purpose:** Field-by-field message and telemetry schemas
- **Belongs:** Copies of master section 6 and telemetry JSON Schema
- **Does not belong:** Code
- **May depend on:** None
- **Decisions:** Master blueprint 6, 11.3 (decision 0002)
- **Open items:** 030
- **Consult:** Unassigned
- **Status:** not started

## `backend/tools and backend/tests`
- **Purpose:** Repository checks and Python tests
- **Belongs:** Dependency check, tests for central, dashboard, contracts
- **Does not belong:** Product code
- **May depend on:** Everything (tests only)
- **Decisions:** Master blueprint 0, 13 (decision 0002)
- **Open items:** —
- **Consult:** Unassigned
- **Status:** not started

## `backend/node/crates/ffi`
- **Purpose:** Android bindings (phase 8)
- **Belongs:** UniFFI exports and callback adapters
- **Does not belong:** Business rules
- **May depend on:** app, auth, contracts
- **Decisions:** Master blueprint 4 (decision 0002)
- **Open items:** 023, 103
- **Consult:** Unassigned
- **Status:** phase 8 task 2 done: UniFFI crate (`KeyStoreAdapter`, `BatteryAdapter`, `TelemetryAdapter`, `BitmeshNode`, records, `FfiError`), 9 Rust tests with fake callbacks; Kotlin bindings not generated yet (task 3); not run on a JVM

## `app/android` (moved from `backend/node/android`, decision 0006)
- **Purpose:** Android library module (phase 8, 11)
- **Belongs:** Keystore provider, node service, BLE relay link, local network manager
- **Does not belong:** User-facing app screens
- **May depend on:** ffi (generated bindings)
- **Decisions:** Master blueprint 3 (decision 0002), decision 0006
- **Open items:** 019-021, 023, 104, 109
- **Consult:** Mizan (hardware aspects)
- **Status:** phase 8 tasks 3 to 5 written (Gradle module, `build-native.sh`, `KeyStoreProvider`, `BatteryProvider`, `TelemetryPoster`, `NodeService`, `BitmeshClient`, instrumented tests); never compiled or run (no Android toolchain here); see `docs/reference/android.md`; phase 9 and 10 additions (`EnrolmentPolicy`, `RelayBle`) compile with `kotlinc` and their pure parts have JVM tests

## `backend/relay/firmware`
- **Purpose:** ESP32 + SX1262 firmware in C (phase 10)
- **Belongs:** Framing, fragmentation, forwarding, host links
- **Does not belong:** Ledger or consensus logic
- **May depend on:** Relay frame vectors
- **Decisions:** Phase 10 plan (decision 0002)
- **Open items:** 035, 108, 109
- **Consult:** Mizan
- **Status:** phase 10: frame codec (23 host tests), forwarding (18 host tests), radio, serial, BLE and main written; the ESP-IDF files are syntax-checked against stubs only

## `frontend/shared`
- **Purpose:** Frontend shell (phase 6)
- **Belongs:** API client, live connection, auth, layout, mode banner
- **Does not belong:** Section-specific screens
- **May depend on:** Dashboard service only
- **Decisions:** Master blueprint 11.4 (decision 0002)
- **Open items:** 036, 080, 081, 083, 084
- **Consult:** Unassigned
- **Status:** built (phase 6 task 6): API client, token screen, live store, layout, mode banner, routing, REST hook, live status; tests pass

# Phase 3: Central Server Implementation Plan

> **For agentic workers:** use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans, task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** a running central server: keys and certificates, enrolment, normal-mode transactions over an
authenticated WebSocket, records in PostgreSQL, read and admin APIs.
**Architecture:** FastAPI app in `central/app.py` wiring the approved subpackages; SQLAlchemy Core on
PostgreSQL; contracts and verification from `bitmesh_contracts`.
**Spec:** `00-master-blueprint.md` sections 6, 7.4, 8.5, 9, 10.2, 11.2, 11.6, 12.

## Global constraints
- Documentation: follow master section 14 after every task (reference documents) and at the end of the
  phase (`docs/build-log/phase-NN.md`, both READMEs, `modules.md`).
- Tests needing PostgreSQL use `BITMESH_TEST_DB_URL`; each test gets a fresh schema. These tests are
  required, not optional: document the local PostgreSQL setup in the backend README.
- All database writes for one request happen in one database transaction.
- Production refuses: `/root-key`, `/admin/*`, attestation 0. Response: HTTP 403 / `ErrorMsg{5 not_testbench}`.

## Review focus
- Two central transactions from the same account arriving at the same moment: exactly one succeeds
  (row lock), the other gets `bad_nonce`.
- Transaction from a pool-locked account: `pool_locked`, balances unchanged [N-01].
- Enrolment reusing an expired or already-used challenge: rejected.
- WebSocket client sending a valid envelope signed by a revoked device: connection closed with code 2.
- Issuer key past `valid_until`: a new issuer key is created before signing; old certificates still verify.

---

### Task 1: Records schema and repositories

**Files:** `central/records/{schema.py,repo.py}`, `tests/central/test_records.py`, `tests/central/conftest.py` (DB fixture).

**Interfaces:** `schema.metadata` with the tables of master 10.2; `class Records` with
`get_account(conn, address) -> Account | None`, `lock_account(conn, address) -> Account` (`SELECT … FOR UPDATE`),
`upsert_account`, `insert_transaction`, `insert_device`, `get_device`, `revoke_device`, `list_revoked(conn) -> list[bytes]`,
`insert_audit`, `list_*` for read APIs (paged: `limit`, `before`).

- [ ] **Step 1:** Failing tests: create schema; insert/read each table; `lock_account` blocks a second
  connection until commit (use two connections and a timeout).
- [ ] **Steps 2–4:** fail → implement → pass. **Step 5:** Commit `feat(central): records schema and repository`.

### Task 2: Keys and certificate issuance

**Files:** `central/records/keys.py`, `central/processing/certificates.py`, tests.

**Interfaces:** `KeyManager(data_dir, records, mode, config)` with `root_public() -> bytes`,
`current_issuer(now_ms) -> (IssuerCertificate, private_key)` (creates a new issuer when none valid;
validity `certs.issuer_valid_days`); production loads the root from `data_dir/keys/root.pem` and fails
startup if absent; testbench generates it on first run.
`issue_device_cert(...)`, `issue_balance_cert(conn, address, now_ms) -> (BalanceCertificate, IssuerCertificate)`
(includes `in_pool`, and the revocation list).

- [ ] **Step 1:** Failing tests: issued certificates verify with `bitmesh_contracts.crypto` (and with
  Rust via a vector exported to `contracts/test-vectors/central-certs.json`, checked by a Rust test);
  issuer rollover; production without root file fails.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(central): keys and certificates`.

### Task 3: Enrolment

**Files:** `central/processing/enrolment.py`, tests.

**Interfaces:** `issue_challenge(now_ms) -> (bytes, int)`; `enrol(conn, req: EnrolRequest, now_ms) -> EnrolResponse`.
Attestation policy: testbench accepts 0 (evidence ignored); attestation ≥ 1 calls
`verify_attestation(req)` which raises `NotBuilt("attestation")` until phase 9. Creates account with balance 0.
Re-enrolling an existing address returns the existing account's fresh certificates.

- [ ] **Step 1:** Failing tests: testbench enrolment returns verifiable certs; reused or expired challenge
  rejected; production with attestation 0 rejected (`not_testbench`); attestation 1 → `not_built`.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(central): enrolment`.

### Task 4: HTTP and WebSocket server

**Files:** `central/app.py`, `central/processing/ws.py`, tests `tests/central/test_ws.py`.

**Interfaces:** `create_app(config, mode, records, keys) -> FastAPI`; `main()` reads env (master 9.3) and runs
uvicorn on 8100. `/health`, `/root-key` (testbench), `/enrol/challenge`, `/ws`.
WebSocket: binary frames only; each frame decoded with `decode_frame`; envelope signature verified against
the sender's device certificate (or, for `EnrolRequest`, against `signing_key` in the request); dispatch by
type to handlers registered in a dict; unknown type → `ErrorMsg{1}`.

- [ ] **Step 1:** Failing tests with `httpx`/`starlette.testclient`: health; root-key 403 in production;
  bad frame → error; wrong signature → close; enrolment over WS works end to end.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(central): http and websocket server`.

### Task 5: Central-mode transactions and balance certificates

**Files:** `central/processing/transactions.py`, tests.

**Interfaces:** `handle_central_tx(conn, submit: CentralTxSubmit, now_ms) -> CentralTxReceipt`;
`handle_balance_request(conn, req, now_ms) -> BalanceCertResponse`.
Order: h3 + device certificate; sender not pool-locked; receiver known; nonce = last + 1; balance ≥ amount;
amount > 0; sender ≠ receiver. Apply with both accounts locked in address order (prevents deadlock);
store transaction `source=central, status=settled`; audit.

- [ ] **Step 1:** Failing tests: success moves funds and returns a balance certificate with the new nonce;
  each reason code path; concurrent double submit (two threads) → one success, one `bad_nonce`; pool-locked → `pool_locked`.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(central): normal-mode transactions`.

### Task 6: Read and admin API

**Files:** `central/records/api.py`, tests.

**Interfaces:** routes of master 11.6, bearer `BITMESH_CENTRAL_ADMIN_TOKEN`; `POST /admin/credit` testbench only
(creates an audit entry `credit`); `/api/reviews` returns an empty list until phase 5 adds reviews.

- [ ] **Step 1:** Failing tests: missing/wrong token 401; credit 403 in production; credit then account read.
- [ ] **Steps 2–4.** **Step 5:** Update `modules.md`; commit `feat(central): read and admin api`.

**Phase done when:** the phase build log and README updates (master 14.2) are committed, master 13 holds and `BITMESH_MODE=testbench bitmesh-central` starts against a local
PostgreSQL and serves all routes above.

# Phase 5: Sync and Reconciliation Implementation Plan

> **For agentic workers:** use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans, task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** a pool returns to central mode: the primary uploads the pool chain in resumable batches, devices
upload their histories, the central server verifies, replays and settles, flags conflicts into reviews with
holds, and releases pool locks.
**Architecture:** node side in `bitmesh-sync` driven by the runtime; central side in `central/sync_intake`,
`central/revalidation`, `central/review`.
**Spec:** `00-master-blueprint.md` sections 6 (SyncBatch, SyncAck, SyncComplete, DeviceHistory), 8.1
(REINTEGRATING), 8.5, 10.2; proposals P-37, N-01, N-02, P-15.

## Global constraints
- Documentation: follow master section 14 after every task (reference documents) and at the end of the
  phase (`docs/build-log/phase-NN.md`, both READMEs, `modules.md`).
- Intake is idempotent: re-sending any batch changes nothing.
- Replay order is block height then decision seq; central balances never go negative.
- Every review state change is audited with operator and time.

## Review focus
- Connection dropped after the central server stored a batch but before the node got the ack: resend is accepted as duplicate, ack returned.
- Same account and nonce approved in two different pools: the later-synced one is flagged (cross-pool double spend, P-15).
- B spends money received in A; A is rejected: B is flagged too, B's receiver gets a hold, nobody goes negative.
- Device history containing a transaction the pool chain never had (e.g. its pool's primary never reconnected): stored as flagged, not applied.
- Sync not finished at the 10-minute mark: continues, logs a `sync_event` audit and a telemetry warning.

---

### Task 1: Node sync engine

**Files:** `node/crates/sync/src/{engine.rs,history.rs}`, runtime hook in `node/crates/app/src/runtime.rs`, tests.

**Interfaces:** `SyncEngine::new(store, link, params{batch_decisions})`; `async fn run_primary(pool_info) -> Result<()>`
(sends `SyncBatch` from the first unacked height, up to `batch_decisions` decisions per batch, with that range's
audit records; waits for `SyncAck`; resumes after reconnect; finally `SyncComplete`);
`async fn upload_history() -> Result<()>` (`DeviceHistory` of `my_txs` and their decisions);
then `refresh_balance`; when the certificate shows `in_pool = false` the runtime feeds `BalanceCertInPoolFalse`.
Non-primary whiteboard backups also run `run_primary` if the primary is absent after
`sync.stable_window_seconds` (they hold the same chain); the central server dedups.

- [ ] **Step 1:** Failing tests against a stub central: batches sized correctly; resume after a dropped
  connection; backups take over upload when the primary is gone; history uploaded once.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(sync): pool chain upload and device history`.

### Task 2: Central sync intake

**Files:** `central/sync_intake/{intake.py,verify.py}`, tests.

**Interfaces:** `handle_sync_batch(conn, batch, now_ms) -> SyncAck`; `handle_sync_complete(conn, msg) -> None`
(schedules replay); `handle_device_history(conn, hist)`.
Verify: every member is enrolled and was not revoked before `formed_ms`; more than
`election.agreement_percent`% of members signed a `RoleBallot` for `SHA-256(SSZ(roles))`; role changes are
signed by the primary or backup acting at the time and applied in `seq` order; block signatures, height
continuity, Merkle roots; each decision's vote certificate against the validator set in force at its `seq`
(approvals from `role_sizes` for the member count). Store decisions as `transactions(source=pool, status=pending)`
and audit records into `audit`.

- [ ] **Step 1:** Failing tests with vectors produced by a Rust test helper (`gen_vectors` adds
  `sync-batches.json`: a valid chain, a broken Merkle root, a forged vote): valid stored; invalid rejected
  with `ErrorMsg{6 conflict}`; duplicates idempotent.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(central): sync intake`.

### Task 3: Replay and settlement

**Files:** `central/revalidation/replay.py`, tests.

**Interfaces:** `replay_pool(conn, pool_id, now_ms) -> ReplayReport` implementing master 8.5 and N-02:
for each pending decision in order — rejected decisions: mark `rejected`; approved decisions: check nonce
continuity per account (against central `last_nonce`), balance, `ledger.offline_cap` per session, known accounts;
pass → apply, `settled`; fail → `flagged`, open review, create hold on the receiver for the amount if the
receiver already spent it within the pool (dependants are flagged when their own replay fails).
Finally clear `pool_locked_pool_id` for members and mark the pool completed.

- [ ] **Step 1:** Failing tests: happy path settles all; cross-pool duplicate nonce flagged; dependent chain
  flagged; balances never negative (property test with random sequences, seeded); pool lock cleared.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(central): replay and settlement`.

### Task 4: Reviews

**Files:** `central/review/{queue.py,actions.py}`, extend `central/records/api.py`, tests.

**Interfaces:** `open_review(conn, tx_id, reason)`; `decide(conn, review_id, action: "approve"|"reject"|"hold", operator, notes)`:
approve → apply if balances allow (else error `insufficient`), release hold; reject → release hold, no transfer;
hold → keep. API: `GET /api/reviews`, `POST /api/reviews/{id}/decision`. The re-confirmation with both
users (11.1) is represented by `notes` and the `operator`; contacting users happens outside the system.

- [ ] **Step 1:** Failing tests for each action and for deciding an already-closed review (409).
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(central): review queue`.

### Task 5: End-to-end reintegration

**Files:** `node/crates/app/tests/e2e_reintegration.rs` (feature `e2e`), `tests/e2e/test_reintegration.py` (drives launcher control API + conditions).

- [ ] **Step 1: Failing e2e tests:** outage → pool → 20 transactions → central restored → pool returns to
  CENTRAL within the configured window, all settled, locks cleared; cross-pool double spend using two
  partitions as two pools → one flagged review; interrupted sync resumes.
- [ ] **Steps 2–4.** **Step 5:** Update `modules.md`; commit `test: end-to-end reintegration`.

**Phase done when:** the phase build log and README updates (master 14.2) are committed, master 13 holds and both e2e suites pass.

# Phase 3 build log: central server

Plan: `docs/blueprints/03-central-server.md`. Built 2026-12-01. Status: **done, waiting for Humza's go-ahead for phase 4**.

## What was built
- PostgreSQL records: eight tables, a repository, the key manager (root and issuer keys, rollover), certificate issuance
  (`central/records`, `central/processing/certificates.py`).
- Enrolment with single-use challenges (`central/processing/enrolment.py`).
- HTTP and WebSocket server (`central/app.py`, `central/processing/ws.py`): `/health`, `/root-key`, `/enrol/challenge`, `/ws`.
- Normal-mode transactions and balance certificates (`central/processing/transactions.py`).
- Read and admin API with bearer token and testbench-only credit (`central/records/api.py`).
- Reference: `docs/reference/central.md`; PostgreSQL helper and instructions in `operations.md`.

## Commits (oldest first)
| Commit | Task |
|---|---|
| a56df5b | Task 1: records schema and repository (+ `tools/with-postgres.sh`) |
| 0fe138f | Task 2: keys and certificates (+ `central-certs.json` checked by a Rust test) |
| 55b506d | Task 3: enrolment |
| 103f228 | Task 4: HTTP and WebSocket server |
| d008812 | Task 5: normal-mode transactions |
| 3b6c7f5 | Task 6: read and admin API |

## Test results (final run, 2026-12-01)
| Command (from `app/backend`) | Result |
|---|---|
| `tools/with-postgres.sh python -m pytest` | 442 passed |
| `cargo test --workspace` | 139 passed, 0 failed |
| `python tools/check_deps.py` | `check_deps: ok` |

Definition of done run by hand: `BITMESH_MODE=testbench bitmesh-central` against a local PostgreSQL started; `/health`,
`/root-key`, `/enrol/challenge` answered, `/api/audit` answered `[]` with the token and 401 without it.

Review-focus cases, each with a passing test: concurrent double submit gives exactly one success and one `bad_nonce`
(`test_concurrent_double_submit_exactly_one_succeeds`); opposite transfers do not deadlock; a pool-locked sender gets
reason 10 and balances stay; reused, expired and unknown challenges are refused (`test_enrolment.py`); a revoked device on
the WebSocket is answered `ErrorMsg{2}` and closed; issuer rollover keeps old leaves valid (`test_certificates.py`).

## Rulings the builder made (the blueprint is silent or ambiguous; Humza and the team should review)
1. **Database tests are required.** They need PostgreSQL; `tools/with-postgres.sh` starts a throwaway server and sets
   `BITMESH_TEST_DB_URL`. A missing URL fails the tests rather than skipping them.
2. Enrolment challenges are kept in memory (the master has no table for them), so a central restart invalidates open challenges.
3. Services are classes (`KeyManager`, `EnrolmentService`, `TransactionService`) holding their records and keys; `KeyManager`
   also takes the engine. The plan's free functions would have needed these as parameters on every call.
4. **OPEN-048:** reply envelopes are signed with the current issuer key; the master names no server signing key.
5. **OPEN-049:** "closed with code 2" is sent as `ErrorMsg{2}` then WebSocket close code 4002 (code 2 is not a legal close code).
6. **OPEN-050:** `timestamp_ms` is not checked centrally; rejected submissions are not stored; a device may request only its own balance certificate.
7. **OPEN-051:** review decisions record the operator's choice only and are final (409 afterwards); no funds move until phase 5.
8. `/admin/credit` requires an existing account (404 otherwise) rather than creating one.
9. The revoked list in a balance certificate holds at most 1024 addresses (the contract's limit): the first 1024 by address.
   Cursors on `created_ms` and `formed_ms` can skip rows that share a millisecond.
10. Messages with a bad frame, a stale `sent_ms` or no handler get `ErrorMsg{1}` and the connection stays open.

## Honest notes
- Task 4's WebSocket tests were written together with the implementation in the same step, so there was no separate RED run for them; Tasks 1–3, 5 and 6 each had a failing run first.
- No whole-branch review by a separate reviewer has been run yet.
- Hardware attestation is still `not_built` (phase 9); production refuses simulated attestation.

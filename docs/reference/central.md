# Central server (`backend/central`)

Python (FastAPI, SQLAlchemy Core, PostgreSQL). Built in phase 3 from `docs/blueprints/03-central.md`.
Implements master 8.5, 10.2, 11.2, 11.6. Working answers used: [P-27] central transactions, [P-28] certificates,
[P-37], [N-01] pool lock, [N-02] clearing the pool lock after sync. Depends on OPEN-027, OPEN-028, OPEN-029.

## Database (`central/records`)
`schema.py` defines the eight tables of master 10.2; `repo.py` has the `Records` repository. Every `Records` method
takes an open SQLAlchemy connection, so a request does all its writes in one database transaction:
`with engine.begin() as conn: ...`.

| Table | Columns (types) |
|---|---|
| `accounts` | `address` bytea PK, `balance` numeric(20,0) ≥ 0, `last_nonce` numeric(20,0), `pool_locked_pool_id` bytea NULL |
| `devices` | `address` PK, `signing_key`, `encryption_key`, `attestation` smallint, `issued_ms`, `expires_ms`, `revoked` |
| `transactions` | `tx_id` PK, `source` central/pool, `pool_id`, `height`, `seq`, `status` settled/flagged/held/rejected, `bytes`, `created_ms` |
| `pools` | `pool_id` PK, `formed_ms`, `members` (JSON list of hex addresses), `last_height`, `completed_ms` NULL |
| `reviews` | `id` serial PK, `tx_id`, `reason`, `state` open/approved/rejected/held, `notes`, `created_ms`, `decided_by`, `decided_ms` |
| `holds` | `id` serial PK, `address`, `amount` numeric(20,0), `tx_id`, `active` |
| `audit` | `id` serial PK, `pool_id` NULL, `kind`, `time_ms`, `subject` NULL, `detail` JSON |
| `keys` | `key_id` PK, `kind` root/issuer, `public_key`, `private_key_path`, `valid_until_ms` |

Balances use `numeric(20,0)` because contract amounts are unsigned 64-bit and do not fit a signed `bigint`.

`Records` methods: `get_account`, `lock_account` (`SELECT … FOR UPDATE`; raises `KeyError` if unknown), `upsert_account`,
`insert_device`, `upsert_device`, `ensure_account`, `get_device`, `revoke_device`, `list_revoked`, `insert_transaction`,
`get_transaction`, `list_transactions`, `insert_audit`, `list_audit`, `list_pools`, `list_reviews`, `insert_key`,
`get_key`, `list_keys`. Lists are newest first with `limit` and a `before` cursor: `created_ms` for transactions
(rows sharing one millisecond at a page edge can be skipped), `id` for audit and reviews, `formed_ms` for pools.

## Tests
Tests that use PostgreSQL read `BITMESH_TEST_DB_URL` and give every test its own schema (`tests/central/conftest.py`).
They are required: without the variable they fail, they do not skip. Run them through the helper (see `operations.md`):
```bash
tools/with-postgres.sh python -m pytest tests/central
```

## Offline root key workflow (phase 9 task 4)
- `bitmesh-central keys create-root --out <dir>` (offline machine): writes `<dir>/root.pem` (mode 0600, never overwritten) and `<dir>/root.pub`
  (66 hex characters), prints the public key. `root.pub` is what nodes get as `BITMESH_CENTRAL_ROOT_PUB`.
- `bitmesh-central keys issue --root <dir> [--out <dir>] [--valid-days N]`: writes `issuer-<id>.pem` and `.cert` (default out `./issued`, default
  validity `certs.issuer_valid_days`). Copy those two files and `root.pub` into `<data_dir>/keys/` on the server; `root.pem` never leaves the offline machine.
- Exit codes: 0 done, 1 refused (message on stderr), 2 bad usage. Python: `create_root`, `issue_issuer`, `keys_cli` in `central/records/keys.py`.

## Keys and certificates (`central/records/keys.py`, `central/processing/certificates.py`) [P-19, P-28]
- `KeyManager(data_dir, records, mode, config, engine)`: files in `<data_dir>/keys/`: `root.pem`, and per issuer
  `issuer-<id>.pem` (private key, mode 0600) and `issuer-<id>.cert` (SSZ of its `IssuerCertificate`). Every key is also a row in
  `keys` (path relative to `data_dir`). Testbench creates `root.pem` on first run; production never creates one: it needs `root.pem` **or** `root.pub` (hex of the 33-byte root public key) and
  otherwise **fails startup** (`KeyManagerError`). With only `root.pub` the server holds no root private key: it records the issuer files copied
  into `keys/` (`issuer-*.cert` signed by that root, with the matching `.pem`; others are logged and skipped) and uses them; if none is valid it
  raises an error that says to run `keys issue` offline. The extra `engine` argument (not in the plan's signature) is how the manager reads
  and writes the `keys` table.
- `current_issuer(now_ms)`: the valid issuer with the latest end; if none is valid it creates one (`valid_from = now`,
  `valid_until = now + certs.issuer_valid_days`), signs it with the root (domain `issuer-cert`) and records it. Old issuers
  stay in the table, so `issuer_cert_for(key_id)` can still return them. A leaf certificate issued under an old issuer keeps
  verifying (phase 2 ruling, see `security.md`, OPEN-045).
- `issue_device_cert(keys, config, signing_key, encryption_key, attestation, now_ms) -> (DeviceCertificate, IssuerCertificate)`:
  valid for `certs.device_valid_days`.
- `issue_balance_cert(keys, records, conn, address, now_ms) -> (BalanceCertificate, IssuerCertificate)`: current balance, last
  nonce, `in_pool` (account is pool-locked) and the revocation list; `KeyError` for an unknown account. The contract holds at
  most 1024 revoked addresses; with more, the certificate carries the first 1024 by address (known limit).
- Tests: `tests/central/test_certificates.py`. The vector `contracts/test-vectors/central-certs.json` holds certificates from
  this code (issuer, rollover, device, revoked, balance) and is verified by Python (`crypto.py`) and by Rust
  (`cargo test -p bitmesh-app --test central_certs`). Regenerate with `tools/with-postgres.sh python tools/gen_central_certs.py`;
  signatures are randomised, so both tests check validity, not bytes.

## Enrolment (`central/processing/enrolment.py`, `errors.py`) [P-19, P-28, P-37; OPEN-028, OPEN-029]
`EnrolmentService(keys, records, config, mode)` (the plan names two functions; a class holds the open challenges):
- `issue_challenge(now_ms) -> (challenge, expires_ms)`: 32 random bytes, valid 5 minutes (`CHALLENGE_TTL_MS`, master 11.2),
  single use, kept in memory only (a restart invalidates them; the device asks again). Expired challenges are dropped when a new one is issued.
- `enrol(conn, request, now_ms) -> EnrolResponse`, in this order:
  1. the challenge must be one the server issued, still unused and not expired (valid up to and including `expires_ms`), else `unauthorised` ("bad_challenge"); it is used up even if a later check fails;
  2. attestation must be 0, 1 or 2 and both keys valid compressed P-256 points, else `malformed`;
  3. attestation 0 in production → `not_testbench`; attestation 1 or 2 (either mode) → the `evidence` field is checked by `AttestationVerifier.verify` (`central/processing/attestation.py`): SSZ `AttestationEvidence` with two DER chains (signing key, encryption key; leaf first) to a pinned Google root, Key Description extension OID 1.3.6.1.4.1.11129.2.1.17, challenge equal to the issued one, purposes SIGN / AGREE_KEY, EC P-256, certificate keys equal to the enrolled keys, claimed level equal to the proven level (security level 1 TEE / 2 StrongBox), no revoked serial; bad SSZ or unreadable certificate → `malformed`, anything else → `unauthorised` ("attestation_failed: …"); attestation 0 carries empty evidence;
  4. a revoked device → `unauthorised` ("revoked device");
  5. creates the account with balance 0 and nonce 0 if new (opening balances are OPEN-028; testbench uses `/admin/credit`), stores or refreshes the device row, issues fresh device and balance certificates, writes audit kind `enrolled`.
  Re-enrolling an address keeps its balance and nonce and returns new certificates. The address is derived from the signing key, so an address can't be claimed with another key.
- Errors are `CentralError(code, detail)` with the master 6.4 codes (`Malformed`, `Unauthorised`, `NotBuilt`, `NotTestbench`). The caller commits or rolls back the transaction: raise before commit means nothing is written.
- The `EnrolRequest` envelope signature (proof the device holds the signing key) is checked by the WebSocket layer (task 4), not here.
- Tests: `tests/central/test_enrolment.py`, `tests/test_crypto_keys.py`.

## HTTP and WebSocket server (`central/app.py`, `central/processing/ws.py`)

Built and tested (`tests/central/test_ws.py`, 14 tests, TestClient with a fixed clock).

- `create_app(config, mode, records, keys, engine, admin_token=None, clock=now_ms, handlers=None)`; `main()` (`bitmesh-central`) reads `BITMESH_MODE`, `BITMESH_CONFIG_DIR`, `BITMESH_OVERRIDES`, `BITMESH_DATA_DIR` (default `./data`), `BITMESH_CENTRAL_DB_URL` and `BITMESH_CENTRAL_ADMIN_TOKEN` (the last two required), creates the tables and serves on `0.0.0.0:8100`.
- `GET /health` → `{"ok":true,"time_ms","attestation":{"roots":n,"revocation_age_s":s|null}}` (pinned root count and age of the revocation file; `roots: 0` means hardware enrolment is refused until the operator pins roots in `central/processing/attestation_roots/`; `BITMESH_ATTESTATION_ROOTS` replaces that folder in testbench only and production refuses to start when it is set; `BITMESH_ATTESTATION_STATUS` names the revocation list file). `GET /root-key` (testbench only; production 403 `{"code":5,"detail":"not_testbench"}`). `GET /enrol/challenge` → `{"challenge":"0x…","expires_ms"}`. `WS /ws`: binary frames only (a text frame closes with 1003).
- Per frame: decode (bad frame → `ErrorMsg{1}`, connection stays open); `sent_ms` further than `clock.max_offset_ms` from the server clock → `ErrorMsg{1}`; `EnrolRequest` is verified against the `signing_key` inside the request (sender must be that key's address); every other type against the stored, unrevoked, unexpired device certificate. Unknown/revoked/expired device or bad signature → `ErrorMsg{2}` then close 4002 (OPEN-049). A known type with no handler → `ErrorMsg{1}`. One database transaction per message.
- Replies are envelopes signed with the current issuer key (OPEN-048).
- Handlers live in a dict keyed by `MsgType`; only `EnrolRequest` is registered so far (transactions arrive in task 5).

## Normal-mode transactions (`central/processing/transactions.py`)

Built and tested (`tests/central/test_transactions.py`, 13 tests, plus one WebSocket end-to-end test). `TransactionService(keys, records, config)` (a class, like `EnrolmentService`) has:

- `handle_central_tx(conn, submit, now_ms) -> CentralTxReceipt`. The sender's device must be known, unrevoked and unexpired and have an account (else `unauthorised`). Receipt reasons, first failure wins: 1 h3 does not verify against the device's signing key; 9 receiver unknown; 10 sender pool-locked; 4 nonce is not last_nonce + 1; 6 balance below amount; 12 amount zero; 11 sender is receiver. Both account rows are locked `FOR UPDATE` in address order, so a concurrent double submit gives one success and one `bad_nonce`, and opposite transfers do not deadlock. On success the sender's balance and nonce and the receiver's balance change, a `transactions` row is stored (source `central`, status `settled`) and an audit row of kind `central_tx` is written. Every receipt carries a fresh balance certificate for the sender, also after a rejection (balances unchanged). The `h2` field is not checked centrally (it is a pool proof).
- `handle_balance_request(conn, requester, request, now_ms) -> BalanceCertResponse`: own address only (else `unauthorised`); unknown account is `malformed`. Decisions not in the master are in OPEN-050.
- WebSocket types 29 (`BalanceCertRequest`) and 31 (`CentralTxSubmit`) are registered and answered with 30 and 32.

## Read and admin API (`central/records/api.py`)

Built and tested (`tests/central/test_api.py`, 6 tests). All routes need `Authorization: Bearer <BITMESH_CENTRAL_ADMIN_TOKEN>` (missing or wrong → 401).

| Route | Answer |
|---|---|
| `GET /api/accounts/{address}` | `{address, balance, last_nonce, pool_locked_pool_id}`; 404 unknown, 422 if the address is not `0x` + 40 hex digits |
| `GET /api/transactions`, `/api/pools`, `/api/reviews`, `/api/audit` | newest first, `limit` 1–200 (default 50), `before` cursor (`created_ms` for transactions, `formed_ms` for pools, `id` for reviews and audit); bytes and addresses are `0x` hex |
| `POST /api/reviews/{id}/decision` `{action: approve|reject|hold (or approved|rejected|held), notes, operator}` | runs `central.review.actions.decide` (below) and writes an audit row `review_decision`; 404 unknown, 409 already decided, 422 when an approval cannot be applied (insufficient balance, unknown account) |
| `POST /admin/credit` `{address, amount}` | testbench only (production 403 `{"code":5}`); adds `amount` (1 … 2^64−1) to an existing account (404 if unknown), audit kind `credit`; returns the new balance |

`/api/pools` and `/api/reviews` are filled by the sync intake and the replay (phase 5). Known limit: the cursors on `created_ms` and `formed_ms` can skip rows that share a millisecond.

## Sync intake (`central/sync_intake`, phase 5 task 2) [OPEN-065, OPEN-066, OPEN-067]

`SyncIntake(records, config, mode, replay=None)` is wired into the WebSocket (`SyncBatch → SyncAck`, `SyncComplete → ErrorMsg{0}`, `DeviceHistory → ErrorMsg{0}`); only a member of the pool may upload for it (otherwise `ErrorMsg{2}`). A batch is verified completely before anything is written (a refused batch changes nothing), and a refusal is `ErrorMsg{6 conflict}` with the reason in `detail`:

- members: the pool id is the hash of the member list; every member is enrolled (a member that is revoked *now* is accepted and audited, because no revocation time is stored: OPEN-066);
- ballots: more than `election.agreement_percent` % of the members signed a `RoleBallot` envelope for `SHA-256(SSZ(roles))`;
- role changes: signed by the primary or a backup in force, in strictly rising `seq`, each naming a validator or primary that is in force;
- blocks: height continuity from `from_height` (a gap is refused), `prev_hash`, Merkle root, block signature by the primary in force (`crypto.verify_block`); a block central already holds must have the same hash;
- decisions: vote certificate (`crypto.verify_vote_certificate`) against the validator set in force; approvals from `role_sizes(member count)`; decision `seq` rises along the chain.

What it stores (all in the caller's database transaction): `pools` row (`last_height`), members' `accounts.pool_locked_pool_id` set at the first batch, each decision as `transactions(source=pool, status=pending, height, seq)` (decision 0004), the pool's audit records (deduplicated), and one audit row of kind `sync_block` per block with its height and hash (central has no block table: OPEN-066). A resend changes nothing. `SyncComplete` needs `final_height` to equal the stored last height, writes an audit row and calls `replay(conn, pool_id, now_ms)` if one is set (task 3). `DeviceHistory` is compared with the stored chain and recorded in the audit as `history_matches` or `history_unmatched`; it never adds transactions (OPEN-067).

Shown by `pytest tests/central/test_sync_intake.py` (14 tests: the three Rust-made vectors in `contracts/test-vectors/sync-batches.json` — valid chain stored, broken Merkle root and forged vote refused with nothing stored — plus resend, resume, gap, unenrolled member, too few ballots, wrong pool id, outsider role change, SyncComplete, history) and `tests/central/test_ws.py::test_a_pool_member_uploads_a_chain_over_the_websocket_and_a_stranger_is_refused`.

## Replay and settlement (`central/revalidation/replay.py`, phase 5 task 3) [OPEN-068]

`replay_pool(conn, pool_id, now_ms, config, records=None) -> ReplayReport` runs at `SyncComplete` (the app wires it into `SyncIntake`) inside the same database transaction. The plan's signature has no `config`; the offline cap needs it. Pending decisions of the pool are taken by block height then `seq`:

1. the pool rejected it → `rejected`, nothing moves;
2. approved → applied to the central balances if both accounts exist, sender ≠ receiver, amount > 0, nonce = central `last_nonce` + 1, the sender's spendable balance (balance minus active holds) covers it, and the sender's spending in this pool session stays within `ledger.offline_cap` → `settled`;
3. otherwise `flagged`, a `reviews` row opens (`reason` in words), an audit row `tx_flagged` is written. Dependants fail the same checks in turn (the same sender's next nonce, spending of money that never arrived). If the receiver sent an approved decision later in the pool, the amount is put on hold at the receiver after the replay (`holds`); holds lower the spendable balance for central transactions (`TransactionService`) and later replays.

At the end the members' `pool_locked_pool_id` is cleared (N-02) and `pools.completed_ms` is set. A second call for a completed pool does nothing; `SyncComplete` is idempotent. Balances cannot go negative (checked before every transfer, and the database refuses it).

Shown by `pytest tests/central/test_replay.py` (39 tests): happy path, rejected decision, nonce used elsewhere (cross-pool duplicate), dependants, insufficient balance and unknown account, offline cap, hold placement and its effect on spendable balance, replay twice, the Rust-made vector pool through intake + `SyncComplete`, and 30 seeded random pools (no negative balance, total money conserved, every decision ends `settled`/`flagged`/`rejected`, one open review per flagged transaction, nonces continue without a gap, locks cleared).

## Review queue (`central/review`, phase 5 task 4) [OPEN-069]

`open_review(conn, tx_id, reason, now_ms, records=None) -> id` opens a review (the replay calls it for every flagged transaction). `decide(conn, review_id, action, operator, notes, now_ms, records=None)` takes `approve | reject | hold` (the API also accepts `approved | rejected | held`):

| Action | Effect |
|---|---|
| `approve` | applies the transfer to central balances if the sender's spendable balance (balance minus holds) covers it, sender `last_nonce` = max(current, nonce); transaction `settled`; holds of that transaction released. If the balance is short: `Insufficient` (API 422), nothing changes and the review stays open |
| `reject` | transaction `rejected`, holds released, no transfer |
| `hold` | transaction `held`, holds stay; the review state `held` is closed |

A review that is not `open` raises `ReviewClosed` (API 409); an unknown id `ReviewMissing` (404). The re-confirmation with both users (master 11.1) is outside the system: `operator` and `notes` stand for it. Every decision writes an audit row `review_decision` with the operator, the action, the notes and the time. Shown by `pytest tests/central/test_review.py` (11 tests: each action, insufficient, closed review for every action, unknown review, bad action, approval without a transaction, and the HTTP route end to end) and `tests/central/test_api.py`.

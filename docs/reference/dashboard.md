# Dashboard service (phase 6, tasks 1 to 5)

Python FastAPI service in `backend/dashboard/`, port 8200. The frontend (`frontend/`) talks only to this service. It never writes balances, votes or transactions.

## Skeleton and auth (task 1)
- `dashboard.app.create_app(config, mode, central_client, state, run_store, tokens=...)` returns the FastAPI app. `tokens` is an addition to the plan signature [OPEN-072].
  It uses `state.counts() -> (nodes, pools)`, `central_client.reachable() -> bool | None` and `run_store.active() -> bool`.
- Tokens (`dashboard.controls.auth.Tokens`, from `BITMESH_VIEWER_TOKEN`, `BITMESH_OPERATOR_TOKEN`, `BITMESH_NODE_TOKEN`): all set and all different. Header `Authorization: Bearer <token>`.
  `require("viewer")` accepts viewer and operator tokens, `require("operator")` only the operator token, `require("node")` only the node token. Otherwise 401 `{"code": 2, "detail": ...}`.
- `GET /api/status` (viewer) -> `{mode, nodes, pools, central_reachable, run_active}`.
- Production: every `/api/testbench/*` path answers 403 `{"code": 5, "detail": "not_testbench"}` for a valid operator token (401 without one). The real testbench routes are registered only in testbench mode, so an unknown testbench path there is 404.
- `main()` still exits with a message: the service is wired to the live pieces in task 5.

Tests: `tests/dashboard/test_auth.py` (12; no database needed).

## Telemetry intake and live state (task 2)
`POST /api/telemetry` (node token only): a JSON array of events matching `contracts/schema/telemetry.schema.json`. The whole batch is checked first; invalid JSON, a non-array, or one bad event gives 422 (the detail names the position of the bad event) and nothing is stored. Success: `{"accepted": n}`.
`dashboard.monitoring.state.LiveState` (`apply(event)`, `subscribe(listener)`, `counts()`, `nodes()`, `pools()`, `pool(id)`, `elections()`, `transactions(limit)`, `sync()`, `suspicious()`) keeps the views below. Nothing is persisted here (run recording is task 4).
A node whose last event reached the dashboard 10 s or more ago is `"unreachable"`; the transaction list keeps the last 5,000 [OPEN-073].

### Read routes (viewer or operator token) and their JSON shapes [OPEN-082]
All times are milliseconds since the epoch; addresses and ids are `0x` hex strings as the nodes send them.
- `GET /api/nodes` -> list of `{node, mode, roles[], pool_id|null, central_reachable, peers, battery_pct, bytes_sent, bytes_received, last_event_ms, last_seen_ms, status}`; `status` is `online`, `unreachable` or `left` (after `node_left`). `last_seen_ms` is when the dashboard last heard from the node.
- `GET /api/pools` (newest first) and `GET /api/pools/{id}` (404 when unknown) -> `{pool_id, formed_ms, active, size, members[], primary|null, backups[], validators[], relayers[], last_height|null}`. Members and roles come from the nodes' latest reports; a pool with no members left is kept with `active: false`.
- `GET /api/elections` (newest first) -> list of `{pool_id, time_ms, validators, relayers, reported_by}`; equal results for one pool are merged and `reported_by` counts the nodes that reported them.
- `GET /api/transactions?limit=100` (0 to 5000, newest first) -> list of `{tx_id, approved|null, reason|null, latency_ms|null, yes|null, no|null, decided_ms|null, pool_id|null, decided_by[], votes[{node, approve, time_ms}]}`. A transaction seen only through votes has `approved: null`.
- `GET /api/sync` -> `{pools: [{pool_id, last_height|null, last_block_decisions|null, acked_height|null, nodes: [{node, acked_height, time_ms}]}], interruptions: [{node, kind: "network_interruption"|"network_restored", time_ms}]}` (interruptions newest first).
- `GET /api/suspicious` -> list of `{node, detail, time_ms, pool_id|null}` (newest first). **Not in master 11.4**: added so that suspicious node events have a place [OPEN-073].
- `/api/audit`, `/api/reviews`, `/api/central/status` come from the central proxy (task 3).
Tests: `tests/dashboard/test_state.py` (11), `tests/dashboard/test_intake.py` (9).

## Central proxy and review actions (task 3)
`dashboard.monitoring.central_client.CentralClient(base_url, admin_token)`: `status()`, `audit(limit, before)`, `reviews(limit, before)`, `decide_review(id, action, notes, operator)`, `credit(address, amount)`, `reachable()`. Timeout 2 s. `CentralUnavailable` (no answer) and `CentralError(status, detail)` (central refused) are raised; `status()` never raises. The client keeps the time of the last answer and whether the last call got one.
- `GET /api/audit`, `GET /api/reviews` (viewer or operator; `limit` 1 to 200, `before`): central's list, unchanged (`docs/reference/central.md` has its shape).
- `GET /api/central/status` -> `{reachable: bool|null, last_success_ms, checked_ms, central_time_ms, error, attestation}` (`attestation` is central's `/health` field passed through, `null` when unreachable); it asks `/health` each time and answers 200 even when central is down (`reachable: false`, `last_success_ms` = the last time central answered).
- `POST /api/reviews/{id}/decision` (operator token) body `{action, notes?, operator?}` (`approve|reject|hold`, also `approved|rejected|held`) is forwarded to central, which does the action. The operator name defaults to `operator` [OPEN-074]. Central's refusal comes back with its own status and reason (`409 {"detail": "review already decided"}`, 422 insufficient balance, 404 unknown review).
- Central not answering: lists and decisions give `503 {"detail": "central unreachable"}`. Error bodies of proxied routes are `{"detail": ...}`; auth errors keep `{"code", "detail"}`.
- `GET /api/status` shows `central_reachable` from the client (`null` until the first call).
Tests: `tests/dashboard/test_central_proxy.py` (11, against a stub central).

## Testbench controls and run recording (task 4) [OPEN-075]
All routes below exist only in testbench mode (production: 403 `not_testbench`). Operator token unless noted.
- `GET /api/testbench/conditions` (operator or node token) -> the conditions JSON of master 11.5: `{central_reachable: {"*"|"<index>": bool}, delay_ms, jitter_ms, loss_pct (0-100), partitions: [[index]], battery: {"<index>": 0-100}, offline_nodes: [index]}`. Default `{central_reachable: {"*": true}, 0, 0, 0, [], {}, []}`.
- `PUT /api/testbench/conditions` replaces the whole document (missing parts take the defaults). Invalid or unknown keys: 422, nothing changes. Returns the stored conditions.
- `POST /api/testbench/transactions {from, to, amount}`, `/load {tps, seconds}`, `/attack {kind: replay|tamper_h2|forge_h3|wrong_epoch, from, to}` are checked and forwarded to the launcher control API at `BITMESH_CONTROL_URL` (default `http://127.0.0.1:8300`, 30 s timeout); its answer and refusals (as `{"detail": ...}`) come back; no launcher: 503 `{"detail": "launcher unreachable"}`.
- `POST /api/testbench/credit {address, amount}` -> central `/admin/credit` (central's answer; 503 when central is down).
- `POST /api/testbench/runs {"action": "start"|"stop", "label"?}` -> run record `{id, label, mode, started_ms, stopped_ms}`; 409 when a run is already active (start) or none is (stop). `GET /api/testbench/runs/{id}` -> the record plus `active`, `events` (lines in events.jsonl) and `conditions_recorded` (lines in conditions.jsonl); 404 when unknown.
- Run folder `BITMESH_RUN_DIR/<UTC timestamp>[-<label>]/`: `run.json`, `config.json` (mode, values, overrides applied, warnings), `conditions.jsonl` (`{time_ms, conditions}`: the starting conditions, then each accepted change), `events.jsonl` (every telemetry event while the run is active), `launcher.json` (copied from the newest launcher folder when there is one).
- A run with no `stopped_ms` is open. After a restart `RunStore` reopens the newest open run, `restore(state)` feeds its events back into `LiveState` (nothing is written twice) and the last recorded conditions are active again.
Tests: `tests/dashboard/test_testbench.py` (39).

## Live push and start-up (task 5) [OPEN-083]
- `WS /api/live?token=<viewer or operator token>` (other tokens, including the node token, are refused at the handshake). On connect it sends one `{"type": "snapshot", "section", "data"}` message for each section in this order: `status, nodes, pools, elections, transactions, sync, suspicious`. A document is exactly what the matching REST route returns (`status` = `GET /api/status`; `transactions` = the newest 100).
- Then, every 250 ms at most, `{"type": "diff", "section", "data"}` for each section whose document changed since the last message sent to that client. **A diff carries the whole new document of its section; the client replaces its copy, it does not merge.** Events that arrive within one interval produce one diff per changed section. A silent node turns `unreachable` in a diff without any event. Nothing is sent when nothing changed.
- Central data (`/api/audit`, `/api/reviews`, `/api/central/status`) is not pushed; the frontend reads it over REST.
- Start-up: `python -m dashboard.app` or `bitmesh-dashboard` (port 8200) reads `BITMESH_MODE`, `BITMESH_CONFIG_DIR`, `BITMESH_OVERRIDES`, `BITMESH_VIEWER_TOKEN`, `BITMESH_OPERATOR_TOKEN`, `BITMESH_NODE_TOKEN` (all required, all different), `BITMESH_CENTRAL_URL` (default `http://127.0.0.1:8100`), `BITMESH_CENTRAL_ADMIN_TOKEN` (required), `BITMESH_RUN_DIR`, `BITMESH_CONTROL_URL` (testbench). A missing or wrong value stops the start with a message naming it.
- Run by hand (testbench, last done on 2026-12-08): the service started, `POST /api/telemetry` with the 14 sample events answered `{"accepted": 14}`, `/api/pools`, `/api/testbench/conditions` and `/api/live` (seven snapshot messages) answered. It was not run together with the launcher and a central server yet.
Tests: `tests/dashboard/test_live.py` (8). Whole dashboard suite: 90 tests, no database needed.

## Run list and run reports (phase 7 task 4) [OPEN-099]
Testbench only, operator token (production: 403 `not_testbench`).
- `GET /api/testbench/runs` -> newest first, list of `{id, label, mode, started_ms, stopped_ms, active, status, has_report}` plus `reason` when a scenario ended early. `status`: `running` (the open run), `complete`, `incomplete` (a scenario ended early or was interrupted, or the run was never stopped) or `manual` (stopped by hand, no scenario). Folders that are not runs (the launcher's own folders) are not listed.
- `GET /api/testbench/runs/{id}` (as in task 4 above) now also returns `status`, `scenario` (`scenario.json`: `{name, status, reason, steps_done, steps_total, expectations[{check, wanted, got, ok}], warnings[]}` or null), `report` (the text of `report.md` or null) and `metrics` (`metrics.json`, or computed from the folder when there is none, or null when the folder cannot be read). The metrics fields are in `docs/reference/evaluation.md`.
Tests: `tests/dashboard/test_run_reports.py` (7).

## Types the frontend found (OPEN-090, OPEN-091)
- `GET /api/transactions`: `reason` is the **integer code 0 to 12** of master 6.4 (0 ok, 1 bad_signature, 2 bad_h2, 3 bad_h1, 4 bad_nonce, 5 pending_exists, 6 insufficient_balance, 7 over_offline_cap, 8 stale_timestamp, 9 unknown_account, 10 pool_locked, 11 same_sender_receiver, 12 zero_amount), or null; `latency_ms` is a number and can be fractional.
- `GET /api/elections`: `validators` and `relayers` are **counts** (integers), as in the telemetry `election_result`; the address lists are on `/api/pools`.


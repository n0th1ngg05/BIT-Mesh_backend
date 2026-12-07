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
- `GET /api/central/status` -> `{reachable: bool|null, last_success_ms, checked_ms, central_time_ms, error}`; it asks `/health` each time and answers 200 even when central is down (`reachable: false`, `last_success_ms` = the last time central answered).
- `POST /api/reviews/{id}/decision` (operator token) body `{action, notes?, operator?}` (`approve|reject|hold`, also `approved|rejected|held`) is forwarded to central, which does the action. The operator name defaults to `operator` [OPEN-074]. Central's refusal comes back with its own status and reason (`409 {"detail": "review already decided"}`, 422 insufficient balance, 404 unknown review).
- Central not answering: lists and decisions give `503 {"detail": "central unreachable"}`. Error bodies of proxied routes are `{"detail": ...}`; auth errors keep `{"code", "detail"}`.
- `GET /api/status` shows `central_reachable` from the client (`null` until the first call).
Tests: `tests/dashboard/test_central_proxy.py` (11, against a stub central).

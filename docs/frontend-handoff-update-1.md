# Frontend handoff, update 1: the dashboard service is built

Written 2026-12-08 after phase 6 backend (tasks 1 to 5). It adds to `docs/frontend-handoff.md`; where the two differ, **this update wins**, and the master blueprint wins over both.
**This is a builder's working note, not a team decision.** Items marked [OPEN-xxx] are provisional readings by the backend builder and stay open until Humza rules.

## 0. Paste this into the frontend chat
> Update from the backend chat. Read `C:\Users\humza\OneDrive\Desktop\Study\NTCC\app\backend\docs\frontend-handoff-update-1.md` completely, then `docs/reference/dashboard.md`. The dashboard service now exists, so task 7 is unblocked. Continue with task 7 (monitoring sections), then task 8 (simulation), using the rules in the original handoff plus this update. Stop and ask me when the update or the plan says to.

## 1. What changed
- The dashboard service (`backend/dashboard/`, port 8200) is done and tested: 90 tests, whole Python suite 596 passed. Backend commits c5aef92, 29c65b0, 5b4a208, bd9ceb4, 2cd5465 (latest 2cd5465 "feat(dashboard): live updates").
- Phase 5 (sync and reintegration) is also done; the next backend phase is 7 onward, but the main chat will wait for Humza.
- **The gap in section 4 of the original handoff is closed:** every read route's JSON shape and the live message format are in `docs/reference/dashboard.md`. Build task 7 from that file, not from guesses. Where it is silent, record an OPEN item.
- Next decision record number is **0006** (not 0004).
- Frontend OPEN ids: you have used 080 to 084. **OPEN-082 and OPEN-083 now carry a provisional answer** (see 3 below) and remain open. The main chat's own ids go up to 079; **use 085 and up for new frontend items**. Do not reuse an id.

## 2. Contract you can rely on (all from `docs/reference/dashboard.md`)
Auth: header `Authorization: Bearer <token>`. Viewer and operator tokens can read; only operator can act. The node token is for nodes only and is refused by `/api/live`. Auth errors are `401 {"code": 2, "detail": ...}`; proxied errors are `{"detail": ...}` (keep both shapes in `shared/api.ts`).

| Route | Token | Answer |
|---|---|---|
| `GET /api/status` | viewer+ | `{mode, nodes, pools, central_reachable (bool or null), run_active}` |
| `GET /api/nodes` | viewer+ | list of `{node, mode, roles[], pool_id\|null, central_reachable, peers, battery_pct, bytes_sent, bytes_received, last_event_ms, last_seen_ms, status}`; `status` = `online` / `unreachable` / `left` |
| `GET /api/pools`, `/api/pools/{id}` | viewer+ | `{pool_id, formed_ms, active, size, members[], primary\|null, backups[], validators[], relayers[], last_height\|null}` (404 unknown id) |
| `GET /api/elections` | viewer+ | list of `{pool_id, time_ms, validators, relayers, reported_by}` (`reported_by` = how many nodes reported the same result) |
| `GET /api/transactions?limit=100` | viewer+ | list of `{tx_id, approved\|null, reason\|null, latency_ms\|null, yes\|null, no\|null, decided_ms\|null, pool_id\|null, decided_by[], votes[{node, approve, time_ms}]}`; `approved: null` means only votes seen so far |
| `GET /api/sync` | viewer+ | `{pools: [{pool_id, last_height, last_block_decisions, acked_height, nodes: [{node, acked_height, time_ms}]}], interruptions: [{node, kind, time_ms}]}` |
| `GET /api/suspicious` | viewer+ | list of `{node, detail, time_ms, pool_id\|null}`; **not in master 11.4** [OPEN-073], the service added it so suspicious node events have a place |
| `GET /api/audit`, `/api/reviews` | viewer+ | central's lists unchanged (`limit` 1 to 200, `before`); shape in `docs/reference/central.md` |
| `GET /api/central/status` | viewer+ | `{reachable: bool\|null, last_success_ms, checked_ms, central_time_ms, error}`; always 200, even when central is down |
| `POST /api/reviews/{id}/decision` | operator | body `{action: approve\|reject\|hold, notes?, operator?}`; `operator` defaults to `operator` on the service [OPEN-074]; central's refusals come back with central's status and reason (409 "review already decided", 422 insufficient balance, 404 unknown) |

Times are epoch milliseconds. Addresses and ids are `0x` hex strings. Central unreachable on a proxied route: `503 {"detail": "central unreachable"}`: show "central unreachable" with the `last_success_ms` from `/api/central/status`, do not show an error page.

Testbench only (production answers 403 `{"code": 5, "detail": "not_testbench"}`; in testbench an unknown path is 404):
- `GET /api/testbench/conditions` (operator or node token), `PUT /api/testbench/conditions` (operator): the document of master 11.5, **sent whole** (missing parts take defaults; invalid or unknown keys give 422 and nothing changes). Default: `{central_reachable: {"*": true}, delay_ms: 0, jitter_ms: 0, loss_pct: 0, partitions: [], battery: {}, offline_nodes: []}`.
- `POST /api/testbench/transactions {from, to, amount}`, `/load {tps, seconds}`, `/attack {kind: replay|tamper_h2|forge_h3|wrong_epoch, from, to}`: forwarded to the launcher; its refusals come back as `{"detail": ...}`; no launcher gives `503 {"detail": "launcher unreachable"}`. Calls can take up to 30 s.
- `POST /api/testbench/credit {address, amount}`: forwarded to central (503 when central is down).
- `POST /api/testbench/runs {"action": "start"|"stop", "label"?}` returns `{id, label, mode, started_ms, stopped_ms}`; 409 if a run is already active (start) or none is (stop). `GET /api/testbench/runs/{id}` adds `active`, `events`, `conditions_recorded`; 404 unknown.

## 3. Live connection (provisional answers to your OPEN-083 and OPEN-084)
- `WS /api/live?token=<viewer or operator token>`. Node token and bad tokens are refused at the handshake (show a clear message, store nothing).
- On connect: one `{"type": "snapshot", "section", "data"}` per section in this order: `status, nodes, pools, elections, transactions, sync, suspicious`. `data` equals what the matching REST route returns (`transactions` = newest 100).
- Then `{"type": "diff", "section", "data"}`, at most every 250 ms per client, only for sections that changed. **A diff carries the whole new document of the section: replace your copy, do not merge** [OPEN-083, answered provisionally]. This also means snapshot and diff are handled the same way, which is what your live store already does.
- A node that stays silent 10 s becomes `unreachable` through a diff without any event; do not compute that yourself.
- Not pushed (read over REST): `/api/audit`, `/api/reviews`, `/api/central/status`. Poll them when their page is open and on a user "refresh"; the polling interval is a UI parameter: record it as an OPEN item rather than hard-coding a hidden number, or add a manual refresh only.
- OPEN-084 (reconnection) is **unchanged and still open**: the service gives no reconnect rule. Keep your current "show the state, no auto-retry" behaviour and keep a manual "reconnect" button.
- Review focus, 50 nodes at 1 event/s: the server already limits you to 4 pushes per second per client; your side must update only the section that changed, not the whole page.

## 4. Answers to your open items
- OPEN-081 (role of the token): there is no "whoami" route. Still open. Keep not hiding operator actions; show the service's 401/403 answer.
- OPEN-082 and OPEN-083: provisionally answered above; keep them open and mark "answered provisionally" in your docs.
- OPEN-080 (dev tooling) and OPEN-036: unchanged, Humza's call.

## 5. Things the service does not do (do not build them against it)
- No `metrics.json` in run folders yet (the plan lists no metrics).
- No pagination or filter on `/api/nodes`, `/api/pools`, `/api/elections`, `/api/sync`, `/api/suspicious`; only `/api/transactions` takes `limit` (0 to 5000).
- Transaction history is the last 5,000 [OPEN-073]; do not promise more.
- No performance figures exist; do not display targets as achieved.

## 6. How to test against the real service (optional, not a replacement for Vitest)
The service starts with `python -m dashboard.app` (backend venv `$HOME/bitmesh-venv/bin/python`) and needs `BITMESH_MODE`, `BITMESH_CONFIG_DIR`, `BITMESH_OVERRIDES`, `BITMESH_VIEWER_TOKEN`, `BITMESH_OPERATOR_TOKEN`, `BITMESH_NODE_TOKEN` (all different), `BITMESH_CENTRAL_ADMIN_TOKEN`, `BITMESH_RUN_DIR`; see `docs/reference/dashboard.md`. Sample events for pushing in: `POST /api/telemetry` with `contracts/test-vectors/telemetry-samples.json` and the node token. Do not edit anything under `backend/dashboard/`. A full run together with the launcher and central server has **not** been done yet; the final live check of phase 6 (master 13) is still open and will be done together with Humza.

## 7. Documents to keep updated (unchanged)
After each task: `docs/reference/frontend.md`, committed with that task's code. At the end: `docs/build-log/phase-06-frontend.md`, `frontend/README.md`, the frontend entries in `docs/modules.md`. Stage only your own files by path in `backend`; never `git add -A` there. Commit locally, never push.

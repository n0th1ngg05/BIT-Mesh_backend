# Frontend (dashboard)

The BIT-Mesh monitoring and research-simulation dashboard, in `app/frontend`. It is **not** the user-facing mobile app.
Stack: Node.js 20+, Vite, React, TypeScript, Vitest [P-36; OPEN-036 still open]. Extra dev tooling: OPEN-080.
Status by task: **tasks 6 (shell), 7 (monitoring sections) and 8 (simulation) built and tested by component tests**; not yet run together with a live testbench (central, launcher, dashboard).

## What the shell does (task 6)
| File | Purpose |
|---|---|
| `shared/api.ts` | `createApi({getToken, fetchImpl?, baseUrl?})` gives `get`, `post`, `put`; adds `Authorization: Bearer <token>`; JSON bodies. Errors become `ApiError {status, message, body, code}`: `status 0` = service unreachable; `code` is the service's `detail` when it is a string (for example `not_testbench`, so a 403 in production is recognisable). A 409 from a review decision carries central's reason in `message`. `api` is the shared client. |
| `shared/auth.tsx` | `tokenStore` (memory only: never `sessionStorage`, `localStorage` or the URL) and `TokenScreen` (token entry). |
| `shared/live.ts` | `createLiveStore` opens `WS /api/live?token=…`, keeps the latest message per section (`{type: snapshot or diff, section, data}`), and notifies only subscribers of that section. `useLive(section)` returns `{connection, message}`. No automatic reconnect (OPEN-084); diffs are not merged (OPEN-083). |
| `shared/layout.tsx` | Mode banner, navigation to the six sections, current section marked. The Simulation link is not rendered in production. |
| `shared/ModeBanner.tsx` | `PRODUCTION` or `TESTBENCH — simulated`, shown on every page. |
| `shared/App.tsx` | Token screen first; after a token is entered it calls `GET /api/status`; on success shows the layout and opens the live connection; on 401/403 it says the token was rejected and keeps nothing; on a network failure it says the dashboard service cannot be reached. Hash routing (`#/pools-nodes`, …, no router library). In production `#/simulation` shows "not available in production". |
| `shared/format.ts`, `Parts.tsx`, `rest.ts`, `status.ts`, `LiveStatus.tsx` | Short ids and UTC times; small shared pieces; `useRest(path)` (load once and on `reload()`, no polling, OPEN-085); `ModeContext` (the service's mode, given to sections by `App`); live state bar with a manual Reconnect button (OPEN-084). |
| `simulation/` | Testbench controls (task 8, below). |

The frontend talks only to the dashboard service (port 8200). In development the Vite server (port 5173) proxies `/api`, including the WebSocket, to `BITMESH_DASHBOARD_URL` (default `http://127.0.0.1:8200`).

## Monitoring sections (task 7)
Shapes come from `docs/reference/dashboard.md` (OPEN-082 and OPEN-083 answered provisionally, still open). A live `diff` is the whole new document of its section, so snapshot and diff are handled alike and each page re-renders only for the sections it reads. Until a section's first message arrives the page says "Waiting for live data". Whether a token is viewer or operator is not known to the UI (OPEN-081), so operator buttons are always shown and the service's 401/403 answer is displayed.

| Section | Live sections used | REST | Shows |
|---|---|---|---|
| Pools & nodes (`pools-nodes/`) | `pools`, `nodes` | none | Pools: state, members, formation time, primary, backups, last block. Nodes: mode, roles, battery, central reachability, service-reported state (online / unreachable / left), last seen. Testbench note about overrides (OPEN-086). |
| Elections & voting (`elections-voting/`) | `elections`, `pools`, `transactions` | none | Per election: validator and relayer counts (the service sends counts, OPEN-091), how many nodes reported it, and the pool's current role list; per transaction the verdict, yes/no counts, each vote and the decision reason. Scores and ballot agreement are not provided (OPEN-087). |
| Transactions & sync (`transactions-sync/`) | `transactions`, `sync` | none | Feed with result, reason, latency, yes/no; approved / rejected / undecided counts of the feed shown; per pool last block, acknowledged block and per-node acknowledgement; network interruptions. Settled and flagged counts are not provided (OPEN-088). |
| Security & audit (`security-audit/`) | `suspicious` | `/api/audit`, `/api/reviews`, `/api/central/status` (only when a central call failed) | Suspicious events; central's audit log; review queue with Approve / Reject / Hold (notes field) posting `POST /api/reviews/{id}/decision {action, notes}`; central's refusal reason (for example 409 "review already decided") is shown on the review. When central answers 503 the page shows "Central unreachable" with the last time central answered ("loading…" until central's status has been read, "unknown" if it cannot be read, "never" only when central has never answered), and the live part keeps working. Manual refresh (OPEN-085). |
| System status (`system-status/`) | `status` | `/api/central/status`, `/api/testbench/conditions`, `/api/testbench/runs`, `/api/testbench/runs/{id}` (the last three testbench only) | Central reachable / unreachable with last answer time; mode, node and pool counts, run recording; every simulated condition in force labelled "(override)", including a node made reachable while all others are not (index based, OPEN-086); a note that configuration-file overrides are not shown (OPEN-092); "Overrides cannot be read with this token" for a 401/403. |

Fixtures: `shared/fixtures.ts` is written by hand. `shared/real-fixtures.json` holds the seven live snapshots, the central status and the conditions **captured from the running dashboard service** (testbench, after posting the contract's sample telemetry; no central, no launcher), and `shared/real-service.test.tsx` renders every monitoring section from them. That capture found two things the documents did not say: the reason is an integer code (OPEN-090) and election validators/relayers are counts (OPEN-091). Decision reasons are shown by their master 6.4 name (`shared/reasons.ts`).

## Runs view (System status, testbench only; plan 07 task 4, frontend half)
`system-status/Runs.tsx` (client helpers in `shared/runs.ts`; types `RunSummary`, `RunDetail`, `RunMetrics` in `shared/types.ts`). Shown inside System status in testbench mode only; production shows no Runs panel and makes no testbench call.
- List: `GET /api/testbench/runs` in the served order (never sorted again). Columns: run id, label, status (`running`, `complete`, `incomplete`, `manual`), start time (UTC), report or no report, and the `reason` when the service sends one. An `incomplete` run is labelled as such in the list and in the detail, with its reason. Loaded on opening and by the "Refresh runs" button; no polling [OPEN-101].
- Detail (Open button): `GET /api/testbench/runs/{id}`: status, reason, start and stop, events recorded, condition changes recorded, scenario name and steps done of total, configuration overrides applied, scenario warnings, measurements, notes, security expectations, report.
- Measurements: measured value beside its target (latency p95 target, sync window, bandwidth target), labelled "target: ...". No pass or fail and no red or green on performance rows. A `null` value reads "no data", never 0 (a real 0 reads "0 ms"). Rejections by reason code read as `bad_h2: 2`, an empty object reads "none". Nothing is hard-coded: targets, windows and scenario values come from the service.
- Security expectations (scenario only): each check shows `wanted`, `got` and PASS or FAIL. These are the only verdicts in the view.
- Report: the text of `report.md` in a `<pre>` block, no Markdown library [OPEN-100].
- Errors: 401 reads "needs the operator token"; 403 `not_testbench` reads "this is not a testbench"; other service messages are shown as given.
- **Not checked with real report data.** No scenario has been run against a real stack yet, so the fixtures (`shared/run-fixtures.ts`) are hand-written to the documented shapes.
- Not available: no route lists or starts scenarios (command line only). The Start/Stop run controls on the Simulation page are unchanged.

## Simulation section (task 8)
Six named forms in `simulation/`, each sending to the dashboard service only (never to the launcher or central). They work only in testbench: when the service reports production every control is disabled and the page says "Simulation controls are disabled because the service reports production"; nothing is requested. If a testbench route still answers 403 `not_testbench`, the form shows "The service says this is not a testbench". Calls can take up to 30 s: the button is disabled and "Working…" is shown. The service's own refusals (422 reason, 503 "launcher unreachable", 409 for runs) are shown as received. Field types: OPEN-089.

| Form (file) | Route | Sends |
|---|---|---|
| Conditions (`ConditionsForm.tsx`) | `GET`, then `PUT /api/testbench/conditions` | The whole master 11.5 document: `central_reachable {"*": bool, "<index>": bool}`, `delay_ms`, `jitter_ms`, `loss_pct`, `partitions [[index]]` (typed as `0,1,2; 3,4`), `battery {"<index>": pct}` (typed as `2=15, 3=40`), `offline_nodes [index]`. The fields start from the stored conditions and the form is disabled until they are loaded. Text that is not a whole number is refused in the form and nothing is sent; ranges are left to the service (422). |
| Single transaction (`TxForm.tsx`) | `POST /api/testbench/transactions` | `{from, to, amount}` |
| Load (`LoadForm.tsx`) | `POST /api/testbench/load` | `{tps, seconds}` |
| Attack (`AttackForm.tsx`) | `POST /api/testbench/attack` | `{kind: replay or tamper_h2 or forge_h3 or wrong_epoch, from, to}` |
| Credit (`CreditForm.tsx`) | `POST /api/testbench/credit` | `{address, amount}` |
| Recorded run (`RunControls.tsx`) | `POST /api/testbench/runs`, `GET /api/testbench/runs/{id}` | `{action: "start", label?}` (label left out when empty) or `{action: "stop"}`; "Refresh run" shows events and condition changes recorded. |

Conditions set here appear under System status as "(override)" lines (configuration-file overrides are not shown, OPEN-092).

## Run and test (from `app/frontend`)
```bash
npm install
npm test          # Vitest: 84 tests in 15 files (tasks 6, 7 and 8)
npm run typecheck # tsc --noEmit
npm run build     # typecheck, then Vite production build into dist/
npm run dev       # dev server on http://localhost:5173 (needs the dashboard service on 8200 to log in)
```
Tests (task 6): API adds the token and handles errors (6); mode banner (2); layout and Simulation hidden in production (3); app login flow including rejected token, unreachable service, production Simulation block (5); live store including no re-render of other sections (5).
Tests added in task 8: conditions form 6, other forms 12, section 2. Tests added in task 7: pools-nodes 5, elections-voting 4, transactions-sync 4, security-audit 7, system-status 8, runs helpers 4, Runs view 17, live status 3, app 1. Verified in the build environment (Linux VM): `npm test` 108/108, `npm run typecheck` clean, `npm run build` succeeds. `npm run dev` starts, serves the page on port 5173 and proxies `/api` (answers 502 when no service runs). Checked against the running service in the Linux VM: the REST routes and the seven live snapshots (captured as above), the dev-server proxy for REST and the WebSocket (viewer token connects; node token and a bad token are refused with 403 at the handshake, shown as "Live: closed"). **Not yet checked:** a real browser session (the dev server in the VM is not reachable from a browser on your computer), and the service running together with central, the launcher and ten nodes.

# Frontend (dashboard)

The BIT-Mesh monitoring and research-simulation dashboard, in `app/frontend`. It is **not** the user-facing mobile app.
Stack: Node.js 20+, Vite, React, TypeScript, Vitest [P-36; OPEN-036 still open]. Extra dev tooling: OPEN-080.
Status by task: **task 6 (shell) and task 7 (monitoring sections) built and tested**; task 8 (simulation) not started.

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
| `simulation/` | Placeholder until task 8. |

The frontend talks only to the dashboard service (port 8200). In development the Vite server (port 5173) proxies `/api`, including the WebSocket, to `BITMESH_DASHBOARD_URL` (default `http://127.0.0.1:8200`).

## Monitoring sections (task 7)
Shapes come from `docs/reference/dashboard.md` (OPEN-082 and OPEN-083 answered provisionally, still open). A live `diff` is the whole new document of its section, so snapshot and diff are handled alike and each page re-renders only for the sections it reads. Until a section's first message arrives the page says "Waiting for live data". Whether a token is viewer or operator is not known to the UI (OPEN-081), so operator buttons are always shown and the service's 401/403 answer is displayed.

| Section | Live sections used | REST | Shows |
|---|---|---|---|
| Pools & nodes (`pools-nodes/`) | `pools`, `nodes` | none | Pools: state, members, formation time, primary, backups, last block. Nodes: mode, roles, battery, central reachability, service-reported state (online / unreachable / left), last seen. Testbench note about overrides (OPEN-086). |
| Elections & voting (`elections-voting/`) | `elections`, `transactions` | none | Role list per election and how many nodes reported it; per transaction the verdict, yes/no counts, each vote and the decision reason. Scores and ballot agreement are not provided (OPEN-087). |
| Transactions & sync (`transactions-sync/`) | `transactions`, `sync` | none | Feed with result, reason, latency, yes/no; approved / rejected / undecided counts of the feed shown; per pool last block, acknowledged block and per-node acknowledgement; network interruptions. Settled and flagged counts are not provided (OPEN-088). |
| Security & audit (`security-audit/`) | `suspicious` | `/api/audit`, `/api/reviews`, `/api/central/status` (only when a central call failed) | Suspicious events; central's audit log; review queue with Approve / Reject / Hold (notes field) posting `POST /api/reviews/{id}/decision {action, notes}`; central's refusal reason (for example 409 "review already decided") is shown on the review. When central answers 503 the page shows "Central unreachable" with the last time central answered, and the live part keeps working. Manual refresh (OPEN-085). |
| System status (`system-status/`) | `status` | `/api/central/status`, `/api/testbench/conditions` (testbench only) | Central reachable / unreachable with last answer time; mode, node and pool counts, run recording; every simulated condition in force labelled "(override)" (index based, OPEN-086); "Overrides cannot be read with this token" for a 401/403. |

Fixtures in `shared/fixtures.ts` are written by hand to the documented shapes; they were **not** captured from a running service.

## Run and test (from `app/frontend`)
```bash
npm install
npm test          # Vitest: 52 tests in 11 files (task 6 and 7)
npm run typecheck # tsc --noEmit
npm run build     # typecheck, then Vite production build into dist/
npm run dev       # dev server on http://localhost:5173 (needs the dashboard service on 8200 to log in)
```
Tests (task 6): API adds the token and handles errors (6); mode banner (2); layout and Simulation hidden in production (3); app login flow including rejected token, unreachable service, production Simulation block (5); live store including no re-render of other sections (5).
Tests added in task 7: pools-nodes 5, elections-voting 4, transactions-sync 4, security-audit 7, system-status 7, live status 3, app 1. Verified in the build environment (Linux VM): `npm test` 52/52, `npm run typecheck` clean, `npm run build` succeeds. **Not yet checked:** a real browser session against the running dashboard service, and the fixtures against the real service's output.

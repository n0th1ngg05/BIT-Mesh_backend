# Frontend (dashboard)

The BIT-Mesh monitoring and research-simulation dashboard, in `app/frontend`. It is **not** the user-facing mobile app.
Stack: Node.js 20+, Vite, React, TypeScript, Vitest [P-36; OPEN-036 still open]. Extra dev tooling: OPEN-080.
Status by task: **task 6 (shell) built and tested**; task 7 (monitoring sections) and task 8 (simulation) not started.

## What the shell does (task 6)
| File | Purpose |
|---|---|
| `shared/api.ts` | `createApi({getToken, fetchImpl?, baseUrl?})` gives `get`, `post`, `put`; adds `Authorization: Bearer <token>`; JSON bodies. Errors become `ApiError {status, message, body, code}`: `status 0` = service unreachable; `code` is the service's `detail` when it is a string (for example `not_testbench`, so a 403 in production is recognisable). A 409 from a review decision carries central's reason in `message`. `api` is the shared client. |
| `shared/auth.tsx` | `tokenStore` (memory only: never `sessionStorage`, `localStorage` or the URL) and `TokenScreen` (token entry). |
| `shared/live.ts` | `createLiveStore` opens `WS /api/live?token=…`, keeps the latest message per section (`{type: snapshot or diff, section, data}`), and notifies only subscribers of that section. `useLive(section)` returns `{connection, message}`. No automatic reconnect (OPEN-084); diffs are not merged (OPEN-083). |
| `shared/layout.tsx` | Mode banner, navigation to the six sections, current section marked. The Simulation link is not rendered in production. |
| `shared/ModeBanner.tsx` | `PRODUCTION` or `TESTBENCH — simulated`, shown on every page. |
| `shared/App.tsx` | Token screen first; after a token is entered it calls `GET /api/status`; on success shows the layout and opens the live connection; on 401/403 it says the token was rejected and keeps nothing; on a network failure it says the dashboard service cannot be reached. Hash routing (`#/pools-nodes`, …, no router library). In production `#/simulation` shows "not available in production". |
| section folders | Placeholders ("Not built yet") until tasks 7 and 8. |

The frontend talks only to the dashboard service (port 8200). In development the Vite server (port 5173) proxies `/api`, including the WebSocket, to `BITMESH_DASHBOARD_URL` (default `http://127.0.0.1:8200`).

## Data the shell relies on
Only `mode` from `GET /api/status`. Response shapes of the other routes are **not specified** (OPEN-082); sections will be built from `docs/reference/dashboard.md` when it exists. Whether a token is viewer or operator is not known to the UI (OPEN-081).

## Run and test (from `app/frontend`)
```bash
npm install
npm test          # Vitest, 21 tests in 5 files (task 6)
npm run typecheck # tsc --noEmit
npm run build     # typecheck, then Vite production build into dist/
npm run dev       # dev server on http://localhost:5173 (needs the dashboard service on 8200 to log in)
```
Tests (task 6): API adds the token and handles errors (6); mode banner (2); layout and Simulation hidden in production (3); app login flow including rejected token, unreachable service, production Simulation block (5); live store including no re-render of other sections (5).
Verified in the build environment (Linux VM): `npm test` 21/21, `npm run typecheck` clean, `npm run build` succeeds. **Not yet checked:** a real browser session against the running dashboard service (the service is not built yet).

# Phase 6 build log: frontend (tasks 6, 7, 8)

Plan: `docs/blueprints/06-dashboard.md` tasks 6 to 8. Built 2026-12-07 and 2026-12-08 by the frontend chat. The dashboard service (tasks 1 to 5) is in `build-log/phase-06.md`.
Status: **built and component-tested; the live check of the phase (outage, pool formation, transactions and reintegration shown live with central, launcher, dashboard and `npm run dev`) is NOT done.**

## What was built
- Task 6, shell: `frontend/shared/` (API client, token screen, live store, layout, mode banner, routing by `#/section`), Vite, React, TypeScript, Vitest.
- Task 7, monitoring sections: Pools & nodes, Elections & voting, Transactions & sync, Security & audit, System status, built from `docs/reference/dashboard.md`.
- Task 8, simulation: conditions, single transaction, load, attack, credit, recorded run. All disabled in production.
- Reference: `docs/reference/frontend.md`. Open items OPEN-080 to OPEN-089 (frontend ids).

## Commits
`frontend` repository (local only): e673bde "Bit Mesh Frontend initialization" (Humza, tests first), 7e31ea1 "Re-corrected codes" (Humza, shell code), 6b87397 feat(frontend): shell, 5a10823 feat(frontend): monitoring sections, then feat(frontend): simulation controls.
`backend` repository, documents only: a83be1e, 18664b0, and the commit with this log.
The task 6 commit messages of the first two commits do not follow the plan's wording; they were made by Humza and were not rewritten.

## Test results (final run, Linux VM copy of the project)
| Command (from `app/frontend`) | Result |
|---|---|
| `npm test` | 77 passed, 15 files |
| `npm run typecheck` | clean |
| `npm run build` | succeeds |
| `npm run dev` | starts; page served on 5173; `/api` proxied (502 with no service running) |
Per task: shell 21, monitoring +31, simulation +20, real-output check +5.

## How the tests were written
Test first with the failure seen (missing module or missing behaviour) for: shell (5 files failed to import), monitoring sections (5 files), live status (1), the App live-status test (1), and simulation (3 files). Two corrections were made after seeing a test fail for its own timing (a central-unreachable test read a time before it loaded; a conditions form test read values before they were loaded). The conditions form was then changed to start from the loaded data and stay disabled while loading, after a flaky run showed that typing before the load finished could be overwritten. Tests were run five times in a row after that change: 20 of 20 each time.
Deviation to disclose: Humza's first commit contains the tests and his second the shell code; the VM test runs were done in a copy at `$HOME/fe-vm` because `npm install` into the OneDrive folder timed out in the Linux VM.

## Choices the builder made (all provisional; see open items)
- OPEN-080 extra dev tooling; OPEN-081 no role check in the UI; OPEN-084 no automatic reconnect, manual button; OPEN-085 no polling, manual refresh; OPEN-086 overrides by node index, not on node rows; OPEN-087 no scores or ballot agreement; OPEN-088 no settled/flagged counts; OPEN-089 form field types and the extra form files.
- OPEN-090 reason codes and OPEN-091 election counts were found by running the real service (the documents did not state the types; the first version of the Elections page crashed on the real data, which a test now covers).
- OPEN-082 and OPEN-083 are answered provisionally by the service reference; the shapes in the code and in `shared/fixtures.ts` follow `dashboard.md`.
- No router, state manager, chart library or CSS framework. Routing is the URL hash.
- The token is kept in memory only; the live WebSocket takes it in the query string as the master requires.

## Known limits
- Fixtures are written by hand to the documented shapes; they were not captured from a running service, and the service could not be started in the frontend chat's VM (no backend virtual environment there).
- Nothing was looked at in a browser: the dev server runs in the VM and a browser on Humza's computer cannot reach it. The visual design is plain on purpose; no screenshot was taken.
- Responsiveness with 50 nodes sending every second was not measured. The design: each page subscribes only to the live sections it shows, so a message for another section does not re-render it (tested); a diff for a section re-renders the pages that show it.
- A refused live handshake (bad token) and a network drop both show "Live: closed".
- No performance figures are shown.

## What comes next
The full testbench session with Humza (dashboard against the real service was done for the sample telemetry only, see above): central, launcher with ten nodes, dashboard, `npm run dev`; check that an outage, pool formation and transactions appear live and that the fixtures match the real documents. The phase 6 definition of done (master 13) is not met until that check is done.

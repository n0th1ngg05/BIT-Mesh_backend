# Phase 6 build log: frontend (tasks 6, 7, 8)

Plan: `docs/blueprints/06-dashboard.md` tasks 6 to 8. Built 2026-12-07 and 2026-12-08 by the frontend chat. The dashboard service (tasks 1 to 5) is in `build-log/phase-06.md`.
Status: **built and component-tested; the live check of the phase (outage, pool formation, transactions and reintegration shown live with central, launcher, dashboard and `npm run dev`) is NOT done.**

## What was built
- Task 6, shell: `frontend/shared/` (API client, token screen, live store, layout, mode banner, routing by `#/section`), Vite, React, TypeScript, Vitest.
- Task 7, monitoring sections: Pools & nodes, Elections & voting, Transactions & sync, Security & audit, System status, built from `docs/reference/dashboard.md`.
- Task 8, simulation: conditions, single transaction, load, attack, credit, recorded run. All disabled in production.
- Reference: `docs/reference/frontend.md`. Open items OPEN-080 to OPEN-092 (frontend ids).

## Commits
`frontend` repository (local only): e673bde "Bit Mesh Frontend initialization" (Humza, tests first), 7e31ea1 "Re-corrected codes" (Humza, shell code), 6b87397 feat(frontend): shell, 5a10823 feat(frontend): monitoring sections, 7eca113 feat(frontend): simulation controls, 0c9885c fix(frontend): elections counts and reason codes, tests from real service output, then 681f3bc fix(frontend): review fixes - override labelling, stale refresh errors, central last-answer, election keys.
`backend` repository, documents only: a83be1e, 18664b0, 5f5f0b5, ab9812c, then the commit of the review fixes.
The task 6 commit messages of the first two commits do not follow the plan's wording; they were made by Humza and were not rewritten.

## Test results (final run, Linux VM copy of the project)
| Command (from `app/frontend`) | Result |
|---|---|
| `npm test` | 84 passed, 15 files |
| `npm run typecheck` | clean |
| `npm run build` | succeeds |
| `npm run dev` | starts; page served on 5173; `/api` proxied (502 with no service running) |
Per task: shell 21, monitoring +31, simulation +20, real-output check +5, review fixes +7.

## How the tests were written
Test first with the failure seen (missing module or missing behaviour) for: shell (5 files failed to import), monitoring sections (5 files), live status (1), the App live-status test (1), and simulation (3 files). Two corrections were made after seeing a test fail for its own timing (a central-unreachable test read a time before it loaded; a conditions form test read values before they were loaded). The conditions form was then changed to start from the loaded data and stay disabled while loading, after a flaky run showed that typing before the load finished could be overwritten. Tests were run five times in a row after that change: 20 of 20 each time.
Deviation to disclose: Humza's first commit contains the tests and his second the shell code; the VM test runs were done in a copy at `$HOME/fe-vm` because `npm install` into the OneDrive folder timed out in the Linux VM.

## Independent review
A fresh reviewer (a separate agent, reading the code and documents and running the tests, changing nothing) found no Critical and seven Important issues; all seven were fixed with a test that failed first (the reload test was checked by removing the reload, which makes it fail):
1 and 2 System status: configuration-file overrides were never shown and not mentioned (now a stated limit, OPEN-092; the panel is called "Simulated conditions"), and a node made reachable while all others are not was not listed.
3 System status kept old data without showing that a refresh had failed. 4 Security & audit could say "never" while central's status was still loading or unreadable, and Refresh did not re-read it. 5 Two disagreeing election results for one pool and time shared a React key. 6 The "reloads the queue" test passed without any reload. 7 This build log contradicted itself about the fixtures and left out commits and open items.
Deferred minors (not fixed, listed for Humza): conditions form accepts an index in both "cannot reach" and "can reach" (the later wins) and repeated battery indexes (last wins); a failed load of the conditions leaves the form enabled with blank fields, so applying it would replace stored partitions/battery/offline nodes; the load form accepts fractional seconds that the service refuses with 422 (its model takes an integer); review cards stay actionable after a 409 or after central goes down until a manual refresh; the token field is `type="password"`, so a browser may offer to save it; an unknown `mode` string shows the testbench banner; "Central reachable" ignores the `error` text the service sends when central's health answers with an error status; `disconnect()` does not notify subscribers (only tests call it); the suspicious-event row key can repeat for the same node, detail and millisecond; the run record is lost when leaving the Simulation page; "failed authentication" has no view of its own (it is `auth_failed` rows in the audit log) and no OPEN note; a refused live handshake and a lost connection both show "Live: closed"; the pool role list is repeated beside every past election of a pool.

## Choices the builder made (all provisional; see open items)
- OPEN-092 configuration-file overrides are not visible in the UI; OPEN-080 extra dev tooling; OPEN-081 no role check in the UI; OPEN-084 no automatic reconnect, manual button; OPEN-085 no polling, manual refresh; OPEN-086 overrides by node index, not on node rows; OPEN-087 no scores or ballot agreement; OPEN-088 no settled/flagged counts; OPEN-089 form field types and the extra form files.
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

## Update 2: Runs view (plan 07 task 4, frontend half)
Built with tests first (RED seen: both new test files failed on the missing modules). `shared/runs.ts` (routes, error text), `system-status/Runs.tsx`, types, `shared/run-fixtures.ts`, wired into System status for testbench only. Tests: 4 helper tests, 17 Runs tests, 1 section test. Full suite 108/108, `tsc` clean, build succeeds. Open items: OPEN-100 (report in `<pre>`, no Markdown library), OPEN-101 (manual refresh, no polling).
**Not checked with real report data.** The scenarios have not been run against a real stack, so the fixtures are hand-written to the shapes in `dashboard.md` and `evaluation.md`. Nothing was looked at in a browser. Whether the real service sends exactly these shapes (for example integer-string keys in `rejections`, absent `reason`) is unverified.
Reading made: the rejection reason keys are integer codes as strings and are named with the existing reason table; the sync target is shown as the window `window_min_ms to window_max_ms`.

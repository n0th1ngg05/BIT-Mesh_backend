# Phase 6 build log: dashboard (backend part, tasks 1 to 5)

Plan: `docs/blueprints/06-dashboard.md`. Built 2026-12-08. Status of the backend part: **tasks 1 to 5 done**. Tasks 6 to 8 (the frontend) are built in a separate chat (`docs/frontend-handoff.md`) and are **not** covered here; this log must be extended when they finish.

## What was built
- Service skeleton, bearer tokens and roles, production gate for `/api/testbench/*` (`dashboard/app.py`, `controls/auth.py`).
- Telemetry intake with schema validation, `LiveState` and the read routes (`monitoring/intake.py`, `state.py`, `routes.py`).
- Central proxy and review decisions (`monitoring/central_client.py`, `central_routes.py`, `controls/reviews.py`).
- Testbench conditions, launcher forwarding, credit and run recording with restart recovery (`controls/testbench.py`, `controls/runs.py`).
- Live WebSocket push and the start-up code (`monitoring/live.py`, `build_from_env`, `main`).
- Reference: `docs/reference/dashboard.md` (this also settles the response shapes the frontend waited for, OPEN-082 and OPEN-083). Open items OPEN-072 to OPEN-075.

## Commits (oldest first)
c5aef92 skeleton and auth; 29c65b0 telemetry intake and live state; 5b4a208 central proxy; bd9ceb4 testbench controls and run recording; then the commit with live push and the phase 6 backend docs.

## Test results (final run)
| Command (from `app/backend`) | Result |
|---|---|
| `python -m pytest tests/dashboard` | 90 passed (no database needed) |
| `tools/with-postgres.sh python -m pytest tests --ignore=tests/e2e` | 596 passed |
| `python tools/check_deps.py` | `check_deps: ok` |
The service was also started by hand once (see the end of `docs/reference/dashboard.md`). It has **not** been run with the launcher and a central server together, and no test measures 50 nodes sending every second (the burst test folds 100 events into one diff, but is not a timing test).

## Rulings the builder made (the plan is silent; Humza and the team should review)
OPEN-072 (token handling, extra `create_app` arguments, operator may also read), OPEN-073 (constants for 10 s silence and 5,000 transactions, the extra `GET /api/suspicious` route, `jsonschema` as a runtime dependency), OPEN-074 (review operator name, error bodies of proxied calls), OPEN-075 (conditions defaults and strict keys, run folder rules, no `metrics.json`, attack forwarding). The shapes of the read routes are the builder's choice (OPEN-082).

## Honest notes (not strict test-first)
- The tests were written before the code for each task and failed first (import errors or missing routes), except the three small additions made while implementing: the `ErrorCode` import in `testbench.py`, the label rule, and the `conditions_recorded` name (the test was renamed to match the field).
- Task 3 and 4 tests use stubs (a stub central and a stub launcher through `httpx.MockTransport`), not the real servers.
- No whole-branch review by a separate reviewer has been run.
- Phase 6 is **not finished**: tasks 6 to 8 and the phase-end frontend documents are open.

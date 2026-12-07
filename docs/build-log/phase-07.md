# Phase 7 build log: evaluation (backend part, tasks 1 to 4)

Plan: `docs/blueprints/07-evaluation.md`. Built 2026-12-08. Status: **backend of tasks 1 to 4 built and unit-tested; nothing has been run against a real stack.** The frontend Runs view (task 4, frontend half) is **not built** (frontend chat, `docs/frontend-handoff-update-2.md`). The end-to-end test of task 3 is **not written**: Humza asked for all tests to be run last.
**Phase 7 is therefore not closed** (master 13 asks that every scenario runs end to end on one laptop with 10 nodes, and that `scale-50` runs across laptops).

## What was built
- Task 1, metrics: `dashboard/monitoring/metrics.py`, `compute(run_dir) -> Metrics` from the run folder only (latency, throughput, pool formation, failover, validator replacement, sync, bandwidth, decisions, rejections, interruptions, settlement). "No data" is `null`, never 0.
- Task 2, scenario runner: `dashboard/controls/scenarios/schema.json` and `runner.py`, `bitmesh-dashboard run-scenario <file> [--label L]`. It validates (including node indexes) before anything starts, checks the setup, runs the steps at their times, and always stops the run and writes `scenario.json`, `metrics.json` and `report.md` (also when aborted: marked incomplete).
- Task 3, scenario set: nine JSON files, one per row of P-38 except the LoRa row (phase 10). The plan's attack routes already existed (phases 4 and 6), so none were added.
- Task 4 (backend half): `GET /api/testbench/runs`, and `status`, `scenario`, `report` and `metrics` on `GET /api/testbench/runs/{id}`.
- Reference: `docs/reference/evaluation.md`, additions to `docs/reference/dashboard.md` (which also now states the types the frontend found, OPEN-090 and OPEN-091). Open items OPEN-093 to OPEN-099.

## Commits (oldest first)
f6bbe89 metrics; 5b52382 scenario runner; 04d5379 scenario set; e631bfd run reports in dashboard; then this documentation commit.

## Test results (final run, `app/backend`)
| Command | Result |
|---|---|
| `python -m pytest tests/dashboard/test_metrics.py` | 24 passed |
| `python -m pytest tests/dashboard/test_scenario_runner.py` | 68 passed |
| `python -m pytest tests/dashboard/test_scenarios_set.py` | 33 passed |
| `python -m pytest tests/dashboard/test_run_reports.py` | 7 passed |
| `python -m pytest tests/dashboard` | 222 passed |
| `python -m pytest tests --ignore=tests/central` | 598 passed (with the repository rule tests) |
| `python tools/check_deps.py` | `check_deps: ok` |
The central tests (PostgreSQL) and the Rust tests were not run again: nothing in `central/` or `node/` changed in this phase.

## Findings that matter (the plan assumed something the code does not do)
- **OPEN-093:** no node measures transaction latency. Only the primary emits `tx_decided`, and it always sends `latency_ms: 0.0`. The metrics report latency as "no data" with a note until a node measures it (a node change that needs Humza's go-ahead). So the latency column of every report is empty today.
- Central-mode transactions send no decision telemetry, so the load scenarios run inside a pool formed during an outage (OPEN-098).
- A double spend by one account across two pools cannot be started with the current attack kinds; the partition half of `double-spend` is unproven (OPEN-098).

## Rulings the builder made (the plan is silent; Humza and the team should review)
OPEN-093 (latency source), OPEN-094 (settlement), OPEN-095 (metric definitions), OPEN-096 (event timing, including the two-clock caveat across laptops), OPEN-097 (runner readings: `attack` action, `conditions` as a patch, `wait_for` and time anchoring, node count check, overrides, exit codes), OPEN-098 (scenario set readings and settings), OPEN-099 (run list and statuses). All stay open.

## Honest notes (not strict test-first)
- Tasks 1, 2 and 4: tests were written first and watched failing (import errors or missing routes), then the code.
- The kill-by-role additions (`kill_node` with `role`) and the `decisions` metric were also test-first.
- Task 3: the nine scenario files were written **before** their tests, so those tests did not fail first; they check structure only (valid, named after the file, real configuration keys, expectations), not behaviour.
- The runner is tested only against a fake dashboard API with a fake clock (and the HTTP client against a mock transport). No scenario has run against the real services.
- No whole-branch review by a separate reviewer was run (no sub-agent was started); this was a self-review against the plan's review focus: node index 12 with 10 nodes (tested, refused before anything starts), zero decided transactions (no data), no two-clock latency (the node's own value; but pool formation, failover and replacement compare the dashboard's clock with node clocks, OPEN-096), a scenario stopped half-way (report marked incomplete), targets missed (no pass/fail on performance).

## What comes next
1. The frontend chat builds the Runs view (update 2).
2. The final test pass Humza asked for: the end-to-end test of `outage-formation` and `replay-tamper-forge`, then every scenario on one laptop with 10 nodes, and `scale-50` across laptops; fix what they show; decide OPEN-093.
3. Phase 8 (Android) needs a device and Android tooling; Humza decides when.

# Evaluation (phase 7)

Run metrics, scenarios and reports for the testbench. Plan: `docs/blueprints/07-evaluation.md`. Nothing here applies in production (no run folders are written there).

## Metrics (task 1) `dashboard/monitoring/metrics.py`
`compute(run_dir: Path) -> Metrics` reads **only** the run folder (`run.json`, `config.json`, `conditions.jsonl`, `events.jsonl`, optional `launcher.json` and `settlement.json`), so any past run can be analysed again. `Metrics.to_dict()` is what `metrics.json` holds. A missing folder or `run.json` raises `MetricsError`.
Every metric is `null` when the folder has no data for it; zero never stands for "no data". Targets are read from the run's own `config.json` (`performance.target_latency_ms`, `performance.max_bandwidth_mbps`, `sync.window_*_minutes`) and are shown beside the measurement, never as pass or fail.

| Field | Meaning (readings are provisional, see the open item) |
|---|---|
| `run_id`, `run_open`, `overrides_applied`, `conditions_recorded`, `notes` | which run, whether it was never stopped, the configuration overrides used, how many condition documents were recorded, and warnings such as skipped lines |
| `latency` | `{count, median_ms, p95_ms, max_ms, target_ms}` from `tx_decided.latency_ms`, once per `tx_id`. **`null` with a note while nodes send 0.0** [OPEN-093] |
| `decisions` | `{approved, rejected}` transactions decided, once per `tx_id` [OPEN-098] |
| `throughput` | `{decided, window_s: 10, peak_per_s, mean_per_s}` [OPEN-095] |
| `pool_formation_ms` | first outage in the recorded conditions to the first `election_result` [OPEN-096] |
| `failover_ms` | primary taken offline to the first `whiteboard_change` [OPEN-096] |
| `validator_replacement_ms` | validator taken offline to the first `role_assigned` validator on another node [OPEN-096] |
| `sync` | `{durations: [{node, ms}], max_ms, window_min_ms, window_max_ms}`: `REINTEGRATING` to `CENTRAL` on a node that was the primary, on its own clock |
| `bandwidth` | `{target_mbps, nodes: {address: {peak_mbps, mean_mbps}}, total: {peak_mbps, mean_mbps}}` [OPEN-095] |
| `rejections` | `{"<reason code>": count}` of rejected transactions (`{}` when everything was approved) |
| `interruptions` | `{count, recoveries_ms[], unrecovered}` [P-41] |
| `settlement` | the contents of `settlement.json` (`{settled, flagged}`) [OPEN-094] |

Tests: `tests/dashboard/test_metrics.py` (22; hand-made run folders with known answers; no database needed).

## Scenario format and runner (task 2) `dashboard/controls/scenarios/`
A scenario is JSON checked against `schema.json` (`load_scenario(path or dict)` raises `ScenarioError` naming every problem). Fields: `name` (letters, digits, `.`, `_`, `-`, up to 40), optional `description`, `nodes` (int), optional `overrides` (flat configuration keys), `steps`, optional `expect`.
Each step is `{"at_s", "action", "args"}`. `at_s` counts from the start of the run, or from the end of the most recent `wait_for`; between two waits the steps run in `at_s` order, and a `wait_for` runs after the steps listed before it [OPEN-097]:

| action | args |
|---|---|
| `conditions` | any of the master 11.5 keys; **patched** onto the current conditions [OPEN-097] |
| `tx` | `{from, to, amount}` (node indexes) |
| `load` | `{tps, seconds}` |
| `attack` | `{kind: replay\|tamper_h2\|forge_h3\|wrong_epoch, from, to}` [OPEN-097] |
| `credit` | `{address, amount}` |
| `kill_node` | `{node}`, or `{role: primary}`, or `{role: validator, percent}` (cumulative, rounded down); adds indexes to `offline_nodes` [OPEN-098] |
| `restore_node` | `{node}` or `{role: all}` |
| `wait_for` | `{condition: pool_formed\|all_central\|"decided >= N", timeout_s, poll_s?}` |

`expect` holds security assertions only: `{"rejected_reason_counts": {"bad_h2": ">=1"}}` (reason names of master 6.4, operators `>= <= == > <`).
Every node index must be below `nodes`; a bad index, an unknown field or a bad value stops the scenario **before anything is started or changed**.

`ScenarioRunner(api, run_dir).run(scenario, label=None) -> ScenarioResult` uses only the dashboard HTTP API (`DashboardApi(base_url, operator_token)`). Order: check the service is in testbench mode with no active run and that the launcher has `nodes` nodes; start a run labelled with the scenario name (or `--label`); perform the steps in `at_s` order at their times; stop the run; write `settlement.json` (when central answers), `metrics.json` and `report.md` into the run folder. A failed step, a `wait_for` timeout or an interrupt ends the scenario early: the run is still stopped and reported, marked **incomplete**.
`report.md` states the status, the conditions and overrides used (the run's own `config.json` and the scenario's request, with warnings for a mismatch), the measurements beside their targets (no verdict on performance), and the security expectations with PASS or FAIL. Metrics without data read "no data", not 0.

CLI: `bitmesh-dashboard run-scenario <scenario.json> [--label L]`, reading `BITMESH_OPERATOR_TOKEN`, `BITMESH_RUN_DIR` (the dashboard's run folder) and optionally `BITMESH_DASHBOARD_URL` (default `http://127.0.0.1:8200`). Exit codes: 0 complete and expectations met; 1 an expectation failed; 2 incomplete; 3 could not start.
Tests: `tests/dashboard/test_scenario_runner.py` (50; a fake dashboard API with a fake clock; the HTTP client against a mock transport; no database, no real service).
## Scenario set (task 3) `dashboard/controls/scenarios/*.json`
One file per row of proposal P-38 (the LoRa relay row belongs to phase 10). Every scenario with a pool starts with `wait_for all_central`, an outage (`central_reachable["*"]` false) and `wait_for pool_formed`, and carries the shortened timing `overrides` the node end-to-end test uses (the services must have been started with the same overrides; the report warns when they were not). Timings and amounts are experiment settings, not team decisions [OPEN-098].

| File | Nodes | What it does | Security expectation |
|---|---|---|---|
| `normal-load` | 10 | load 1, 2, 5, 10 tx/s for 20 s each | none |
| `outage-formation` | 10 | outage, pool, one transaction | none |
| `replay-tamper-forge` | 10 | replay, tampered h2, forged h3, wrong epoch | `bad_h2 >= 1`, `bad_signature >= 1` |
| `validator-failures` | 35 | load while up to 29 % then 40 % of the validators go offline | none |
| `whiteboard-failure` | 10 | the primary goes offline during a pool, then more load | none |
| `double-spend` | 10 | in-pool double spend; then two partitions that rejoin | `insufficient_balance >= 1` |
| `reconnection` | 10 | load in a pool, then central returns | none |
| `bandwidth` | 10 | 20 tx/s for 30 s | none |
| `scale-50` | 50 | 5 tx/s for 60 s on 50 nodes (several laptops) | none |

Tests: `tests/dashboard/test_scenarios_set.py` (33: each file validates, is named after its file, uses only real configuration keys, waits for its pool before acting, has the attack kinds and the 29 % / 40 % steps). These files were written before their tests, so the tests did not fail first. **None of the scenarios has been run against a real stack, and the end-to-end test the plan asks for is not written yet** (all tests are run last, at Humza's request).

## Run reports in the dashboard (task 4) [OPEN-099]
Backend: `RunStore.list()` and the extended `RunStore.get()` (`dashboard/controls/runs.py`), routes `GET /api/testbench/runs` and `GET /api/testbench/runs/{id}` (shapes in `docs/reference/dashboard.md`). The scenario runner leaves `scenario.json` (name, status, reason, steps done, expectations, warnings) next to `report.md` and `metrics.json`, which is how the list tells `complete` from `incomplete`.
Frontend: the Runs view (`frontend/system-status/Runs.tsx`) is the frontend chat's part and **not built yet**; see `docs/frontend-handoff-update-2.md`.
Tests: `tests/dashboard/test_run_reports.py` (7) and the `scenario.json` test in `tests/dashboard/test_scenario_runner.py`.


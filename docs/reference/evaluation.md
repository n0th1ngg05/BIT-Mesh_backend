# Evaluation (phase 7)

Run metrics, scenarios and reports for the testbench. Plan: `docs/blueprints/07-evaluation.md`. Nothing here applies in production (no run folders are written there).

## Metrics (task 1) `dashboard/monitoring/metrics.py`
`compute(run_dir: Path) -> Metrics` reads **only** the run folder (`run.json`, `config.json`, `conditions.jsonl`, `events.jsonl`, optional `launcher.json` and `settlement.json`), so any past run can be analysed again. `Metrics.to_dict()` is what `metrics.json` holds. A missing folder or `run.json` raises `MetricsError`.
Every metric is `null` when the folder has no data for it; zero never stands for "no data". Targets are read from the run's own `config.json` (`performance.target_latency_ms`, `performance.max_bandwidth_mbps`, `sync.window_*_minutes`) and are shown beside the measurement, never as pass or fail.

| Field | Meaning (readings are provisional, see the open item) |
|---|---|
| `run_id`, `run_open`, `overrides_applied`, `conditions_recorded`, `notes` | which run, whether it was never stopped, the configuration overrides used, how many condition documents were recorded, and warnings such as skipped lines |
| `latency` | `{count, median_ms, p95_ms, max_ms, target_ms}` from `tx_decided.latency_ms`, once per `tx_id`. **`null` with a note while nodes send 0.0** [OPEN-093] |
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
Each step is `{"at_s": seconds after the run starts, "action", "args"}`:

| action | args |
|---|---|
| `conditions` | any of the master 11.5 keys; **patched** onto the current conditions [OPEN-097] |
| `tx` | `{from, to, amount}` (node indexes) |
| `load` | `{tps, seconds}` |
| `attack` | `{kind: replay\|tamper_h2\|forge_h3\|wrong_epoch, from, to}` [OPEN-097] |
| `credit` | `{address, amount}` |
| `kill_node`, `restore_node` | `{node}`: adds or removes the index in `offline_nodes` |
| `wait_for` | `{condition: pool_formed\|all_central\|"decided >= N", timeout_s, poll_s?}` |

`expect` holds security assertions only: `{"rejected_reason_counts": {"bad_h2": ">=1"}}` (reason names of master 6.4, operators `>= <= == > <`).
Every node index must be below `nodes`; a bad index, an unknown field or a bad value stops the scenario **before anything is started or changed**.

`ScenarioRunner(api, run_dir).run(scenario, label=None) -> ScenarioResult` uses only the dashboard HTTP API (`DashboardApi(base_url, operator_token)`). Order: check the service is in testbench mode with no active run and that the launcher has `nodes` nodes; start a run labelled with the scenario name (or `--label`); perform the steps in `at_s` order at their times; stop the run; write `settlement.json` (when central answers), `metrics.json` and `report.md` into the run folder. A failed step, a `wait_for` timeout or an interrupt ends the scenario early: the run is still stopped and reported, marked **incomplete**.
`report.md` states the status, the conditions and overrides used (the run's own `config.json` and the scenario's request, with warnings for a mismatch), the measurements beside their targets (no verdict on performance), and the security expectations with PASS or FAIL. Metrics without data read "no data", not 0.

CLI: `bitmesh-dashboard run-scenario <scenario.json> [--label L]`, reading `BITMESH_OPERATOR_TOKEN`, `BITMESH_RUN_DIR` (the dashboard's run folder) and optionally `BITMESH_DASHBOARD_URL` (default `http://127.0.0.1:8200`). Exit codes: 0 complete and expectations met; 1 an expectation failed; 2 incomplete; 3 could not start.
Tests: `tests/dashboard/test_scenario_runner.py` (50; a fake dashboard API with a fake clock; the HTTP client against a mock transport; no database, no real service).


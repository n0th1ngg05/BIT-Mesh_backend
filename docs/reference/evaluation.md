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

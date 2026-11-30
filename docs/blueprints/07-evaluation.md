# Phase 7: Evaluation Implementation Plan

> **For agentic workers:** use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans, task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** repeatable scenarios that drive the testbench, compute the team's metrics, and write a report per run.
**Architecture:** scenario files and runner in `dashboard/controls/scenarios/`; metrics in `dashboard/monitoring/metrics.py`;
reports into the run folder; a Runs view in the System status section.
**Spec:** master 11.4–11.5, 12; baseline performance targets (200 ms, 10 Mbps, 50 nodes, 5–10 min sync);
proposals P-24, P-38, P-41.

## Global constraints
- Documentation: follow master section 14 after every task (reference documents) and at the end of the
  phase (`docs/build-log/phase-NN.md`, both READMEs, `modules.md`).
- A scenario is data (JSON), not code. The runner only uses dashboard APIs.
- Metrics are computed only from the run folder, so any past run can be re-analysed.
- Results state the conditions and overrides used, and label targets as targets.

## Review focus
- Scenario referencing node index 12 with 10 nodes: rejected before anything starts.
- Run with zero decided transactions: latency reported as "no data", not 0.
- Clock differences between laptops: latency uses one node's own send and decision times, never two clocks.
- A scenario stopped half-way: report generated with "incomplete" status.
- Targets missed: report shows measured vs target plainly; no pass/fail colour on non-security metrics.

---

### Task 1: Metrics

**Files:** `dashboard/monitoring/metrics.py`, tests with fixture run folders.

**Interfaces:** `compute(run_dir: Path) -> Metrics` with: transaction latency (median, p95, max) from the
sender's `tx_decided.latency_ms`; throughput (decided per second, rolling 10 s peak and mean); pool formation time
(outage condition time → `election_result`); failover time (primary offline → `whiteboard_change`); validator
replacement time; sync time (`REINTEGRATING` → `CENTRAL` on the primary); bandwidth (Δbytes / Δt per node and
total, peak and mean, compared with 10 Mbps); rejection counts by reason; interruptions count and recovery
times [P-41]; settlement outcome (settled / flagged) from central at run end.

- [ ] **Step 1:** Failing tests: each metric on a small hand-made run folder with known answers; empty data → `None`.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(eval): metrics`.

### Task 2: Scenario format and runner

**Files:** `dashboard/controls/scenarios/{runner.py,schema.json}`, CLI `bitmesh-dashboard run-scenario <file> [--label]`, tests.

**Format:** `{ "name", "nodes": int, "overrides": {…}, "steps": [ {"at_s": n, "action": "conditions"|"tx"|"load"|"credit"|"kill_node"|"restore_node"|"wait_for", "args": {…}} ], "expect": {…} }`.
`wait_for` conditions: `pool_formed`, `all_central`, `decided >= n`. `kill_node`/`restore_node` use `offline_nodes`.
The runner validates the file, checks the launcher has `nodes` nodes, starts a run, executes steps, stops the
run, computes metrics and writes `report.md` and `metrics.json`. `expect` holds security assertions only
(e.g. `"rejected_reason_counts": {"bad_h2": ">=1"}`).

- [ ] **Step 1:** Failing tests with a fake dashboard API: validation errors; timing of steps; report written on abort.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(eval): scenario runner`.

### Task 3: Scenario set

**Files:** `dashboard/controls/scenarios/*.json` — one per row of proposal P-38:
`normal-load.json`, `outage-formation.json`, `replay-tamper-forge.json` (implement the `POST /sim/attack` launcher route and the `POST /api/testbench/attack` dashboard route from master 11.4–11.5 in this task, with tests),
`validator-failures.json` (up to 29 % then 40 %), `whiteboard-failure.json`, `double-spend.json` (in-pool and two
partitions), `reconnection.json`, `bandwidth.json`, `scale-50.json` (50 nodes across laptops).

- [ ] **Step 1:** For each scenario a test that loads and validates it; an e2e test (feature `e2e`) runs
  `outage-formation` and `replay-tamper-forge` and checks their `expect` blocks pass.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(eval): scenario set`.

### Task 4: Reports in the dashboard

**Files:** `dashboard/controls/runs.py` (list/get reports), `frontend/system-status/Runs.tsx`, tests.

- [ ] **Step 1:** Failing tests: runs listed newest first; report metrics rendered; incomplete runs labelled.
- [ ] **Steps 2–4.** **Step 5:** Update `modules.md`; commit `feat(eval): run reports in dashboard`.

**Phase done when:** the phase build log and README updates (master 14.2) are committed, master 13 holds and every scenario runs end to end on one laptop with 10 nodes
(and `scale-50` across laptops), producing a report.

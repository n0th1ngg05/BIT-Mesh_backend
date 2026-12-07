# Frontend handoff, update 2: the Runs view (phase 7, task 4, frontend half)

Written 2026-12-08. It adds to `docs/frontend-handoff.md` and `docs/frontend-handoff-update-1.md`; the master blueprint wins over all three.
**This is a builder's working note, not a team decision.** Items marked [OPEN-xxx] are provisional readings by the backend builder.

## 0. Paste this into the frontend chat
> Update 2 from the backend chat. Read `C:\Users\humza\OneDrive\Desktop\Study\NTCC\app\backend\docs\frontend-handoff-update-2.md` completely, then `docs/reference/evaluation.md` and the "Run list and run reports" part of `docs/reference/dashboard.md`. Build the Runs view of the System status section (task 4 of `docs/blueprints/07-evaluation.md`, frontend half) with tests first, using the rules of the earlier handoff documents. Stop and ask me when they say to.

## 1. What to build
`frontend/system-status/Runs.tsx` (plus its test and a client function in `shared/`), shown inside System status in **testbench mode only** (production: the section already hides testbench things; show nothing, or the clean "not testbench" message the other pages use). Plan wording: *runs listed newest first; report metrics rendered; incomplete runs labelled.* Commit message: `feat(eval): run reports in dashboard` (in the `frontend` repository). Update `docs/reference/frontend.md`, and the frontend entries of `docs/modules.md` (your lines only). Use OPEN ids **100 and up** (the main chat now uses 093 to 099).

## 2. The data (all from `docs/reference/dashboard.md` and `docs/reference/evaluation.md`)
Operator token only (a viewer token gets 401: show the clear token message, as elsewhere). Testbench only (production: 403 `not_testbench`).
- `GET /api/testbench/runs` -> newest first (**use the served order, do not sort again**): `{id, label, mode, started_ms, stopped_ms, active, status, has_report}` plus `reason` (only when a scenario ended early). `status` is `running`, `complete`, `incomplete` or `manual`.
- `GET /api/testbench/runs/{id}` -> the same fields plus `events`, `conditions_recorded`, and:
  - `scenario`: `null` or `{name, status, reason, steps_done, steps_total, expectations: [{check, wanted, got, ok}], warnings: []}`
  - `report`: the text of `report.md` or `null`
  - `metrics`: `null`, or the object below.
- Metrics object (every value except the ids can be `null`, meaning **no data**; never show it as 0):
  `run_id, run_open, overrides_applied{key: value}, conditions_recorded, notes[]`,
  `latency {count, median_ms, p95_ms, max_ms, target_ms}`, `throughput {decided, window_s, peak_per_s, mean_per_s}`,
  `pool_formation_ms, failover_ms, validator_replacement_ms` (numbers or null),
  `sync {durations: [{node, ms}], max_ms, window_min_ms, window_max_ms}`,
  `bandwidth {target_mbps, nodes: {address: {peak_mbps, mean_mbps}}, total: {peak_mbps, mean_mbps}}`,
  `decisions {approved, rejected}`, `rejections {"<reason code>": count}` (an empty object means everything was approved), `interruptions {count, recoveries_ms[], unrecovered}`, `settlement {flagged, settled, source}`.
  Reason codes are the integers of master 6.4; you already have `reasonText`.

## 3. Rules that matter for this view (from the plan's review focus)
1. **Incomplete runs are labelled** `incomplete` visibly in the list and the detail, with the `reason` when there is one. `manual` means stopped by hand with no scenario; `running` is the open run.
2. **Targets are targets.** Show measured values beside `target_ms`, `target_mbps` and the sync window, labelled "target"; **no pass/fail, no red/green on latency, throughput, bandwidth or sync**. Only the scenario's security `expectations` carry a verdict (show `ok` as PASS or FAIL with `wanted` and `got`).
3. **No data is not zero**: `null` renders as "no data". Use the notes (`notes[]`, for example the one about latency) as given.
4. **State the conditions and overrides used**: show `overrides_applied`, `conditions_recorded` and the scenario `warnings`.
5. Pools, nodes and times: epoch milliseconds, as everywhere. Durations in the metrics are milliseconds.
6. Do not hard-code any target, window or scenario value; all come from the service.
7. The `report` text is Markdown. **No Markdown library may be added without asking Humza** [OPEN]: show it in a `<pre>` (or an own tiny renderer if you ask first) and record the choice as an OPEN item.
8. The list is loaded on opening and by a manual "refresh" button; no polling timer unless you record the interval as an OPEN item.

## 4. Tests to write first (Vitest, fixture JSON copied from the shapes above)
- runs appear in the served order and each shows its status label; an `incomplete` run shows its reason;
- the detail shows measured values with their targets and **no pass/fail wording or colour** on performance rows;
- a `null` metric reads "no data" (not "0"); `rejections: {}` reads "none";
- expectations show PASS / FAIL; warnings and overrides are shown;
- 401 and 403 `not_testbench` answers show the existing clear messages.

## 5. Not available (do not build against it)
No route lists scenario files or starts a scenario: scenarios run from the command line (`bitmesh-dashboard run-scenario <file>`). The Runs view only shows runs. The existing `POST /api/testbench/runs {start|stop}` controls (your Simulation section) are unchanged.
**The scenarios have not been run against a real stack yet** (Humza asked for all tests last); do not claim the view was checked with real report data. Say so in your build log.

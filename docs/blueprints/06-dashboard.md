# Phase 6: Dashboard Implementation Plan

> **For agentic workers:** use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans, task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** the dashboard service (telemetry intake, live state, central proxy, testbench controls, run
recording) and the frontend with its six sections.
**Architecture:** FastAPI service in `dashboard/` (monitoring = state and views, controls = actions);
React + TypeScript + Vite frontend in `frontend/` with `shared/` shell and one folder per section.
**Spec:** `00-master-blueprint.md` sections 3, 9.3, 11.3–11.6, 12; project brief (dashboard purposes).

## Global constraints
- Documentation: follow master section 14 after every task (reference documents) and at the end of the
  phase (`docs/build-log/phase-NN.md`, both READMEs, `modules.md`).
- The frontend talks only to the dashboard service. The service never writes balances, votes or transactions;
  review decisions and test credits are forwarded to the central server, which performs them.
- Viewer token: read only. Operator token: actions. Node token: telemetry only.
- Production: every `/api/testbench/*` route returns 403 `not_testbench`; the frontend hides the Simulation section
  and shows a "PRODUCTION" banner; testbench shows a "TESTBENCH — simulated" banner on every page.
- Values changed by test overrides are labelled "override" wherever shown.

## Review focus
- Telemetry from an unknown node token or malformed JSON: 401 / 422, nothing stored.
- Dashboard restarted during a run: state rebuilds from the run's `events.jsonl`; the run stays open.
- Central server down: central pages show "central unreachable" with last-known time instead of failing.
- 50 nodes sending telemetry every second: live view stays responsive (server pushes at most 4 updates/s, coalesced).
- Operator approves a review that the central server rejects (409): the UI shows the central server's reason.

---

### Task 1: Service skeleton, auth and mode gating

**Files:** `dashboard/app.py`, `dashboard/controls/auth.py`, `tests/dashboard/test_auth.py`.

**Interfaces:** `create_app(config, mode, central_client, state, run_store) -> FastAPI`; `main()` on port 8200;
dependency `require(role: "viewer"|"operator"|"node")`; `GET /api/status` → `{mode, nodes, pools, central_reachable, run_active}`.

- [ ] **Step 1:** Failing tests: token roles; testbench routes 403 in production; status shape.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(dashboard): service skeleton and auth`.

### Task 2: Telemetry intake and live state

**Files:** `dashboard/monitoring/{intake.py,state.py}`, tests.

**Interfaces:** `POST /api/telemetry` validates against `contracts/schema/telemetry.schema.json`;
`LiveState.apply(event)` maintains: nodes (last heartbeat, mode, roles, battery, central reachability, bytes),
pools (members, roles, primary, backups, formation time), elections, transactions (last 5,000; decided, latency,
votes), sync progress, interruptions, suspicious events. Nodes silent for 10 s are shown "unreachable".
Read routes of master 11.4 serve from `LiveState`; audit and reviews are proxied from central.

- [ ] **Step 1:** Failing tests: feeding the sample events produces the expected pool, election and transaction views; stale node marked unreachable.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(dashboard): telemetry intake and live state`.

### Task 3: Central proxy

**Files:** `dashboard/monitoring/central_client.py`, `dashboard/controls/reviews.py`, tests with a stub central.

**Interfaces:** `CentralClient(base_url, admin_token)` with `status()`, `audit()`, `reviews()`, `decide_review(id, action, notes, operator)`,
`credit(address, amount)`; 2 s timeouts; `GET /api/central/status` returns last success time when down.

- [ ] **Step 1:** Failing tests: proxied lists; 409 passed through with reason; central down handled.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(dashboard): central proxy and review actions`.

### Task 4: Testbench controls and run recording

**Files:** `dashboard/controls/{testbench.py,runs.py}`, tests.

**Interfaces:** `GET/PUT /api/testbench/conditions` (validated JSON of master 11.5; served to nodes);
`POST /api/testbench/transactions` and `/load` forward to the launcher control API (`BITMESH_CONTROL_URL`,
default `http://127.0.0.1:8300`); `POST /api/testbench/credit`; `POST /api/testbench/runs {"action":"start"|"stop","label"}`;
run folder `BITMESH_RUN_DIR/<UTC timestamp>-<label>/` with `config.json` (merged config and overrides),
`conditions.jsonl` (every change), `events.jsonl` (all telemetry), `launcher.json` (copied from launcher).

- [ ] **Step 1:** Failing tests: invalid conditions 422; run files created; condition changes recorded; restart rebuilds state from an open run.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(dashboard): testbench controls and run recording`.

### Task 5: Live push

**Files:** `dashboard/monitoring/live.py`, tests.

**Interfaces:** WebSocket `/api/live?token=…`; on connect sends a full snapshot, then coalesced diffs at most every 250 ms:
`{"type":"snapshot"|"diff","section": "...", "data": …}`.

- [ ] **Step 1:** Failing tests: snapshot first; burst of 100 events within 250 ms yields one diff.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(dashboard): live updates`.

### Task 6: Frontend shell

**Files:** `frontend/package.json`, `vite.config.ts`, `tsconfig.json`, `index.html`,
`frontend/shared/{main.tsx,App.tsx,api.ts,live.ts,auth.tsx,layout.tsx,ModeBanner.tsx}`, tests `frontend/shared/*.test.tsx`.
(Initialise the frontend Git repository first if it does not exist.)

**Interfaces:** `api.get<T>(path)`, `api.post<T>(path, body)` adding the bearer token; `useLive(section)` hook;
token entry screen storing the token in memory (sessionStorage optional, try/catch); routing to the six sections.

- [ ] **Step 1:** Failing tests (Vitest + Testing Library): banner shows mode; Simulation link hidden in production; API adds token.
- [ ] **Steps 2–4:** `npm test` fail → implement → pass. **Step 5:** Commit `feat(frontend): shell`.

### Task 7: Monitoring sections

**Files:** `frontend/{pools-nodes,elections-voting,transactions-sync,security-audit,system-status}/index.tsx` and tests.

| Section | Shows |
|---|---|
| Pools & nodes | Pools with member count, formation time, primary/backups; node table (mode, role, battery, central reachability, last seen) |
| Elections & voting | Each election: role list, scores, ballots agreement; per transaction: votes yes/no with reasons |
| Transactions & sync | Live transaction feed (approved/rejected, latency); sync progress per pool; settled/flagged counts |
| Security & audit | Suspicious events, failed authentication, audit log from central; review queue with approve/reject/hold (operator) |
| System status | Central reachability, mode, overrides in force, run status |

- [ ] **Step 1:** Failing component tests rendering each section from fixture snapshots (taken from Task 2 test output).
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(frontend): monitoring sections`.

### Task 8: Simulation section

**Files:** `frontend/simulation/{index.tsx,ConditionsForm.tsx,TxForm.tsx,LoadForm.tsx,RunControls.tsx}`, tests.

Controls: central reachable (all / per node), delay, jitter, loss, partitions (drag nodes into groups or a
text list), offline nodes, battery per node, single transaction, load (tps, seconds), credit, run start/stop.

- [ ] **Step 1:** Failing tests: forms send the exact JSON of master 11.5; disabled with a message when the service reports production.
- [ ] **Steps 2–4.** **Step 5:** Update `modules.md`; commit `feat(frontend): simulation controls`.

**Phase done when:** the phase build log and README updates (master 14.2) are committed, master 13 holds and a full testbench session (central, launcher with 10 nodes,
dashboard, `npm run dev`) shows an outage, pool formation, transactions and reintegration live.

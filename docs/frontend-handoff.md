# Frontend handoff: build the BIT-Mesh dashboard in a separate chat

Written 2026-12-07 after phase 4. Purpose: a second chat can build the frontend (phase 6, tasks 6–8) and stay in step with the main chat that builds the backend.
Everything here points at files that already exist; where this document and the blueprints disagree, `docs/blueprints/00-master-blueprint.md` wins.
**This document is a builder's working note, not a team decision.**

---
## 0. Paste this to start the other chat
> You are continuing the BIT-Mesh project (NTCC research project: hybrid central/decentralised blockchain transaction system) as the **frontend builder**.
> Read `C:\Users\humza\OneDrive\Desktop\Study\NTCC\app\backend\docs\frontend-handoff.md` completely before doing anything, then follow it.
> Your job is phase 6 tasks 6, 7 and 8 of `docs/blueprints/06-dashboard.md`. Stop and ask me whenever that document says to.
(The other chat works through the connected folder with the device tools; if you see no folder tools, add the `NTCC` folder with "Add folder" in the Claude desktop app first.)

---
## 1. What the project is, in four lines
- BIT-Mesh: while the central server is reachable everything goes through it; during an outage nodes form an elected local **pool** that approves transactions by validator voting; afterwards the pool reintegrates (phase 5).
- Built phase by phase (1→11) from locked blueprints in `backend/docs/blueprints/`. Phases 1–4 are done (contracts, rule crates, central server, node runtime + testbench launcher). The next backend phase is 5 (sync); phase 6 is the dashboard service **and** this frontend.
- The frontend is a **monitoring and research-simulation dashboard** for the team. It is **not** the user-facing mobile app (that is phase 8, Android only).
- It must let the team: monitor pools and nodes; see validator elections and votes; watch approvals, rejections and sync; review suspicious activity and audit logs; see central connectivity; and, in testbench mode, set conditions (outages, delay, loss, partitions, battery, offline nodes), send transactions and load, run attacks, credit accounts and start/stop recorded runs.

## 2. Folders and who owns what
| Path (under `C:\Users\humza\OneDrive\Desktop\Study\NTCC\app`) | What | Git |
|---|---|---|
| `backend/` | everything backend **and all documents** (`backend/docs`) | repository, commit locally only, never push unless Humza asks |
| `backend/dashboard/` | Python dashboard service (phase 6 tasks 1–5, **main chat builds it**) | in backend repo |
| `frontend/` | the Vite project you build | **no repository yet**: task 6 says initialise one first |
| `backend/docs/` | blueprints, decisions, open items, reference, build logs, threat model | in backend repo |

Rule: all documents live under `backend/docs`. There are exactly **two** READMEs: `backend/README.md` and `frontend/README.md`. Do not create others. Project name is **BIT-Mesh**.

## 3. Read these first, in this order
1. `docs/blueprints/00-master-blueprint.md` (wins every conflict): sections 2 (stack), 3 (layout), 9.3 (environment variables and ports), 11.3–11.6 (dashboard interfaces), 12 (production vs testbench), 13 (definition of done), 14 (documentation rules).
2. `docs/blueprints/06-dashboard.md`: the plan you execute (tasks 6, 7, 8) and its global constraints and review focus.
3. `docs/open-items.md` (skim; especially OPEN-036, OPEN-059, OPEN-061), `docs/modules.md` (frontend entries), `docs/change-process.md`, `docs/decisions/` (0001–0003).
4. `docs/reference/operations.md` and `installation.md` (how things start; frontend section).
5. `backend/contracts/schema/telemetry.schema.json` and `backend/contracts/test-vectors/telemetry-samples.json` (the event shapes the dashboard will receive).
6. `frontend/README.md` (current: folders only).
Also read the Claude **Project** description and instructions ("Decentralized Transaction System using Blockchain") and the team documents in the Project; the decisions folder is the agreed record.

## 4. Locked and open, for the frontend
- **Stack (master section 2): Node.js 20+, Vite, React, TypeScript, Vitest (+ Testing Library).** It is marked proposal **P-36** and **OPEN-036 is still open** (the frontend README still says "framework undecided"): build with the master's stack, state the open item in your build log, and **do not add any other library** (router, state manager, chart library, CSS framework) without asking Humza and recording it as an OPEN item. Routing and charts: plain React and SVG/CSS unless approved.
- **Layout (master section 3):** `frontend/shared/` (shell, API client, live connection, auth, layout) and one folder per section: `pools-nodes/`, `elections-voting/`, `transactions-sync/`, `security-audit/`, `system-status/`, `simulation/`. Files `package.json`, `vite.config.ts`, `index.html`, `tsconfig.json` at `frontend/`. Do not rename or add top-level folders.
- **The frontend talks only to the dashboard service** (port 8200), never to central (8100), nodes or the launcher control API (8300). It never writes balances, votes or transactions. Review decisions and credits are forwarded by the service.
- **Tokens:** viewer = read only, operator = actions. Held in memory (sessionStorage optional, always inside try/catch). Never commit a token. WebSocket `/api/live?token=…`.
- **Modes:** production → hide the Simulation section, show a "PRODUCTION" banner; testbench → "TESTBENCH — simulated" banner on every page. Values changed by test overrides are labelled "override" wherever shown. `/api/testbench/*` returns 403 `not_testbench` in production; the UI must show that cleanly.
- **Ports:** central 8100, dashboard 8200, control 8300, nodes 9000+, frontend dev server 5173.
- **Interfaces (master 11.4):** read `GET /api/status`, `/api/pools`, `/api/pools/{id}`, `/api/nodes`, `/api/elections`, `/api/transactions`, `/api/sync`, `/api/audit`, `/api/reviews`, `/api/central/status`; live `WS /api/live`; operator `POST /api/reviews/{id}/decision`; testbench-only `GET/PUT /api/testbench/conditions`, `POST /api/testbench/transactions|load|attack|credit|runs`, `GET /api/testbench/runs/{id}`. Conditions JSON is in master 11.5 and the forms must send exactly that.
- **GAP to respect:** the master gives these **routes** but not the **response JSON shapes** (the plan only describes what the views contain). Do not invent shapes. The main chat publishes them in `docs/reference/dashboard.md` while building dashboard tasks 2–5. If you reach task 7 before that file has them, build only the shell (task 6) with typed placeholders, record an `OPEN` item, and tell Humza; do not guess.

## 5. How we work (standing rules; same as the backend chat)
1. **Phase/task discipline:** execute `06-dashboard.md` tasks 6, 7, 8 in order. Exact file paths, names and signatures. One commit per task, message exactly as the plan says (`feat(frontend): shell`, …).
2. **Test first:** write the failing test, run it and **watch it fail (RED)**, implement, see it pass. Use `npm test` (Vitest). Never claim a RED you did not see; disclose in the build log any task where tests came after the code (we did this honestly in phases 2–4).
3. **Never hard-code parameters** (timeouts, thresholds, counts). Values come from the service; anything the UI itself needs (like the 250 ms live coalescing, the 10 s "unreachable" rule) is the service's, not yours.
4. **Never change** master sections 3–12, message fields, settings keys or the layout without a decision record in `docs/decisions/` (next number 0004) **and Humza's approval**. Never invent behaviour for an open item: record it as `OPEN-xxx` or show "undecided".
5. **Distinguish** confirmed decisions / open questions / new proposals in everything you write (project rule). Tag code or docs with `[P-xx]` / `[OPEN-xxx]` where they apply. No `TODO` without an OPEN or P tag. No secret in Git.
6. **Documentation (master 14):** after every task update `docs/reference/frontend.md` (sections, what each shows, how it gets data, how to run and test) and commit it with that task's code. At phase end write `docs/build-log/phase-06-frontend.md` (what was built, commits, test commands with counts, choices made, known limits, what comes next), update `frontend/README.md` (install, run, test, build, which sections work) and the frontend entries in `docs/modules.md`. Never document something as working unless a test or run shows it. Run every command you document before you commit it. Write for a teammate who has not seen the code.
7. **Stop and ask Humza** when: the plan and master disagree; something needed is unspecified and a wrong guess matters (for example the response shapes); a locked item would change; a test keeps failing after real investigation; a step needs hardware, an account or a purchase; you want a new library. Then wait.
8. **After the work:** report commits, test commands and results, choices you made, and anything you stopped on. Then wait for Humza's go-ahead; do not start another task.
9. Commit locally; **never push**. Commits end with the attribution lines your own system reminder gives you (your session link, not the main chat's).

## 6. Working with the main chat at the same time (avoid collisions)
- **The main chat builds the dashboard service** (tasks 1–5) and later backend phases. You build tasks 6–8. Do not edit `backend/dashboard/`, `backend/central/`, `backend/node/` or `backend/contracts/`. If you need a change there, write it as an OPEN item and tell Humza.
- **Shared files in `backend/docs`:** `open-items.md`, `modules.md`, `README.md`. Edit only your own lines (frontend entries; your OPEN items). **Use OPEN IDs 080–099 for frontend items** (the main chat uses 063–079). Never reuse an ID.
- **Git in `backend/`:** the main chat's helper `gc.sh` runs `git add -A`, which would sweep up the other chat's unfinished files. **Never use `git add -A` in `backend`.** Stage only your files by path (`docs/reference/frontend.md`, `docs/build-log/phase-06-frontend.md`, your lines in shared files) and commit those. Pull nothing, push nothing. If `git status` shows files you did not write, leave them alone.
- **The frontend repository** (`frontend/`) is yours alone: `git init` there first (task 6), set `user.name BIT-Mesh-builder`, `user.email builder@bitmesh.local` for commits, add a `.gitignore` containing `node_modules/` and `dist/`.
- The `frontend/` folder is on OneDrive: keep `node_modules` out of sync trouble. If `npm install` is slow, fails, or deletes are refused ("Operation not permitted"), do not improvise: try `device_request_delete_permission` once if a delete is genuinely needed, otherwise tell Humza.

## 7. Tools and environment (this is the "which plugins to call" part)
- **Shell:** use `mcp__remote-devices__device_bash` for all file and shell work. The folder is mounted in a Linux VM at `$HOME/mnt/NTCC/app`. Each call is a fresh shell, **at most 180 s**; background processes die when the call ends (use `timeout`, run the dev server only briefly). Do **not** use the cloud Read/Write/Edit/Bash tools on those paths. Edit files with a short Python read-modify-write, never by retyping from truncated output; **never open a file for writing before reading it** (we truncated a file that way once).
- **Node:** v22 and npm are at `/usr/bin`. Install with `cd frontend && npm install` (or `npm ci` once a lock exists); commit `package-lock.json`. Disk space on the VM has filled twice during Rust builds; check `df -h $HOME` before big installs.
- **Python for tests of the service** (only if you need to start it): `$HOME/bitmesh-venv/bin/python`; database tests use `tools/with-postgres.sh`. Not needed for pure frontend tests.
- **Skills to call with the Skill tool (in this order of use):**
  1. `superpowers:using-superpowers` (start of chat).
  2. `superpowers:executing-plans`: run `06-dashboard.md` tasks 6–8 inline, with a ledger and one commit per task. (The plan header says subagent-driven is recommended; Humza chose inline in the backend chat; keep inline unless he says otherwise.)
  3. `superpowers:test-driven-development` before each task; `superpowers:systematic-debugging` for any failing test; `superpowers:verification-before-completion` before saying a task or phase is done.
  4. `anthropic-skills:frontend-design` for layout, typography and visual choices **inside the locked stack** (it must not add libraries). `dataviz` for charts and status tiles (draw with SVG/CSS; a charting library needs approval).
  5. Browser check: preferred browser is the **built-in browser** (load the `built-in-browser` skill first). The Vite server runs inside the VM, so the browser on Humza's computer may not reach it; if it cannot, say so, rely on Vitest, and ask Humza to run `npm run dev` on his own machine and report what he sees. Do not claim a visual check you did not do.
  6. At phase end `superpowers:requesting-code-review` (use the Agent tool with a fresh reviewer if offered, otherwise self-review and say so).
- **Connectors / plugins:** none are needed for this work. If a task seems to need one, run `SearchMcpRegistry` first, do not assume. No Claude Science plugin (not scientific work).
- **Task list:** keep a task list widget (TaskCreate/TaskUpdate) for every task; last item is checking the work (run the tests, run the commands you documented).
- **Memory/Projects:** the chat is attached to the Project; project memory holds the team roles and stack decisions. Only write to the Project when producing something durable that belongs with its docs.

## 8. Order of work and what "done" means
1. **Task 6, shell** (can start now, no backend needed): `package.json`, Vite, TypeScript config, `shared/` (API client adding the bearer token, `useLive(section)` hook, token entry screen, layout, mode banner, routing to six sections). Tests: banner shows mode; Simulation link hidden in production; API adds the token.
2. **Task 7, monitoring sections** (needs the response shapes in `docs/reference/dashboard.md`): the five sections in the table of `06-dashboard.md`; tests from fixture snapshots (the samples in `telemetry-samples.json` are the events; the shapes of `/api/*` are the main chat's).
3. **Task 8, simulation section:** forms send exactly the master 11.5 JSON; disabled with a message in production.
4. **Review focus to test deliberately:** central down → pages show "central unreachable" with last-known time instead of failing; operator approves a review and central answers 409 → the UI shows central's reason; 50 nodes sending every second → the live view stays responsive (server sends at most 4 updates/s; your side must not re-render the whole page per message); bad or missing token → clear message, nothing stored; override values are labelled.
5. **Phase done (master 13 + 14):** `npm test` green, no hard-coded parameters, `docs/reference/frontend.md`, `docs/build-log/phase-06-frontend.md`, `frontend/README.md`, `modules.md` updated; and, when the dashboard service exists, a full testbench session (central, launcher with 10 nodes, dashboard, `npm run dev`) shows an outage, pool formation and transactions live. If the service is not ready, say that this last check is **not yet done**.

## 9. Current state of the backend (so you do not assume)
- Done and tested: contracts, rule crates, central server (PostgreSQL, enrolment, certificates, normal-mode transactions, read/admin API), node runtime and the testbench launcher with control API (`bitmesh-node`, `BITMESH_MODE=testbench BITMESH_SIM_NODES=10`). End-to-end test: real central + ten nodes, outage via conditions, one pool, approved transaction.
- **Not built yet:** the dashboard service (`backend/dashboard/`), sync and reintegration (phase 5), Android, attestation, relay.
- Open items that touch you: OPEN-036 (frontend stack still a proposal), OPEN-059 (telemetry extra fields), OPEN-061 (launcher/control API readings). Threat model draft: `docs/threat-model.md`.
- Performance targets are unmeasured; do not display or claim targets as achieved.

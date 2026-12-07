# Phase 4 build log: node runtime

Plan: `docs/blueprints/04-node-runtime.md`. Built 2026-12. Status: **done, waiting for Humza's go-ahead for phase 5**.

## What was built
- SQLite node store (`storage`), central link and enrolment client (`sync`), libp2p transport, secure channel and testbench condition layer (`network`).
- Pool state machine (`pool`), whiteboard primary/backups/failover (`whiteboard`), audit records and telemetry (`audit`).
- Node runtime: pool formation, key grant, transactions, failover, validator replacement (`app/runtime.rs`, `app/roles/*`).
- Testbench launcher and control API (`app/launcher.rs`, `app/control_api.rs`), end-to-end test (`app/tests/e2e.rs`, feature `e2e`).
- Reference: `docs/reference/node.md`. Open items OPEN-053 to OPEN-062.

## Commits (oldest first)
ea5bede storage; b682838 central link; 8fa123f libp2p transport; 7083bff secure channel; 86d9db4 condition layer; 738d457 pool state machine;
02ac5db whiteboard; b3b41da audit and telemetry; 8c05017 runtime; 08bdf91 runtime failover and integration tests; f999156 launcher and control API;
then the commit with the end-to-end test, clock fix in the central link and launcher introductions.

## Test results (final run)
| Command (from `app/backend`) | Result |
|---|---|
| `cargo test --workspace` | 262 passed, 0 failed |
| `BITMESH_PYTHON=$HOME/bitmesh-venv/bin/python bash tools/with-postgres.sh cargo test -p bitmesh-app --features e2e --test e2e` | 1 passed (about 14 s) |
| `tools/with-postgres.sh python -m pytest` | 442 passed |
| `python tools/check_deps.py` | `check_deps: ok` |

Definition of done: the e2e test runs the testbench launcher with ten nodes against a real central server; an outage set through the conditions forms one pool and `/sim/tx` returns approved, seq 1.
It runs the launcher's library code in-process, not the `bitmesh-node` binary by hand.

## Rulings the builder made (the blueprint is silent; Humza and the team should review)
See OPEN-053 to OPEN-062 in `docs/open-items.md`. The main ones: gossip travels on the discovery topic before a pool id exists and is republished every `repeat_ms`;
validators vote before the primary receives the consensus request, so early votes are held; the launcher introduces every node pair and runs all-pairs handshakes;
a node cannot send to itself over the real network (OPEN-062); certificate times are checked against the clock read after the reply (OPEN-061).

## Honest notes (not strict test-first)
- Task 3: no clean RED run (compile failure first). Task 4: network tests came after the implementation (the authentication part had a RED). Task 5: poll tests written with the implementation.
- Tasks 7 and 8: the RED was a compile failure only. Tasks 9 and 10: the tests were written after the implementation.
- Earlier phases: Phase 2 Task 8 (Python `crypto.py`) had no clean RED; Phase 3 Task 4 had no separate RED.
- No whole-branch review by a separate reviewer has been run yet.
- The e2e test failed twice for reasons found by investigation (a sender with a consensus role, clock sampled before the reply); it has passed on the runs since the fix, but it has not been run many times to measure flakiness.
- Humza still needs to review the team proposals document.

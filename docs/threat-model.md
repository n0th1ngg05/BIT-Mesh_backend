# Threat model (working draft)

**Status: a builder's proposal, not a team decision.** Nothing here changes the locked design. It lists what could go wrong, what in the design is meant to
stop it, and whether any test or measurement shows it yet. The last column is only filled in where a test exists; "not yet" means nothing has shown it.
Each phase adds rows and results. Rows marked OPEN point at `docs/open-items.md`. Performance targets are unmeasured.

## Scope and assumptions (to be agreed by the team)
- Central server: trusted to issue certificates and balances correctly. If it is compromised, the trust chain fails (out of scope, to be stated in the paper).
- Network: attacker can delay, drop, replay and forge messages, but cannot break the signature scheme.
- Devices: ordinary phones may be slow, offline or run by a dishonest owner. Hardware attestation is `not_built` until phase 9, so a rooted or cloned device is not yet resisted.
- Pool: validators are chosen by election; how many dishonest validators the pool tolerates is **not yet measured** (approval rule: A = 70% of V + 1, master 8.2).

## Table
| # | Attacker or fault | What the design does about it | Evidence so far | Planned evidence |
|---|---|---|---|---|
| 1 | Central unreachable | Nodes probe, gather, elect a pool and continue (master 8.1) | Phase 4 end-to-end test: outage through conditions, one pool of 10, approved tx (`tests/e2e.rs`) | Measure time to pool and approval latency under loss and delay |
| 2 | Primary or validator goes silent | Heartbeats, backup failover, validator replacement (master 8.4) | Runtime tests in `pool_flow.rs` (failover, replacement) | Failure at every role during load |
| 3 | Replayed transaction | Nonce and decision lookup; a replay returns the existing decision, a same-nonce variant is refused with reason 4 (OPEN-060) | Runtime integration test | Run through `/sim/attack` kind `replay` against 10 nodes |
| 4 | Tampered or forged transaction or vote | Signature and proof checks (`tamper_h2`, `forge_h3`) | Unit tests in transaction and consensus crates | Run through `/sim/attack` and record results |
| 5 | Message from a wrong epoch | Epoch check (`wrong_epoch`) | Unit tests only | Run through `/sim/attack` |
| 6 | Unknown sender flooding gossip | Frames dropped unless the sender key is known (master 6.1) | Network tests | Flood test with counters |
| 7 | Dishonest validators (collusion) | Threshold of A approvals; **not a proven Byzantine protocol** | Not yet | Sweep 0..V dishonest validators; report the limit. Small pools (V=3) are the weak case |
| 8 | Double spend across two pools or after reintegration | Pool lock, balance certificates, reservations | Not yet (reintegration is phase 5) | Two-pool partition test; conflicting balances at merge |
| 9 | Cloned, rooted or replayed device state | Hardware attestation (phase 9) | Not built; production refuses simulated attestation | Attestation tests on real hardware |
| 10 | Clock skew between devices and central | Certificate time checks; node reads its clock after the reply (OPEN-061) | One failure found and fixed; no skew tolerance specified | Skew sweep; decide tolerance with the team |
| 11 | Node sending to itself over the real network | Not handled (OPEN-062) | Found by the end-to-end test | Decide: short-circuit self-addressed envelopes or forbid |
| 12 | Peers cannot find each other in real life | Testbench introduces all pairs; production mechanism unspecified (OPEN-061) | Not yet | Real-device discovery test |
| 13 | Scale (100 or 1,000 nodes) | Not designed or tested for | Only 10-node tests | Gossip volume, election cost and decision latency by size |
| 14 | Compromised central or issuer key | Out of scope; key rollover exists (phase 3) | Rollover test keeps old leaves valid | State as an assumption in the paper |

## Rule for adding rows
A row's evidence column may name only a test that exists and passes, or a measured run with its command and result. Anything else stays "not yet".

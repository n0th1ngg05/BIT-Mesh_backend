# Open Items

Nothing here may be filled in by code or assumption. To close an item, follow `change-process.md`.

**Working answers:** decision 0002 adopts the proposals in `proposals/2026-11-30-gap-proposals.md` as the
working design for building, pending team review. Every item below stays open until the team rules on it;
code implementing a working answer is tagged with its proposal number (`[P-xx]`).

## Discrepancies and ambiguities
| ID | Item |
|---|---|
| OPEN-001 | Validator share: an old matrix note says 25%. Both baseline documents read the current decision as 30%; the old note still needs reconciling. |
| OPEN-002 | Whiteboard holders: 20% relayers, or one voted primary plus 10% keeping the same record? Relationship unstated. |
| OPEN-003 | Whiteboard data: summary entries only, or access to complete transaction details? |
| OPEN-004 | Backup whiteboards counting votes: proposed only ("maybe"). |
| OPEN-006 | Four factors (processing power, battery, reliability, security): used for validator selection, vote weight, or both? The transcript question was mainly about voting. Is the 70% a headcount or weighted? |

## Pool and roles
| ID | Item |
|---|---|
| OPEN-005 | Election/selection algorithm, scoring formula and factor weights. |
| OPEN-007 | Rounding of role shares and thresholds for uneven pool sizes. |
| OPEN-008 | Role of the remaining 50% of nodes. |
| OPEN-009 | Number of nodes (n) needed to form a pool; waiting period before pinging. |
| OPEN-010 | Overall node-to-node interaction and information-transmission algorithm. |
| OPEN-011 | Synchronisation between whiteboard copies. |

## Blockchain, transactions and consensus
| ID | Item |
|---|---|
| OPEN-012 | Block structure and formation; mapping of Ethereum/Bitcoin reference parts. |
| OPEN-013 | Transaction ordering. |
| OPEN-014 | Block-level finality and formal finality of intermediate states. |
| OPEN-015 | Double-spend prevention across disconnected partitions. |
| OPEN-025 | Balance updates after approval, copy consistency, and fund reservation inside one pool. |
| OPEN-026 | Vote timeouts; loss of a validator or whiteboard; what the threshold is then counted against. |
| OPEN-027 | Transaction processing in normal (central) mode. |
| OPEN-028 | Account creation and opening balances. |
| OPEN-029 | Account identity: IP address, key, or something else. |

## Networking and security
| ID | Item |
|---|---|
| OPEN-016 | Which parts of RLPx and BIP324 are used; handshake and routing details; fit with libp2p, QUIC and TCP. |
| OPEN-030 | Message formats and schemas (including SSZ layouts and Snappy settings). |
| OPEN-017 | 3-way hashing: equations, key allocation, mapping to three keys, reconstruction. Technical concern raised by Claude: hashes are one-way, so "decrypting" their output does not work as described. |
| OPEN-018 | What the rotating hash and HMAC cover; how ChaCha20 is applied. |
| OPEN-019 | Device-to-device encryption, key exchange, provisioning, key rotation, platform key handling. |
| OPEN-020 | Sender hardware identity verification, attestation, integrity during transmission; exact use of hardware security per platform. |

## Raised in the decision matrix, no recorded decision
| ID | Item |
|---|---|
| OPEN-031 | Clock synchronisation and drift tolerance (affects the 60-second hash). |
| OPEN-032 | First-time trust setup for a new node. |
| OPEN-033 | Fake-node (Sybil) resistance. |
| OPEN-034 | Security threat model: what is in and out of scope. |

## Hardware, storage and software
| ID | Item |
|---|---|
| OPEN-021 | Hardware acceleration; CPU and battery minimums. |
| OPEN-022 | Storage engine for phones, validators, whiteboards and central server. |
| OPEN-023 | Roles of Swift, Flutter, Kotlin and C; meaning of the "one central software" decision. (Python/Rust split: see decision 0001.) |
| OPEN-035 | ESP32 relay firmware language, and how LoRa links carry the chosen network stack. |
| OPEN-036 | Dashboard frontend framework, service interface and access rules. |

## Synchronisation, performance and test mode
| ID | Item |
|---|---|
| OPEN-037 | Connection strength/reliability thresholds; sync batching, order, retries, partial failure. |
| OPEN-024 | Throughput (TPS) target: left as "depends". |
| OPEN-038 | Test cases, measurements, acceptance procedure, test hardware, result storage. |
| OPEN-039 | How multiple nodes are launched for a test run. |
| OPEN-040 | How the dashboard and test mode observe or control nodes, including without central connectivity. |
| OPEN-041 | Whether network interruptions/reconnections may be shown live or kept in test results (they are excluded from audit logging). |

## Team notes outside the baseline (not decisions)
| ID | Item |
|---|---|
| OPEN-042 | Matrix notes absent from both baseline documents: "Neural Networks Based Mesh - Done", bit-switching, "break and reconstruct", transformer LLM, BitTorrent for large files, BFT consensus. Dropped or missed? |
| OPEN-043 | Mizan's notes describe a different design (provisional local commit, delta sync, automatic reversal, SQLite/JSON, Raspberry Pi, FLRC). Prameya's notes propose BFT with a two-thirds quorum. Neither is adopted. |

## Raised while building phase 2 (gaps the blueprint leaves; working rulings in `build-log/phase-02.md`, not team decisions)
| ID | Item |
|---|---|
| OPEN-044 | Block details: what the block hash covers, height and previous hash of the first block, when the first block interval starts, what the Merkle leaves are. |
| OPEN-045 | Certificate time rule: issuer certificates last 30 days and device certificates 365; a leaf is checked against the issuer window at its own issue time, so it outlives its issuer certificate. Is that intended? |
| OPEN-046 | Scoring and election details: reliability formula, score of a simulated or unknown attestation, median RTT definition, battery eligibility rule, and what a pool does when too few members are eligible. |
| OPEN-047 | Ledger edge cases: what a replica does with a certified approved decision it cannot apply, and whether a newer balance certificate may replace balance and nonce mid-session. |

| OPEN-048 | Which key signs the central server's reply envelopes. The master names none; the build signs with the current issuer key (sender = address of that key). Needs a team decision. |
| OPEN-049 | How "connection closed with code 2" (master 11.2) maps to WebSocket: code 2 is illegal, so the build sends `ErrorMsg{2}` then closes with 4002. Needs confirmation. |
| OPEN-050 | Central transaction details the master leaves open: whether `timestamp_ms` is checked centrally (not applied now; reason 8 is unused), whether rejected submissions are stored (not stored now), and whether a device may ask for another account's balance certificate (refused now). |
| OPEN-051 | Review decisions: the master gives the route and body but not what an approval, rejection or hold does to funds, nor whether a decided review can be changed. The build records the operator's choice only (state, notes, operator, time, audit row) and answers 409 for a review that is no longer open; fund movement waits for phase 5. |
| OPEN-052 | Values of `my_txs.status` and `direction` are not listed in the master. The build stores free text for status and `sent`/`received` for direction until the team lists them. |
| OPEN-053 | Phase 4 plumbing the master leaves open: where the shared traits `Clock`, `NetError` and `CentralLink` live (put in `contracts`); how long a central WebSocket request may take (no setting; 10 s default in code); TLS for the central link (only `http`/`ws` now; production needs `https`/`wss` before real use). |
| OPEN-054 | Phase 4 network details the master leaves open: the `Network` trait (master 11.1) has no way to join or leave a gossip topic, so a separate `TopicControl` trait exists; QUIC is only a second listener (TCP carries dialling), no rule says which transport a node should prefer; mDNS discovery is built but not proven in the testbed VM (tests use bootstrap dialling); `register_peer` records addresses only, the caller dials; gossip limits (transmit size, heartbeat 700 ms) are code defaults, not settings. |
| OPEN-055 | Phase 4 secure-channel wire details the master leaves open (7.2 gives keys and handshake, not framing): every request-response body starts with a kind byte (0 plain, 1 sealed, 2 sealed-after-time-rekey); only `SessionHello` may travel plain; the three hello messages run as two request-response round trips (hello 1 → hello 2, hello 3 → empty ack); the time rekey is signalled by kind 2 and applies to both directions; one request is outstanding per peer so counters stay in order, and any lost frame, failed decrypt or timeout closes the session and the next request re-handshakes; a session ends when the last connection to the peer closes; control gossip is dropped unless its sender has a session; the HKDF transcript is the same bytes as the signed hello transcript. Also: gossip itself is not encrypted by the channel (libp2p's own encryption only), so gossip carries nothing secret. `NetConfig::new` now needs the node's own certificates and the two `channel.*` settings. `bitmesh-auth` gained `Ephemeral` and `hello_transcript` (additive). |
| OPEN-056 | Condition layer semantics the master leaves open (11.5 gives the JSON only): delay/jitter apply to outgoing traffic only, replies are not delayed again; a lost or partitioned request returns `Timeout` at once; nodes in different listed partition groups are cut off, a node in no group is unaffected; an offline node is also cut off from central; `central_reachable` per-node entry beats `"*"`, missing means reachable; `battery` is read by the runtime, not the layer; the central link is not delayed. `poll_conditions` takes no `node_index` (plan had one; indexes are inside the JSON) and the dashboard route `/api/testbench/conditions` with a bearer token does not exist until phase 6, so the poller is tested against a stub. `loss_pct` is read as 0–100, `min`-clamped. |
| OPEN-057 | Pool state machine readings where master 8.1 is silent (all marked `[OPEN-057]` in `pool/src/state.rs`): loss reports are kept in CENTRAL and PROBING and counted only if they arrived within one `pool.probe_seconds` before PROBING began or later; a central check in FREEZING, ELECTING or REINTEGRATING does nothing (no row); POOLED stability counts only successful checks under `sync.stable_rtt_ms` inside the window, a failure or slow check starts the count over; an election needs more than `election.agreement_percent` percent of members on *my* role-list hash; the first ballot of a member stands; after a failed election the settle timer waits for `MeasurementsRefreshed`; if the role sizes cannot be filled (`NotEnoughEligible`) the node gathers again; the production cap is applied when the settle period ends and a node cut by it gathers again; gathering again after any failure uses a fresh minimum/maximum window; the runtime must feed my own `CapabilityReport` and `RoleBallot` back as events because gossip does not echo them. Also open: the control topic is named by the pool id, which is only known once the member set is agreed, yet `MemberSetAnnounce` and `RoleBallot` are control messages (master 6.5): which topic carries them before the pool id is agreed is undecided (the machine hands the runtime the pool id computed from its current set). |
| OPEN-058 | Whiteboard readings where master 6.2/8.3/8.4 are silent (marked in `whiteboard/src`): `ConsensusRequest{tx_id, sender}` carries no `SignedTx`, but the primary must put the transaction in `Decision` and learn the receiver, so the runtime supplies the `SignedTx` it holds in the event (nothing new on the wire; how the primary gets the transaction body is undecided); the directory entry format and what the primary does with it are not specified (stored and replicated as opaque bytes, kind 1); backups are listed best first and that order is the failover rank (the master says "highest-ranked live backup" but not where the rank is kept); a backup that finds no live backup left only audits; a backup acts as primary in place after takeover and does not announce `RoleChange` twice; a validator with no stand-by left is only reported in telemetry; the decision recipients are validators, backups, sender and receiver, never the primary itself; a block that fails verification on a backup is audited as `suspicious` but does not trigger failover (only a failed decision recount does); a decision in flight when the primary fails is lost and the sender must ask again; the primary never numbers a transaction twice (a repeated request gets the old decision); `Whiteboard::cut_block` needs the key store, so the machine returns `BuildBlock` and the runtime calls it.
| OPEN-059 | Telemetry details the master leaves open (11.3 fixes only `tx_decided`): the extra fields of other kinds are the ones in `telemetry-samples.json` (`mode_changed{from,to}`, `role_assigned{role}`, `election_result{validators,relayers}`, `vote_cast{tx_id,approve}`, `block_created{height,decisions}`, `sync_progress{acked_height}`, `suspicious{detail}`); `whiteboard_change`, `node_joined`, `node_left` carry an optional `detail`. Which telemetry kinds also become audit records is not stated: the build maps node_joined, node_left, election_result, vote_cast, tx_decided (approved/rejected), suspicious, whiteboard_change and sync_progress to the matching master 6.4 kind and never audits heartbeat, mode_changed, role_assigned, block_created or network interruptions [P-41]. `AuditLog::record` has no time argument in the plan; it stamps the record from the node `Clock`. The HTTP sink sends at most 500 events per request (a full queue in one body can be refused as too large) and keeps unsent events for the next second.

| OPEN-060 | Node runtime readings where master 8 and 11 are silent (marked `[OPEN-060]` in `app/src`): before a pool id is agreed there is no control topic, so `MemberSetAnnounce` and `Ballot` travel on the discovery topic; gossip keeps no history, so reports and the member set are republished every `repeat_ms` (code default 1000 ms, no setting) while GATHERING/FREEZING, and a ballot is republished the same way while ELECTING and POOLED so a node that elects late can still reach agreement; the `Remeasure` action only makes the next tick feed `MeasurementsRefreshed` (no round-trip times are measured yet, reports carry none); `bench_score` is fixed at 1000 and battery comes from a closure in `NodeDeps` (an extra field beyond the plan); a member enters POOLED at its own moment, so a backup's heartbeat clock starts one `election.ballot_seconds` after it pooled (the primary's own starts at once) to keep a backup from failing over from a primary that is still electing; master 8.4 says a validator that is "unreachable" is replaced but not how the primary finds out, so the primary also sends each heartbeat straight to every validator and a failed send is the signal; `PoolKeyGrant` is retried to each member until it answers ok (120 tries, one per `repeat_ms`); validators vote before the sender's `ConsensusRequest` reaches the primary, so the primary keeps early votes per tx id (at most 1024 ids, 64 votes each) and tallies them when the request arrives; a replay of a decided transaction returns the decision that already exists and nothing is applied twice, while a same-nonce variant is rejected with reason 4; the sender's `TxRequest` also goes to the primary (see OPEN-058) and decision fan-out uses `send` (reply `ErrorMsg` code 0); late joiners (`MemberJoined`) are not built; `StartReintegration` only emits telemetry (sync is phase 5), so nodes stay pool-locked; whiteboard state is not restored after a restart beyond the next sequence number. Undecided: the node database path (master 10.1 says `<address>/node.db`, the plan's launcher task says `node-<i>`), TLS for the central link, QUIC versus TCP preference. |
| OPEN-061 | Launcher and control API readings where master 9.3 and 11.5 are silent (marked `[OPEN-061]`): `GET /sim/load` exists beside `POST /sim/load`; `from`/`to` of `/sim/tx` are node indexes; attack kinds `replay`, `tamper_h2`, `forge_h3`, `wrong_epoch` are built as pool-transaction variants; the launcher makes its own run folder `BITMESH_RUN_DIR/<UTC>/launcher.json` (the dashboard writes events and metrics from phase 6); credit goes straight to the central admin route (the dashboard route is not used until phase 6); `BITMESH_NODE_TOKEN`, `BITMESH_OPERATOR_TOKEN` and `BITMESH_CENTRAL_ADMIN_TOKEN` are required; the control API binds 127.0.0.1; central stamps `valid_from` with its own clock, so a node whose clock runs slower fails certificate checks (no skew tolerance is specified; the node now reads its clock after the reply); gossip from an unknown sender is dropped (master 6.1), so the launcher introduces every pair and runs all-pairs `establish` before the nodes start (how real devices meet is unspecified); gather minutes are read as float (the examples use 0.5); central port 8100 is a constant in `central/app.py`. |
| OPEN-062 | A node cannot send to itself over the real network (`no known peer`): a primary or validator that is also the sender of a transaction fails its own `send`. The in-memory network does not show this. Undecided whether the runtime should short-circuit self-addressed envelopes; the e2e test uses a sender with no consensus role. |
| OPEN-063 | Node sync readings where master 6.2/8.5 are silent (marked `[OPEN-063]`): a batch holds whole blocks only (a block above `sync.batch_decisions` goes alone); `SyncComplete.final_height` is the last block height; audit records are sent with the batch whose last block time covers them, the rest with the last batch; a refused message from central is not retried but a dropped connection is, after `repeat_ms`; the node's own transactions are stored with free-text status `pending`/`approved`/`rejected` (OPEN-052); a warning audit and `Suspicious` telemetry appear after 10 minutes of sync (the master gives no limit); the balance certificate is refreshed every `repeat_ms` while REINTEGRATING. |
| OPEN-064 | `in_pool = false` is ambiguous before central has locked the pool (central locks at the first batch): a pool that never uploaded looks the same as one already settled. Reading used: a node treats `false` as settled once it has seen `true` during this reintegration, or after two `stable_window`s; a backup (or promoted backup) starts the chain upload after one window if the lock was not seen. A pool whose primary and backups are all gone, or which finishes faster than one refresh, may upload twice (central intake is idempotent). Ruling by Humza needed whether central should lock members at pool formation instead. |
| OPEN-065 | Which validator set or primary was in force for a decision or block: a `RoleChange.seq` counts entries of the whiteboard log, a decision's `seq` counts transactions, so the two cannot be compared. Reading used (central `verify.py`, marked `[OPEN-065]`): the elected role list is version 0, each accepted role change adds a version, and along the chain the version used may only move forward (a decision or block is checked against the first version, not earlier than the previous one, that verifies). A replaced validator's vote on a later decision is therefore accepted if the earlier set still verifies it. A real order (for example the block height at which a change took effect inside `RoleChange`) would need a contract change. |
| OPEN-066 | Central intake readings where master 8.5 and 10.2 are silent: `devices` stores no revocation time, so "not revoked before `formed_ms`" cannot be checked; a member that is revoked now is accepted and an audit row `suspicious` is written (a rule that rejected it would strand an honest pool); central has no block table, so the hash of each stored block is kept in `audit` rows of kind `sync_block` `{height, hash}` and `pools.last_height` is the acknowledged height; a member already locked to another pool keeps that lock (audit row `member_locked_elsewhere`); an upload for a pool whose replay is complete is acknowledged and ignored. |
| OPEN-067 | `DeviceHistory` has no defined effect in master 8.5: central compares each decision with the stored chain and writes an audit row (`history_matches` / `history_unmatched`); history never creates transactions or moves money, and central does not re-check `h2`/`h3` of pool transactions (it trusts the validators' vote certificate). Undecided whether a transaction that only a device holds (decided but never in an uploaded block) should reach a review. |
| OPEN-068 | Replay readings where master 8.5 is silent (marked `[OPEN-068]`): "session" for `ledger.offline_cap` is the pool session, counted per sender over applied decisions only; the check order is unknown account, same account, zero amount, nonce, balance, cap (the first failure is the review reason); a hold is placed on the receiver only if the receiver sent an approved decision later in the same pool, and only after the replay, so it does not change that replay; holds lower the spendable balance everywhere (a held amount is not spendable); the plan names `replay_pool(conn, pool_id, now_ms)`, the built function also takes `config` (and optionally `records`). |
| OPEN-069 | Review action readings where master 8.5 and plan task 4 are silent (marked `[OPEN-069]`): `hold` closes the review (a held review cannot be approved or rejected later; the phase 3 API test already expected 409 after `held`) and sets the transaction `held` without creating a hold if none exists; `approve` applies the transfer without a nonce check (the nonce was the reason it was flagged) and sets `last_nonce` to the larger value, and refuses with `Insufficient` when balance minus holds is short, mapped to HTTP 422; the API accepts both spellings of the action; `open_review` and `decide` take `now_ms` (the plan signatures have none). Undecided: whether a held review should be reopenable. |

## Raised while building the frontend (phase 6 tasks 6–8; OPEN 080–099 belong to the frontend builder; working rulings in `reference/frontend.md`, not team decisions)
| ID | Item |
|---|---|
| OPEN-080 | Build tooling the master stack line ("Node.js 20+, Vite, React, TypeScript, Vitest [P-36]") implies but does not name: `@vitejs/plugin-react` (JSX in Vite), `jsdom` (Vitest browser-like environment), `@testing-library/react`, `@testing-library/jest-dom`, `@testing-library/user-event` (the handoff names Testing Library), the `@types/*` packages for React and Node (the dev proxy reads `BITMESH_DASHBOARD_URL`). Dev-only; no runtime library beyond `react` and `react-dom`. No router, state manager, chart library or CSS framework is used. Needs Humza's confirmation (OPEN-036 still open). |
| OPEN-081 | How the UI learns whether a token is viewer or operator is not specified (master 11.4 gives routes only). The shell does not hide operator actions by role; the service enforces roles and the UI shows its 401/403 answer. Needs a decision if the UI should grey out operator controls for a viewer. |
| OPEN-082 | Response JSON shapes of the `/api/*` read routes are not in the master. Only `GET /api/status` is named in the plan (`{mode, nodes, pools, central_reachable, run_active}`, field types not given). The shell relies on `mode` only. Task 7 waits for `docs/reference/dashboard.md`. |
| OPEN-083 | How a live `diff` message merges into the last `snapshot` of its section is not specified (plan task 5 gives only `{"type","section","data"}`). The live store keeps the latest message per section as received and does not merge. |
| OPEN-084 | Reconnection of the live WebSocket after a drop is not specified. The shell shows the connection state (`closed` / `connecting` / `open`) and does not reconnect automatically, because a retry delay would be a parameter the UI would have to invent. |

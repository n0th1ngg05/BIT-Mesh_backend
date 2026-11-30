# Phase 4: Node Runtime Implementation Plan

> **For agentic workers:** use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans, task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** a runnable `bitmesh-node` that enrols with the central server, detects an outage, forms a pool,
elects roles, runs transactions with validator approval and a whiteboard, produces blocks, records audit
events and sends telemetry; plus the testbench launcher with simulated nodes, conditions and control API.
**Architecture:** pure state machines (`pool`, `whiteboard`) driven by a per-node async runtime in
`bitmesh-app`; I/O crates (`storage`, `network`, `sync`, `audit`) behind master 11.1 traits.
**Spec:** `00-master-blueprint.md` sections 4, 6.5, 7.2, 8.1–8.4, 9, 10.1, 11, 12.

## Global constraints
- Documentation: follow master section 14 after every task (reference documents) and at the end of the
  phase (`docs/build-log/phase-NN.md`, both READMEs, `modules.md`).
- `pool` and `whiteboard` expose `step(state, event, now_ms) -> (state, Vec<Action>)` and do no I/O.
- Timers are events (`Tick{now_ms}`) so tests control time with a `ManualClock`.
- Every node in a launcher process has its own data folder, keys, ports and runtime task.
- Telemetry failures never stop a node (log and drop).

## Review focus
- Central server unreachable at startup in testbench: the launcher retries enrolment every 5 s and says so; it does not exit.
- A node restarted mid-pool (same data folder): resumes POOLED with stored roles and pool key, fetches missed decisions.
- Primary whiteboard killed during a vote: backup takes over; the pending transaction is decided once, never twice.
- Partition splits a pool into two halves: the half without the primary cannot approve anything; no ledger divergence.
- `BITMESH_SIM_NODES=0` or a non-number: launcher exits with a clear error.

---

### Task 1: Node storage

**Files:** `node/crates/storage/src/{lib.rs,sqlite.rs,schema.sql}`, tests.

**Interfaces:** `NodeStore` trait with: `get_kv/put_kv(key, &[u8])`, `load_accounts() -> Vec<(Address, AccountState)>`,
`save_account(addr, &AccountState)`, `put_decision(&Decision)`, `decisions_from(seq) -> Vec<Decision>`,
`put_block(&Block)`, `blocks_from(height) -> Vec<Block>`, `mark_blocks_acked(up_to)`,
`put_my_tx(tx_id, direction, status, &SignedTx)`, `my_txs() -> Vec<MyTx>`,
`upsert_directory(&DirectoryResult)`, `lookup_directory(addr)`, `append_audit(&AuditRecord)`,
`audit_from(id) -> Vec<(u64, AuditRecord)>`, `put_replica(seq, kind, bytes)`, `replica_from(seq)`.
`SqliteStore::open(path) -> Result<Self>` (WAL mode, creates schema of master 10.1).

- [ ] **Step 1:** Failing tests: round trip for every method; reopen keeps data; WAL enabled.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(storage): sqlite node store`.

### Task 2: Central link

**Files:** `node/crates/sync/src/{lib.rs,central_link.rs}`, tests with an `axum` stub server.

**Interfaces:** `WsCentralLink::new(base_url, ks: Arc<dyn KeyStore>)` implementing `CentralLink`
(health via `GET /health` with 2 s timeout; `call` over one persistent WebSocket, reconnecting on failure);
`enrol(link, ks, attestation, evidence) -> EnrolResponse` (fetches challenge first);
`refresh_balance(link, ks) -> BalanceCertResponse`.

- [ ] **Step 1:** Failing tests: health ok/timeout; call round trip; reconnect after server restart; enrol flow against stub.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(sync): central link and enrolment client`.

### Task 3: libp2p network

**Files:** `node/crates/network/src/{lib.rs,swarm.rs,codec.rs,topics.rs,events.rs}`, tests.

**Interfaces:** `Libp2pNetwork::start(cfg: NetConfig, ks: Arc<dyn KeyStore>) -> (Self, Receiver<NetEvent>)` implementing `Network`.
`NetConfig { listen_port, enable_quic: true }`. Behaviour: TCP + Noise + Yamux; QUIC used only by
mDNS/identify/peer exchange (master 3.2 decision): discovery protocols bound to the QUIC listener; request-response
`/bitmesh/rr/1` and gossipsub bound to TCP connections. Address→PeerId map maintained from verified
`CapabilityReport`s and `DirectoryResult`s. `NetEvent`: `PeerDiscovered`, `Gossip{topic, env}`,
`Request{from, env, reply}`, `PeerLost`.
Byte counters per transport for telemetry.

- [ ] **Step 1:** Failing tests (two and three in-process nodes on localhost): discovery finds peers; gossip
  delivered to subscribers only; request returns response; envelope with bad signature dropped before reaching `NetEvent`.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(network): libp2p transport`.

### Task 4: Secure channel on the wire

**Files:** `node/crates/network/src/channel.rs`, tests.

**Interfaces:** request-response payloads to a peer flow through a `Session` established on first contact
with protocol `/bitmesh/channel/1` (master 7.2) using `bitmesh_auth::channel`. `Network::session_mac_key(peer)`
returns the session `mac`. Time-based rekey via a per-session timer (`channel.rekey_seconds`).

- [ ] **Step 1:** Failing tests: handshake completes and both sides report the same mac key; message
  before handshake is rejected; peer presenting a revoked or expired certificate is refused; tampered
  ciphertext closes the session; rekey after N messages keeps traffic flowing.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(network): secure channel`.

### Task 5: Condition layer (testbench)

**Files:** `node/crates/network/src/conditions.rs`, `node/crates/app/src/conditions_poll.rs`, tests.

**Interfaces:** `ConditionedNetwork<N: Network>` wrapping any `Network` with `Conditions` (master 11.5):
delay + jitter, loss (seeded RNG), partitions (drop between groups), offline nodes (drop all);
`ConditionedCentral<C: CentralLink>` that fails health and calls when `central_reachable` is false for the node.
`poll_conditions(dashboard_url, token, node_index) -> Conditions` every second; missing dashboard → last value.
Production never constructs these wrappers.

- [ ] **Step 1:** Failing tests: partitioned peers cannot exchange; loss 100% drops all; delay measured ≥ configured;
  central unreachable flips health to error; construction in production mode returns an error.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(network): testbench condition layer`.

### Task 6: Pool state machine

**Files:** `node/crates/pool/src/{lib.rs,state.rs,events.rs}`, tests.

**Interfaces:** `PoolParams` (from config keys of master 8.1); `PoolState` (master 8.1 states with data:
reports, member set, ballots, roles, pool id, pool-locked); `PoolEvent`: `Tick`, `CentralCheck{ok, rtt_ms}`,
`LossReport{from}`, `Report(SignedCapabilityReport)`, `MemberSet(Vec<…>)`, `Ballot{from, hash}`,
`MeasurementsRefreshed`, `SyncFinished`, `BalanceCertInPoolFalse`.
`Action`: `PublishLoss`, `PublishReport`, `PublishMemberSet`, `PublishBallot(hash)`, `EnterPool(RoleList)`,
`StartReintegration`, `ReturnCentral`, `Audit(kind, detail)`, `Telemetry(event)`.
The state keeps every signed `RoleBallot` envelope received; `EnterPool` carries them for `PoolInfo.ballots`.
`pub fn step(state, event, now_ms, params) -> (PoolState, Vec<Action>)`; election via `bitmesh_consensus`.

- [ ] **Step 1:** Failing tests: one test per transition row in master 8.1, plus: more than
  `production_max_nodes` reports → top-scored only; ballot from a non-member ignored; central back during
  GATHERING → CENTRAL with `ReturnCentral`; testbench min members honoured.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(pool): mode state machine`.

### Task 7: Whiteboard state machine

**Files:** `node/crates/whiteboard/src/{lib.rs,directory.rs,primary.rs,backup.rs,failover.rs}`, tests.

**Interfaces:** `WhiteboardState` for role primary or backup; events: `ConsensusRequest`, `Vote(SignedVote)`,
`DeadlineTick`, `DirectoryRegister`, `ReplicaAck`, `Heartbeat`, `ValidatorUnreachable{addr, since_ms}`,
`MemberJoined`; actions: `SendDecision{to: Vec<Address>, decision}`, `Replicate(ReplicaUpdate)`,
`Publish(TimeBeacon|Heartbeat|RoleChange)`, `BuildBlock`, `Audit`, `Telemetry`.
Uses `bitmesh_consensus::Tally`, `bitmesh_ledger::BlockBuilder`, sequence numbers, replication log with gap detection.
Every signed `RoleChange` envelope is kept (replicated) for `PoolInfo.role_changes`.
Backups: recount each decision; mismatch → `Audit(suspicious)` + `Failover`. Failover rule master 8.4.

- [ ] **Step 1:** Failing tests: tally deadline vs early decision; decision goes to validators, backups,
  sender and receiver only; replication gap triggers re-send; heartbeat loss → highest-ranked live backup
  promotes itself; validator unreachable for the configured time → `RoleChange` with top standby; a
  transaction is never assigned two sequence numbers across failover (backup resumes from replicated seq).
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(whiteboard): primary, backups, failover`.

### Task 8: Audit and telemetry

**Files:** `node/crates/audit/src/{lib.rs,audit.rs,telemetry.rs,http_sink.rs}`, tests.

**Interfaces:** `AuditLog::record(kind, pool_id, subject, detail) -> AuditRecord` (kinds of master 6.4 only);
`TelemetryEvent` enum serialising to the JSON schema; `HttpTelemetrySink::new(url, token)` batches every second,
bounded queue (drops oldest beyond 10,000); `NullSink` for production until observers exist.

- [ ] **Step 1:** Failing tests: each event kind serialises to JSON accepted by the schema (compare with
  `contracts/test-vectors/telemetry-samples.json` field names); network interruptions produce telemetry but no audit record [P-41].
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(audit): audit records and telemetry`.

### Task 9: Node runtime

**Files:** `node/crates/app/src/{lib.rs,runtime.rs,roles/{client.rs,validator.rs,whiteboard.rs,relayer.rs}}`, tests `node/crates/app/tests/pool_flow.rs`.

**Interfaces:** `pub struct NodeDeps { clock, keys, network, central, store, telemetry, config, mode, index: Option<usize> }`;
`pub async fn run_node(deps, shutdown: CancellationToken) -> Result<()>`;
`pub struct NodeHandle` with `submit_tx(receiver, amount) -> TxOutcome`, `status() -> NodeStatus`.
Runtime loop: enrol if no certificate → refresh balance certificate (every `certs.balance_refresh_seconds` and
after each transaction) → central health checks → feed `pool::step` → on `EnterPool` start role tasks:
client (send path, master 8.3 steps 1–3), validator (checks + `Ledger`, step 4), whiteboard (Task 7),
relayer (directory answers). Pool key: primary seals grants; members open them. Restart resumes from storage.
Central mode: `submit_tx` sends `CentralTxSubmit`; refused while pool-locked [N-01].

Tests use `FakeCentral` (in-process `CentralLink` using `TestIssuer`) and `ManualClock`/real time with
shortened config.

- [ ] **Step 1: Failing integration tests** with 10 in-process nodes:
  `pool_forms_after_outage`, `tx_approved_by_more_than_70_percent`, `replayed_tx_rejected`,
  `second_tx_while_pending_rejected`, `insufficient_balance_rejected`, `validator_failure_replaced`,
  `primary_failure_fails_over_without_double_decision`, `partition_without_primary_cannot_approve`,
  `restart_resumes_pool`, `pool_locked_node_refuses_central_tx`.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(app): node runtime`.

### Task 10: Launcher, control API and run recording

**Files:** `node/crates/app/src/{main.rs,launcher.rs,control_api.rs,run_recorder.rs}`, tests.

**Interfaces:** `main`: read mode; production → exit with `not built: production nodes run on Android
(phase 8)` (laptops cannot pass production enrolment). Testbench → `BITMESH_SIM_NODES` nodes, each `SoftwareKeyStore`,
data folder `BITMESH_DATA_DIR/node-<i>`, port `BITMESH_LISTEN_PORT + i`, condition wrappers, HTTP telemetry,
enrolment via central with attestation 0, and credit request `testbench.initial_balance` through the dashboard
or directly via central admin when the dashboard is absent.
Control API on `BITMESH_CONTROL_PORT` (testbench only): `POST /sim/tx`, `POST /sim/load`, `GET /sim/nodes`.
Run recorder: when the dashboard starts a run, nodes' events are also written by the dashboard (phase 6); the
launcher writes `launcher.json` (node indexes, addresses, ports) into the run folder.

- [ ] **Step 1:** Failing tests: argument and env validation (Review focus); control API returns 404 in
  production; `/sim/tx` returns the decision; e2e test (feature `e2e`, needs running central + PostgreSQL):
  10 nodes enrol, outage via conditions, pool forms, `/sim/tx` approved.
- [ ] **Steps 2–4:** run `cargo test --workspace` and `cargo test -p bitmesh-app --features e2e` → PASS.
- [ ] **Step 5:** Update `modules.md`; commit `feat(app): testbench launcher and control api`.

**Phase done when:** the phase build log and README updates (master 14.2) are committed, master 13 holds and, with central running,
`BITMESH_MODE=testbench BITMESH_SIM_NODES=10 bitmesh-node` forms a pool after an outage set through conditions
and approves transactions submitted through `/sim/tx`.

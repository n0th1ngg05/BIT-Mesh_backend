# Node crates

The Rust workspace (`Cargo.toml` at `app/backend`) has one crate per module of master section 4.
Package names are `bitmesh-<folder>`. At this point every crate is an empty skeleton that only declares
the dependencies master section 4 allows; behaviour arrives in the phases named in
[modules.md](../modules.md).

| Folder | Package | Allowed BIT-Mesh dependencies |
|---|---|---|
| `contracts/rust` | `bitmesh-contracts` | none |
| `node/crates/auth` | `bitmesh-auth` | contracts |
| `node/crates/transaction` | `bitmesh-transaction` | contracts, auth |
| `node/crates/consensus` | `bitmesh-consensus` | contracts, auth |
| `node/crates/ledger` | `bitmesh-ledger` | contracts, auth, transaction, consensus |
| `node/crates/pool` | `bitmesh-pool` | contracts, consensus |
| `node/crates/whiteboard` | `bitmesh-whiteboard` | contracts, auth, consensus, ledger |
| `node/crates/storage` | `bitmesh-storage` | contracts |
| `node/crates/network` | `bitmesh-network` | contracts, auth |
| `node/crates/sync` | `bitmesh-sync` | contracts, auth, ledger, storage |
| `node/crates/audit` | `bitmesh-audit` | contracts |
| `node/crates/app` | `bitmesh-app` (library `bitmesh_app`, binary `bitmesh-node`) | all except `ffi` |

`bitmesh-ffi` is added in phase 8. The binary `bitmesh-node` currently does nothing and exits 0.
Tests: `python -m pytest tests/test_repo_rules.py` checks the dependency table (see [operations.md](operations.md)).

## `bitmesh-auth` (phase 2, in progress)
Modules `keys`, `sign`, `envelope`, `standins`; see [security.md](security.md). Dependencies on crates:
`p256`, `sha2`, `hkdf`, `hmac`, `chacha20poly1305`, `x25519-dalek`, `rand`, `ethereum_ssz`, `thiserror`.
The trait for the random source is `rand::Rng` (the name `RngCore` in the blueprint is called `Rng` in rand 0.10).

## `bitmesh-transaction` (phase 2 task 4) [P-17, P-18, P-27]
Pure crate. `build_tx(ks, receiver, amount, nonce, now_ms, pool, rotation_s)` signs a `TxBody` (H3) and, with
`pool = Some((pool_key, pool_id))`, adds H2; with `None` (central mode) H2 is 32 zero bytes and is ignored.
`check_stateless(tx, sender_cert, pool, now_ms, params)` returns the first failing `Reason`, in master 8.3 order:
H3 against the sender certificate (also fails if the body's sender is not the certificate's address) → `BadSignature` (1);
H2, pool mode only → `BadH2` (2); `|timestamp − now| > clock.max_offset_ms` → `StaleTimestamp` (8) (exactly at the limit passes);
sender = receiver → `SameSenderReceiver` (11); amount 0 → `ZeroAmount` (12).
Not done here: H1 (network layer owns session keys), the certificate chain (`auth::certs`), and the stateful
reasons 4, 5, 6, 7, 9 (ledger). `StatelessParams { max_offset_ms, rotation_s, epoch_tolerance }` come from
`clock.max_offset_ms`, `auth.hash_rotation_seconds`, `auth.epoch_tolerance`.
Tests: `cargo test -p bitmesh-transaction` (11 tests in `tests/check.rs`: one per reason, central and pool success, check order).

## Consensus rules (`bitmesh-consensus`, Phase 2)

Pure functions, no I/O; every parameter is passed in (from `config/baseline.toml` and `config/working.toml`).

- `role_sizes(n, &RoleParams) -> RoleSizes {v, r, b, approvals}`: V = max(min validators, ceil(30·N/100)), R = ceil(20·N/100), B = ceil(10·N/100) kept below R, approvals A = floor(70·V/100)+1 (strictly more than 70 %). With `testbench_small`, V and R are at least 1.
- `rank(candidates, pool_id, &Weights, &RoleParams) -> Vec<Ranked>`: four factors (reliability, processing, battery, security) min-max scaled to 0..1 (all equal gives 1.0 each), weighted [P-05]. Order of input does not matter; ties break by SHA-256(address ‖ pool_id) ascending. `eligible` means battery at or above both the stand-by and role thresholds.
- `assign_roles(ranked, pool_id, sizes, &RttMatrix) -> Result<RoleList, ConsensusError>`: best V eligible are validators, the next up to R eligible are relayers; the relayer with the lowest (lower) median RTT reported by peers is primary (nobody measured = worst; ties keep the better rank); backups are the next relayers by rank, at most B and never all relayers. Fewer than V+1 eligible members returns `NotEnoughEligible` rather than guessing.
- `standby(ranked, roles)`: eligible ordinary members by rank. `role_list_hash(roles)`: SHA-256 of the SSZ role list (the ballot value).
- `Tally`: counts each validator's first valid vote only; ignores non-validators, forged votes, key/address mismatches and votes for another transaction. Approved at A yes votes, rejected once no votes exceed V−A, missing votes count as no at the deadline. The first outcome is final; later votes are still recorded.
- `verify_vote_certificate(decision, roles, keys, approvals) -> Result<bool, ConsensusError>`: ignores non-validator and repeat votes, checks each remaining vote's transaction, pool and signature, recomputes the outcome and errors with `OutcomeMismatch` if the decision's flag disagrees.

Rulings (see `docs/build-log/phase-02.md`): reliability = mean over peers' reports of success/100 × (1 − rtt/max rtt), no reports = 0; a simulated device scores as the TEE level; unknown attestation scores 0.

## Pool ledger (`bitmesh-ledger`, Phase 2)

- `Ledger::new(LedgerParams { offline_cap })`; the cap comes from `ledger.offline_cap` [P-15, placeholder].
- `seed(&[(Address, BalanceCertificate)])`: the certificate with the newest `issued_ms` wins; a newer certificate for a known account replaces balance and nonce and keeps session spending and the pending mark.
- `check_vote(&SignedTx) -> Result<(), Reason>`: unknown sender or receiver (9), nonce not last_nonce + 1 (4), a transaction already pending (5), balance below amount (6), session spending plus amount over the cap (7), in that order. Changes nothing; a validator calls `reserve` after voting yes. A competing transaction while one is pending carries the same next nonce, so it fails with 5; a later nonce fails with 4 first.
- `apply(&Decision) -> Result<ApplyOutcome, LedgerError>`: decisions are applied in `seq` order starting at 1. An older seq is `Duplicate`; a newer one is `Gap { missing_from: next_seq }` and nothing is applied. Approved: debit, credit, last_nonce, session spending, pending cleared (`Applied`). Rejected: pending cleared only (`Released`). An approved decision the state cannot honour (unknown account, wrong nonce, low balance, overflow, same account) is a `LedgerError`; nothing changes and the seq is not used. The caller must have verified the vote certificate first.
- Session spending is not re-checked at apply time: the cap was voted on.

### Blocks (`bitmesh-ledger`, Phase 2)

- `BlockBuilder::new(pool_id, interval_ms, max_decisions, start_ms)`, `push(Decision)`, `due(now_ms)`, `build(ks, now_ms, prev: Option<&Block>) -> Option<Block>`. A block is due at `max_decisions` pending decisions or when `interval_ms` has passed since the last block (since `start_ms` for the first); an empty builder is never due and builds nothing [P-12]. A build takes at most `max_decisions` decisions, in order, and the rest wait for the next block.
- Block fields: height is previous height + 1 (first block: height 1, `prev_hash` all zero), `prev_hash` is `block_hash(prev)`, `merkle_root` is the binary SHA-256 tree over `SHA-256(SSZ(decision))` in order. The primary signs the SSZ of the block without its signature with domain `block`.
- `block_hash(&Block)`: SHA-256 of the SSZ of the whole signed block.
- `verify_block(&Block, &prev_hash, &primary_key)`: empty block, wrong `prev_hash`, wrong Merkle root, bad signature, in that order. The caller checks the height and each decision's vote certificate.
- Rulings that need team sign-off (master leaves them open): what `block_hash` covers, height and `prev_hash` of the first block, the extra `start_ms` argument. Listed in `docs/build-log/phase-02.md`.

## Node storage (`bitmesh-storage`, phase 4 task 1)
`NodeStore` trait plus `SqliteStore::open(path)`: one SQLite file per node (bundled SQLite, WAL mode, schema in `src/schema.sql` = master 10.1). Run its tests with `cargo test -p bitmesh-storage` (11 tests).

| Methods | Behaviour |
|---|---|
| `get_kv`, `put_kv` | key/value bytes for mode, pool id, roles, pool-locked flag, certificates; put overwrites |
| `load_accounts`, `save_account` | `StoredAccount { balance, last_nonce, pending_tx, session_spent }` (the storage crate may not use the ledger's type; the runtime converts) |
| `put_decision`, `decisions_from(seq)` | seq order; an identical decision twice is fine; a different decision at the same seq, or the same transaction at another seq, is `StoreError::Conflict` |
| `put_block`, `blocks_from(height)`, `unacked_blocks`, `mark_blocks_acked(up_to)` | height order; conflicting block at a height is `Conflict`; the stored hash is SHA-256 of the block's SSZ |
| `put_my_tx`, `my_txs` | upsert by transaction id; `created_ms` is the transaction's own `timestamp_ms`; `status` is free text (OPEN-052) |
| `upsert_directory(result, now_ms)`, `lookup_directory` | only `found` results are stored |
| `append_audit`, `audit_from(id)` | increasing ids; `audit_from` includes `id` |
| `put_replica`, `replica_from(seq)` | whiteboard replication log, seq order |

Deviations from the plan's signatures (builder rulings): `upsert_directory` takes `now_ms` because the table has `updated_ms` and the storage crate has no clock; `unacked_blocks` was added so the sync code can find what central has not acknowledged. A file that is not a database makes `open` return an error. u64 values are stored as the same 64 bits in SQLite's signed integers.

## Central link (`bitmesh-sync`, phase 4 task 2) and shared interfaces
Shared interfaces now live in `bitmesh-contracts` (`link.rs`): `Clock` (with `SystemClock` and the hand-moved `ManualClock`), `NetError` and the `CentralLink` trait. They are there because `network` (condition layer), `sync` (WebSocket client) and `app` all need them and the dependency table lets those crates share only `contracts` and `auth` (OPEN-053).

`bitmesh_sync`:
- `WsCentralLink::new(base_url, keystore)` implements `CentralLink`. `health()` is `GET /health` with a 2 s timeout and returns the round trip in ms (`Timeout`, `Unreachable`, or `Refused` when central answers not-ok). `call(envelope)` sends one frame on one persistent WebSocket (`ws://…/ws`, derived from the base URL) and returns the reply frame; calls go one at a time. A connection that fails is dropped and the next call opens a new one. A send failure is retried once on a fresh connection; once the frame has gone out it is never resent, so a lost reply is an error for the caller. `with_timeouts` sets the health and call timeouts (call timeout default 10 s, OPEN-053).
- `ChallengeSource::challenge()` is `GET /enrol/challenge`; `WsCentralLink` implements it.
- `enrol(link, keystore, clock, attestation, evidence, trust_anchor)` fetches a challenge, sends the signed `EnrolRequest`, and checks the answer before returning it: issuer chain to the trusted root, device certificate for this device's own keys, balance certificate. Central's `ErrorMsg` becomes `NetError::Refused("central error <code>: <detail>")`.
- `refresh_balance(link, keystore, clock, trust_anchor, device_cert)` asks for and verifies a fresh balance certificate.
- Deviations from the plan's signatures: `enrol` and `refresh_balance` take the clock and the trust anchor (so they can verify what central returns), and `enrol` takes a `ChallengeSource` as well as a `CentralLink` because the challenge comes over HTTP, not WebSocket. Only `http://` and `ws://` work now: TLS is not compiled in (OPEN-053).

Tests: `cargo test -p bitmesh-sync` (11 tests against an in-process stub of the central server: health ok, not-ok, timeout, unreachable; call round trip and connection reuse; reconnect after a restart; enrolment with a good root, a wrong root and a refusal; balance refresh; fresh challenges). Interoperation with the real Python central server is checked in task 10.

## Network transport (`bitmesh-network`, phase 4 task 3)
`Libp2pNetwork::start(NetConfig, keystore)` returns the network and a receiver of `NetEvent`s (`subscribe()` gives more receivers). It listens on TCP (Noise + Yamux) and, when `enable_quic`, on QUIC; mDNS is optional (`enable_mdns`); identify reports peer addresses. Request-response uses `/bitmesh/rr/1` (4-byte length prefix; a response is a counted list of frames). Gossip uses topics `bitmesh/discovery` and `bitmesh/<pool_id_hex>/control`; `TopicControl::join_topic/leave_topic` (OPEN-054) subscribe a node, and only subscribers get events.

Admission (`PeerKeys`): every received envelope is dropped before any `NetEvent` unless its timestamp is within `max_offset_ms` of the node clock and its signature verifies against a key learned from a verified certificate chain (`learn_peer`) or, for `CapabilityReport` and `SessionHello`, from the certificates inside the message. An inbound request that fails admission is answered with an `ErrorMsg`; `send` turns that into `NetError::Refused`. `stats()` counts bytes and dropped envelopes. `session_mac_key` returns `None` until the secure channel (task 4).

Caller duties: `register_peer(address, peer_id, addrs)` records where an address can be reached but does not dial; `dial(addr)` opens a connection. Gossip needs live connections.

Tests: `cargo test -p bitmesh-network` (4 loopback tests with real sockets: bootstrap discovery; request answered; gossip reaches only joined nodes; unknown sender, forged signature and stale timestamp are refused and never reach the application). Not tested: QUIC listening, mDNS, large frames, many peers.

## Secure channel (`bitmesh-network::channel`, phase 4 task 4)
Implements master 7.2 over request-response (details in OPEN-055). `Libp2pNetwork::establish(&address)` runs the handshake: hello 1 (initiator ephemeral X25519 key and certificates) → hello 2 (responder ephemeral key, certificates, signature over `initiator_eph ‖ responder_eph ‖ initiator_addr ‖ responder_addr`) → hello 3 (initiator signature) → empty ack. Keys come from `bitmesh_auth::channel::derive_channel_keys`; requests and replies use separate counter streams (decision 0005), so both ends can send requests on one session at the same time. `request` and `send` call `establish` themselves on first contact and seal every frame afterwards. `session_mac_key(peer)` returns the session's H1 key; both sides get the same one.

Rules enforced: a plain frame other than `SessionHello` and a sealed frame without a session get a plain `ErrorMsg` refusal and never reach the application; certificates are checked on every hello (chain, expiry, revocation list set with `peer_keys().set_revoked`); a body that fails to decrypt closes the session; `channel.rekey_messages` frames or `channel.rekey_seconds` seconds trigger a rekey on both sides; sessions end when the last connection to the peer closes; control-topic gossip from a sender with no session is dropped.

Tests (`cargo test -p bitmesh-network`, 11 tests in `tests/network.rs`, plus 3 new in `bitmesh-auth/tests/channel.rs`): same mac key on both sides, no session before the handshake, unsealed/plain refusal, revoked and expired certificates refused, tampered ciphertext closes the session, traffic continues across a count rekey (every 3 frames) and a time rekey, control gossip only from channel peers. Test `two_peers_can_send_each_other_requests_at_the_same_time` (decision 0005, 12 tests in `tests/network.rs` now) runs 40 requests each way at once. Not tested: concurrent requests to one peer from several tasks, both ends starting the handshake at the same moment, a peer that restarts mid-session, rekey exactly at the boundary under loss.

## Condition layer (`bitmesh-network::conditions`, `bitmesh-app::conditions_poll`, phase 4 task 5)
Testbench only. `ConditionedNetwork::new(testbench, inner, node_index, handle, seed)` wraps any `Network`; `ConditionedCentral::new(testbench, inner, node_index, handle)` wraps any `CentralLink`. Both return `ConditionError::NotTestbench` when `testbench` is false, so production never builds them (the runtime passes `mode == Testbench`). `Conditions` is the JSON of master 11.5; `ConditionsHandle` is the shared current value. `register_node(address, index)` tells the layer which index an address has. Semantics are in OPEN-056 (delay/jitter on the way out, seeded loss in both directions, partitions, offline nodes, central reachability, battery left to the runtime).

`bitmesh_app::conditions_poll`: `fetch_conditions(client, base_url, token)` (`GET /api/testbench/conditions`, bearer token, 2 s timeout), `poll_conditions(..., last)` (fresh value, or `last` when the dashboard is down, refuses, or sends garbage), `spawn_poller(base_url, token, handle, interval)`.

Tests: `cargo test -p bitmesh-network --test conditions` (9: JSON parsing and defaults, partition both ways, 100% and 0% loss, seeded 50% loss repeatable, delay at least the configured time, offline node, session key pass-through, central unreachable with per-node override, production refusal) and `cargo test -p bitmesh-app --test conditions_poll` (4, against a stub dashboard). Not tested: the real dashboard route (phase 6), partition handling by the live libp2p swarm (the layer wraps the trait, so it is exercised through the in-memory fake only).

## Pool state machine (`bitmesh-pool`, phase 4 task 6)
`step(state, event, now_ms, &PoolParams) -> (PoolState, Vec<Action>)`: a pure function; no I/O, no clock, no randomness. States CENTRAL, PROBING, GATHERING, FREEZING, ELECTING, POOLED, REINTEGRATING with the transitions of master 8.1. `PoolParams` holds every value in milliseconds (the runtime builds it from the configuration) plus the election `Weights` and `RoleParams` of `bitmesh-consensus`. Elections use `rank`, `role_sizes`, `assign_roles` and `role_list_hash` from that crate; `pool_id` is SHA-256 of the sorted member addresses [P-05].

Events: `Tick`, `CentralCheck{ok, rtt_ms}`, `LossReport{from}`, `Report`, `MemberSet`, `Ballot{from, hash, envelope}` (the plan's event had no envelope; it is needed so `EnterPool` can carry every signed ballot), `MeasurementsRefreshed`, `SyncFinished`, `BalanceCertInPoolFalse`. Actions: `PublishLoss`, `PublishReport`, `PublishMemberSet`, `PublishBallot`, `Remeasure` (added: the first failed election asks for fresh measurements), `EnterPool(PoolEntry)`, `StartReintegration`, `ReturnCentral`, `Audit{kind, detail}` (kinds of master 6.4 only; network interruptions never produce one [P-41]), `Telemetry{kind, detail}` (plain strings because the `audit` crate may not be a dependency of `pool`). The pool-locked flag is set when entering POOLED and cleared on return to CENTRAL [N-01]. The caller verifies signatures and certificates before feeding reports and ballots in.

Tests: `cargo test -p bitmesh-pool` (33 tests: every row of the table, window edges, loss-report staleness, the production cap, ballot rules, two-stage election failure, stability window, reintegration for primary and others, state cleared on return). Readings of rows the master does not give are OPEN-057.

## Whiteboard (`bitmesh-whiteboard`)

`Whiteboard::new(me, roles, standby, keys, WbParams, start_ms)` then `handle(WbEvent, now_ms) -> Vec<Action>`; no I/O. One value is either the primary or a backup and a backup that takes over becomes the primary in place. `WbParams` holds approvals A, `vote_deadline_ms`, `heartbeat_ms`, `failover_missed`, `validator_failure_ms`, `beacon_interval_ms` and the block interval and size; the runtime fills it from the configuration.

Primary: a request starts a `Tally`; the decision is made at A yes, at more than V−A no, or at the deadline (missing votes count as no). Each decision gets the next sequence number, goes to validators, backups, sender and receiver (never itself), is replicated (kind 2) and audited; a repeated request for a decided transaction gets the old decision back. `Tick` emits `Heartbeat`, `TimeBeacon`, `BuildBlock` (then call `cut_block(ks, now, prev)`, which replicates kind 3) and replaces a validator unreachable for `validator_failure_ms` with the top stand-by (`RoleChange{role=1}`, kind 4).

Backup: replicas are applied strictly in order and acknowledged; a gap is answered with an ack of what was applied, and the primary then re-sends the rest to that backup. A decision is recounted with `verify_vote_certificate`; a mismatch gives `Audit(Suspicious)` and failover. Blocks are verified and acknowledged with `BlockAck`. After `failover_missed` heartbeats are missed the first live backup in the role list becomes primary and publishes `RoleChange{role=3}`; the others follow it. The signed `RoleChange` envelopes are handed back with `keep_role_change_envelope` for `PoolInfo.role_changes`.

Tests: `cargo test -p bitmesh-whiteboard` (10 tests: early and deadline decisions, recipients, replication gap re-send, heartbeat loss, validator replacement, no double sequence number across failover, recount mismatch, block cutting and ack, timers). Readings the master leaves open are OPEN-058.

## Audit and telemetry (`bitmesh-audit`)

`AuditLog::new(clock).record(kind, pool_id, subject, detail) -> AuditRecord` stamps the node time and cuts `detail` to 256 bytes on a character boundary; storing the record is the caller's job. `audit_kind_for(&EventBody)` says which telemetry events are also audit records; heartbeats, mode changes and network interruptions are not [P-41]. `TelemetryEvent` is the JSON of master 11.3 (`battery_pct` above 100 and `reason` above 12 are refused when reading, unknown kinds too). `HttpTelemetrySink::new(base_url, token)` queues events (10,000 at most, oldest dropped, `dropped()` counts them) and `spawn_flusher` posts them to `/api/telemetry` every second with the bearer token in requests of at most 500; a failed post keeps the events for the next try. `NullSink` throws everything away.

Tests: `cargo test -p bitmesh-audit` (8 tests: all 14 sample events round-trip to identical JSON, the 3 invalid samples are refused, the P-41 mapping, record stamping, batching and token, bounded queue, failed post keeps events, background flusher). The HTTP side is tested against an in-process stub, not the real dashboard (phase 6). Readings the master leaves open are OPEN-059.


## Node runtime (`bitmesh-app`, phase 4 task 9)

One actor task per node owns all state (`Node` in `runtime.rs`); handlers never block, spawned tasks report back through `Internal` events. `start_node(NodeDeps, shutdown) -> NodeHandle` returns at once, `run_node` waits for shutdown. The handle offers `submit_tx`, `submit_signed`, `build_pool_tx` (build without sending, used to replay and tamper), `submit_central`, `status`, `stop`. Roles live in `roles/{client,validator,whiteboard,relayer}.rs`; the pool state machine (`bitmesh-pool`) drives the mode, the whiteboard crate drives the primary and backups, and the runtime turns their actions into messages. Where the master is silent the runtime follows OPEN-060.

What the integration tests show (`cargo test -p bitmesh-app --test pool_flow`, 10 tests, ten nodes on the in-memory network with the condition layer, serialised by a gate in `tests/support`): a pool forms after a central outage; a transaction is approved by the validators and applied by sender, receiver and primary; replay returns the old decision once; a second transaction while one is pending is rejected with reason 5; insufficient balance is rejected with reason 6 and moves nothing; a node cut off from everybody gets no decision; a pool-locked node refuses central transactions (reason 10); a failed validator is replaced; a failed primary is replaced by a backup and the next decision gets the next sequence number; a restarted node resumes its pool with its ledger copy. In the testbench the validator count is the percent rule alone (3 for ten nodes); production keeps the minimum of 4.

Test timing: the workspace profile optimises dependencies (`[profile.dev.package."*"] opt-level = 2` in `backend/Cargo.toml`) because unoptimised signature checks made ten-node tests miss their deadlines.

## Launcher and control API (`bitmesh-app`, phase 4 task 10) [OPEN-061, OPEN-062]

`bitmesh-node` reads the environment table of master 9.3 (`launcher.rs`). In testbench mode (`BITMESH_MODE=testbench`, `BITMESH_SIM_NODES=n`) it
enrols `n` nodes with the central server, credits each through `POST /admin/credit`, puts every node behind the condition layer (`ConditionedNetwork`,
`ConditionedCentral`), introduces every pair of nodes to each other, runs the secure-channel handshake for every pair, and then starts the nodes.
The control API (`control_api.rs`, bound to 127.0.0.1, port `BITMESH_CONTROL_PORT`) serves `/sim/tx`, `/sim/load` (POST and GET), `/sim/attack` and `/sim/nodes`; in production mode every route answers 404.
The launcher writes `launcher.json` into its own run folder under `BITMESH_RUN_DIR`.

Shown by a test: `cargo test -p bitmesh-app --features e2e --test e2e` (run through `tools/with-postgres.sh`, `BITMESH_PYTHON` set) starts a real central server,
ten launcher nodes over real libp2p, waits for credited balances, sets `central_reachable["*"] = false` through the conditions, waits for one pool with all nodes POOLED,
posts a transaction to `/sim/tx` and gets `approved: true, seq: 1`. The sender is a node with no consensus role, because a node cannot send to itself over the real network (OPEN-062).
`launcher_env.rs` and `control_api.rs` cover the environment table and the routes.


## End-to-end reintegration tests (phase 5 task 5)
`node/crates/app/tests/e2e_reintegration.rs` (feature `e2e`, run through `tools/with-postgres.sh`, one test at a time is safest): ten nodes against a real central. Passing, last run: (1) twenty pool transactions are settled at central and every node returns to central mode with balances summing to the credited total and no review; (2) an interrupted sync resumes where central stopped acknowledging (batch of one decision); (3) a member that spends at central before the chain arrives gets its pool decision flagged for review (OPEN-064, OPEN-070). A test helper retries a send for up to ten seconds while the pool key has not reached the sender (`pool key not received yet`).

## Platform-neutral runtime API (`bitmesh_app::platform`, phase 8 task 1) [OPEN-102]

For hosts that run one node (the Android app through the FFI crate). `start_node(NodeConfigInput, PlatformDeps) -> Result<NodeHandle, PlatformError>` is blocking.

- `NodeConfigInput { mode, config_dir_contents: Vec<(name, text)>, data_dir, central_url, dashboard_url, root_pub: Option<Vec<u8>>, listen_port }`. File names: `baseline.toml`, `working.toml` (both required), `overrides.toml` (optional, testbench only). `central_url` and `dashboard_url` must be http(s). `root_pub` must be 33 bytes; production requires it.
- `PlatformDeps { keys: Arc<dyn KeyStore>, battery: Arc<dyn BatteryInfo>, telemetry: Arc<dyn TelemetrySink> }`; `BatteryInfo::percent() -> u8` (values above 100 are clamped).
- Start order: check input, load configuration (`config::load_config_from_contents`, same result as `load_config` on the folder), create `data_dir`, open `data_dir/node.db`, get the root key, enrol, start libp2p on `listen_port`, start the node. An error leaves nothing running.
- `NodeHandle`: `address`, `submit_tx(receiver, amount)`, `status()`, `recent_txs()` (own transactions from the node's database, newest first), `stop()`, `stopped()`. Dropping stops the node. Calls block: call them from a worker thread.
- Errors: `PlatformError::{Input, Config, Storage, Network, Runtime}`.
- Verified by `tests/platform.rs` (9 tests: configuration equality with the folder loader, missing/bad/repeated files, overrides in both modes, input checks, unreachable central, unusable data folder, battery clamp, recent transactions). A start that succeeds (central, enrolment, network) is not tested yet: it is part of the final test pass.

# BIT-Mesh Master Blueprint (Locked Core Architecture)

**Status:** Locked working architecture, 2026-11-30. Built on the team's recorded decisions plus the
proposals in `../proposals/2026-11-30-gap-proposals.md`, adopted as working values by Humza (developer)
in decision 0002. **Proposal-based items are pending team review** and are tagged `[P-xx]`.
Values are configuration, not code constants, so the team can change them later.

Every phase plan in this folder must follow this document. A builder that needs to change anything in
sections 3–12 must stop and ask for a decision record (`../change-process.md`).

---

## 0. Rules for the builder

1. Read this document, then the phase plan, then build tasks in order. One commit per task.
2. Tests first: write the test, see it fail, implement, see it pass.
3. Never invent behaviour for an item still open. Return the error `undecided: OPEN-xxx` instead.
4. Never hard-code a parameter. Every number in section 9 is read from configuration.
5. Rust and Python never import each other. They meet only through section 6 messages, section 11 APIs
   and shared test vectors (`contracts/test-vectors/`).
6. Production and testbench run the same code. Only what section 12 lists differs.
7. Cite the `[P-xx]` tag in a code comment where a proposal-based rule is implemented, so a later team
   verdict can be traced to code.
8. Documentation is part of every task, not a final step. Follow section 14 after every task and every
   phase; a task is not done until its documentation is written and committed with its code.

---

## 1. Scope and phases

The whole system is planned. Phases 1–7 deliver the complete protocol running in testbench on laptops
(central server, outage, pool formation, election, validator approval, whiteboard, blocks, reconnection,
sync, conflict review, dashboard). Phases 8–11 deliver production on real Android phones and relays.
Until a production phase is built, the matching production startup fails with `not built: <component>`.
Device hardware is simulated only in testbench; all protocol security checks are always real.

| Phase | Plan | Delivers |
|---|---|---|
| 1 | `01-foundations.md` | Workspaces, config, mode switch, all messages in Rust and Python, test vectors, dependency check |
| 2 | `02-core-rules.md` | Keys, certificates, proofs, transaction checks, ledger, voting, election ranking, blocks |
| 3 | `03-central.md` | Central server: keys, enrolment, certificates, central-mode transactions, records, read API |
| 4 | `04-node-runtime.md` | Storage, networking, secure channel, conditions, pool state machine, whiteboard, runnable node, testbench launcher |
| 5 | `05-sync-reconciliation.md` | Node sync, central intake, replay, review queue, pool-lock release |
| 6 | `06-dashboard.md` | Dashboard service and frontend |
| 7 | `07-evaluation.md` | Scenarios, measurements, run reports |
| 8 | `08-android.md` | `ffi` crate, Android keystore, Android node service library |
| 9 | `09-attestation.md` | Real Android Key Attestation at enrolment; production enrolment path |
| 10 | `10-relay.md` | ESP32 + SX1262 firmware and the LoRa bridge transport |
| 11 | `11-local-transports.md` | Hotspot / Wi-Fi Direct connectivity on Android; production field checklist |

Order is strict for 1–7. Phases 8–11 need 1–5; 10 and 11 also need 8.

## 2. Toolchain

| Area | Choice |
|---|---|
| Rust | Stable toolchain pinned in `backend/rust-toolchain.toml`; edition 2021; async runtime `tokio`; logging `tracing` |
| Android (phase 8) | Kotlin, Gradle Android library, minimum SDK 31 (Android 12) [P-21 as amended by item 49], `uniffi`, `cargo-ndk` |
| Relay (phase 10) | ESP-IDF 5.x, C, SX1262 driver; laptops attach a relay over USB serial (`tokio-serial`) |
| Rust crates | `libp2p` (features: tokio, tcp, quic, noise, yamux, mdns, identify, gossipsub, request-response, macros), `ethereum_ssz` + `ethereum_ssz_derive` + `ssz_types`, `snap`, `p256` (ecdsa, ecdh), `x25519-dalek`, `hkdf`, `hmac`, `sha2`, `chacha20poly1305`, `rand`, `rusqlite` (bundled), `tokio-tungstenite`, `reqwest`, `axum`, `serde`, `serde_json`, `toml`, `thiserror`, `anyhow` (binary only) |
| Python | 3.11 or newer; one project at `backend/pyproject.toml` |
| Python packages | `fastapi`, `uvicorn[standard]`, `sqlalchemy` 2, `psycopg[binary]` 3, `remerkleable`, `cramjam`, `cryptography`, `httpx`, `pytest`, `pytest-asyncio` |
| Database | PostgreSQL 15 or newer for the central server (both modes) [P-22]; SQLite on nodes [P-22] |
| Frontend | Node.js 20+, Vite, React, TypeScript, Vitest [P-36] |

Versions: the Phase 1 builder pins the newest mutually compatible versions in `Cargo.lock`,
`backend/requirements.lock` and `frontend/package-lock.json`. Later phases do not upgrade them without reason.

---

## 3. Repository layout (additions locked by decision 0002)

```text
app/
├── backend/                         (Git repository)
│   ├── Cargo.toml                   Rust workspace
│   ├── rust-toolchain.toml
│   ├── pyproject.toml               Python project: packages central, dashboard, bitmesh_contracts
│   ├── tools/check_deps.py          enforces section 4 and rule 5
│   ├── tests/                       Python tests for central, dashboard, contracts, repository rules
│   ├── config/
│   │   ├── baseline.toml            team-agreed values (unchanged)
│   │   ├── working.toml             proposal values, pending team review
│   │   └── testbench.overrides.example.toml
│   ├── contracts/
│   │   ├── schema/messages.md       field-by-field message definitions (copy of section 6)
│   │   ├── schema/telemetry.schema.json
│   │   ├── test-vectors/*.json
│   │   ├── rust/                    crate bitmesh-contracts
│   │   └── python/bitmesh_contracts/
│   ├── node/crates/<crate>/         Rust crates, section 4 (including `ffi`, phase 8)
│   ├── node/android/                Android library module (Kotlin): keystore, BLE, Wi-Fi, node service (phase 8)
│   ├── central/                     Python package `central` (subpackages as approved) + app.py
│   ├── dashboard/                   Python package `dashboard` (subpackages as approved) + app.py
│   ├── relay/firmware/              ESP-IDF project in C (phase 10)
│   └── runs/                        testbench results (in .gitignore)
└── frontend/                        Vite project
    ├── package.json, vite.config.ts, index.html, tsconfig.json
    ├── shared/                      app shell, API client, live connection, auth, layout
    └── pools-nodes/ elections-voting/ transactions-sync/ security-audit/ system-status/ simulation/
```

Documentation folders: `docs/reference/` and `docs/build-log/` (decision 0003, section 14).

Crate folder names are as approved; package names are `bitmesh-<folder>` (for example
`node/crates/pool` → `bitmesh-pool`). The node binary is `bitmesh-node`.
Python entry points: `bitmesh-central = central.app:main`, `bitmesh-dashboard = dashboard.app:main`.

---

## 4. Rust crates and allowed dependencies

| Crate | Responsibility | May depend on (BIT-Mesh crates) |
|---|---|---|
| `bitmesh-contracts` | Types, SSZ messages, envelope encoding, Snappy, type codes, IDs, hashing helpers | none |
| `bitmesh-auth` | KeyStore trait, software key store (testbench stand-in), signatures, certificates, proofs H1/H2/H3, epochs, pool key, encrypted grants, secure-channel crypto (no I/O) | contracts |
| `bitmesh-transaction` | Build signed transactions; stateless checks | contracts, auth |
| `bitmesh-consensus` | Role sizing, approvals needed, scoring, ranking, role list, tally, vote certificates | contracts, auth |
| `bitmesh-ledger` | Pool ledger (balances, nonces, pending, session spend), vote checks, decision application, blocks, Merkle roots | contracts, auth, transaction, consensus |
| `bitmesh-pool` | Node mode state machine; pure: events in, actions out | contracts, consensus |
| `bitmesh-whiteboard` | Directory, decision sequencing, replication log, heartbeats, failover, time beacons, role changes; pure | contracts, auth, consensus, ledger |
| `bitmesh-storage` | `NodeStore` trait and SQLite implementation | contracts |
| `bitmesh-network` | `Network` trait, libp2p implementation, secure-channel I/O, condition layer (testbench), relay bridge transport (phase 10) | contracts, auth |
| `bitmesh-sync` | Reconnection stability, batching, resume, device history upload, central WebSocket client | contracts, auth, ledger, storage |
| `bitmesh-audit` | Audit events, telemetry events, `TelemetrySink` trait and HTTP sink | contracts |
| `bitmesh-app` | Library `bitmesh_app` (runtime, wiring, config, mode) plus binary `bitmesh-node` (launcher, testbench control API) | all crates except `ffi` |
| `bitmesh-ffi` | UniFFI bindings exposing the runtime to Android; Kotlin-implemented `KeyStore` and transport callbacks (phase 8) | app, auth, contracts |

Rule crates (`transaction`, `consensus`, `ledger`, `pool`, `whiteboard`) must not depend on `tokio`,
`libp2p`, `rusqlite` or any I/O crate. `tools/check_deps.py` fails the build otherwise.

---

## 5. Identifiers and primitives

| Item | Definition |
|---|---|
| Public key | P-256, SEC1 compressed, 33 bytes [P-29] |
| Address | First 20 bytes of SHA-256(signing public key) [P-29]. Displayed as `0x` + 40 lowercase hex |
| Signature | ECDSA P-256 over SHA-256 of the signing bytes; 64 bytes `r‖s` (not DER). Signers normalise to low-S; verifiers reject high-S |
| Signing bytes | `b"BITMESH/v1/" + domain + b"\x00" + ssz_bytes`. Domains: `envelope`, `tx`, `vote`, `device-cert`, `balance-cert`, `issuer-cert`, `block`, `hello` |
| Amount | `uint64` in smallest currency unit (paise) |
| Nonce | `uint64`; an account with no transactions has `last_nonce = 0`; first transaction uses 1 |
| Time | `uint64` milliseconds since Unix epoch |
| Transaction ID | SHA-256(SSZ(TxBody)), 32 bytes |
| Pool ID | SHA-256 of the sorted member addresses concatenated, 32 bytes [P-05] |
| Epoch | ⌊pool_time_ms / (auth.hash_rotation_seconds × 1000)⌋ |
| Hash of any container | SHA-256(SSZ(container)) |
| Merkle root | Binary SHA-256 tree over the list of decision hashes; odd level duplicates its last node; one leaf = the leaf |

All integers are little-endian as SSZ defines. All hashes are SHA-256.

---

## 6. Messages

### 6.1 Wire frame
`frame = snappy_framed( SSZ(Envelope) )`.

```text
Envelope {
  msg_type: uint8          section 6.3 code
  version: uint8           = 1
  sender: ByteVector[20]   address
  sent_ms: uint64
  payload: ByteList[1048576]   SSZ of the message container
  signature: ByteVector[64]    sign("envelope", SSZ(EnvelopeUnsigned))
}
EnvelopeUnsigned = Envelope without `signature`.
```
A receiver drops a frame if: the signature fails, the sender has no valid device certificate known to it
(except `SessionHello`, `EnrolRequest`, `CapabilityReport` which carry certificates), version ≠ 1, or
`sent_ms` is more than `clock.max_offset_ms` from local pool time.

### 6.2 Containers
Notation: `B20` = ByteVector[20], `B32`, `B33`, `B64` likewise; `List[T, N]`; `BL[N]` = ByteList[N].

```text
TxBody          { nonce: uint64, timestamp_ms: uint64, sender: B20, receiver: B20, amount: uint64 }
SignedTx        { body: TxBody, h2: B32, h3: B64 }                      [P-17]
TxRequest       { tx: SignedTx, h1: B32 }                                [P-17]
ConsensusRequest{ tx_id: B32, sender: B20 }
Vote            { tx_id: B32, pool_id: B32, validator: B20, approve: boolean, reason: uint8 }
SignedVote      { vote: Vote, signature: B64 }                           sign("vote", SSZ(vote))
Decision        { seq: uint64, pool_id: B32, tx: SignedTx, approved: boolean,
                  votes: List[SignedVote, 64] }                         [P-04]
DecisionFetch   { pool_id: B32, from_seq: uint64, to_seq: uint64 }
Block           { pool_id: B32, height: uint64, prev_hash: B32, time_ms: uint64,
                  merkle_root: B32, decisions: List[Decision, 128], signature: B64 }   sign("block", SSZ without signature) [P-12]
BlockAck        { pool_id: B32, height: uint64, block_hash: B32 }
IssuerCertificate { key_id: B32, public_key: B33, valid_from_ms: uint64, valid_until_ms: uint64,
                  root_signature: B64 }                                 [P-19]
DeviceCertificate { address: B20, signing_key: B33, encryption_key: B33, attestation: uint8,
                  issued_ms: uint64, expires_ms: uint64, issuer_key_id: B32, signature: B64 }  [P-28]
BalanceCertificate{ address: B20, balance: uint64, last_nonce: uint64, issued_ms: uint64,
                  in_pool: boolean, revoked: List[B20, 1024], issuer_key_id: B32, signature: B64 } [P-28, N-01]
PeerRtt         { peer: B20, rtt_ms: uint32, success_pct: uint8 }
CapabilityReport{ device_cert: DeviceCertificate, issuer_cert: IssuerCertificate,
                  balance_cert: BalanceCertificate, battery_pct: uint8, bench_score: uint32,
                  rtts: List[PeerRtt, 64], peer_id: BL[64], multiaddrs: List[BL[128], 8], mac: B6 }  [P-05]
SignedReport    { envelope_bytes: BL[16384] }                           a full signed Envelope carrying a CapabilityReport
LossReport      { lost_since_ms: uint64 }                               [P-09]
MemberSetAnnounce{ reports: List[SignedReport, 64] }                    [P-05]
RoleList        { pool_id: B32, validators: List[B20, 64], relayers: List[B20, 64],
                  primary: B20, backups: List[B20, 64] }               (computed, never sent)
RoleBallot      { pool_id: B32, role_list_hash: B32 }                   [P-05]
PoolKeyGrant    { pool_id: B32, recipient: B20, ephemeral_key: B33, nonce: BL[12], ciphertext: BL[64] } [P-18, P-19]
MemberJoined    { report: SignedReport }                                late arrival [P-05]
DirectoryLookup { address: B20 }
DirectoryResult { found: boolean, address: B20, peer_id: BL[64], multiaddrs: List[BL[128], 8], mac: B6 }
TimeBeacon      { pool_id: B32, pool_time_ms: uint64 }                  [P-31]
Heartbeat       { pool_id: B32, seq: uint64 }                           [P-26]
RoleChange      { pool_id: B32, seq: uint64, failed: B20, replacement: B20, role: uint8 } [P-26]
                  seq = first decision seq to which the change applies
ReplicaUpdate   { pool_id: B32, seq: uint64, kind: uint8, body: BL[1048576] }   [P-11]
ReplicaAck      { pool_id: B32, seq: uint64 }
SessionHello    { ephemeral_x25519: B32, device_cert: DeviceCertificate, issuer_cert: IssuerCertificate,
                  transcript_signature: B64 }                          [P-16]
PoolInfo        { pool_id: B32, formed_ms: uint64, members: List[B20, 64], roles: RoleList,
                  ballots: List[BL[2048], 64], role_changes: List[BL[1024], 64] }
                  ballots and role_changes hold complete signed Envelope bytes (RoleBallot, RoleChange)
AuditRecord     { kind: uint8, time_ms: uint64, pool_id: B32, subject: B20, detail: BL[256] }
SyncBatch       { pool_info: PoolInfo, from_height: uint64, blocks: List[Block, 64],
                  audit: List[AuditRecord, 4096] }                      [P-37]
SyncAck         { pool_id: B32, up_to_height: uint64 }
SyncComplete    { pool_id: B32, final_height: uint64 }
DeviceHistory   { txs: List[SignedTx, 4096], decisions: List[Decision, 4096] }   [P-37]
EnrolRequest    { challenge: B32, signing_key: B33, encryption_key: B33, attestation: uint8, evidence: BL[16384] } [P-20]
EnrolResponse   { device_cert: DeviceCertificate, issuer_cert: IssuerCertificate, balance_cert: BalanceCertificate }
BalanceCertRequest { address: B20 }
BalanceCertResponse{ balance_cert: BalanceCertificate, issuer_cert: IssuerCertificate }
CentralTxSubmit { tx: SignedTx }                                         [P-27]
CentralTxReceipt{ tx_id: B32, approved: boolean, reason: uint8, balance_cert: BalanceCertificate }
ErrorMsg        { code: uint16, detail: BL[256] }
```

### 6.3 Type codes

| Code | Message | Code | Message | Code | Message |
|---|---|---|---|---|---|
| 1 | LossReport | 13 | DecisionFetch | 25 | SyncComplete |
| 2 | CapabilityReport | 14 | Block | 26 | DeviceHistory |
| 3 | MemberSetAnnounce | 15 | BlockAck | 27 | EnrolRequest |
| 4 | RoleBallot | 16 | TimeBeacon | 28 | EnrolResponse |
| 5 | PoolKeyGrant | 17 | Heartbeat | 29 | BalanceCertRequest |
| 6 | MemberJoined | 18 | RoleChange | 30 | BalanceCertResponse |
| 7 | DirectoryLookup | 19 | ReplicaUpdate | 31 | CentralTxSubmit |
| 8 | DirectoryResult | 20 | ReplicaAck | 32 | CentralTxReceipt |
| 9 | TxRequest | 21 | SessionHello | 33 | ErrorMsg |
| 10 | ConsensusRequest | 22 | PoolInfo | 34 | SignedVote |
| 11 | Decision | 23 | SyncBatch | | |
| 12 | (reserved) | 24 | SyncAck | | |

### 6.4 Enumerations

| Enum | Values |
|---|---|
| attestation | 0 simulated (testbench only), 1 tee, 2 strongbox |
| vote reason / receipt reason | 0 ok, 1 bad_signature, 2 bad_h2, 3 bad_h1, 4 bad_nonce, 5 pending_exists, 6 insufficient_balance, 7 over_offline_cap, 8 stale_timestamp, 9 unknown_account, 10 pool_locked, 11 same_sender_receiver, 12 zero_amount |
| role | 0 ordinary, 1 validator, 2 relayer, 3 primary, 4 backup |
| replica kind | 1 directory_entry, 2 decision, 3 block, 4 role_change, 5 member_joined |
| audit kind | 1 node_joined, 2 node_left, 3 election_result, 4 vote_record, 5 tx_approved, 6 tx_rejected, 7 auth_failed, 8 suspicious, 9 whiteboard_change, 10 sync_event |
| error code | 0 ok, 1 malformed, 2 unauthorised, 3 not_built, 4 undecided, 5 not_testbench, 6 conflict |

Audit kinds follow the team's logging decision: network interruptions and reconnections are **not**
audit kinds; they appear only in telemetry [P-41].

### 6.5 Request/response pairs over libp2p (protocol `/bitmesh/rr/1`)
DirectoryLookup→DirectoryResult; TxRequest→SignedVote (validator) or ErrorMsg;
ConsensusRequest→ErrorMsg (code 0 = accepted); DecisionFetch→Decision list as
consecutive `Decision` envelopes; ReplicaUpdate→ReplicaAck; Block→BlockAck.
Gossip topics: `bitmesh/<pool_id_hex>/control` (RoleBallot, TimeBeacon, Heartbeat, RoleChange,
MemberSetAnnounce) and `bitmesh/discovery` (LossReport, CapabilityReport) before a pool exists.
Transaction contents are never gossiped [P-10, 7.5].

---

## 7. Cryptographic procedures

### 7.1 Proofs on a transaction [P-17, P-18]
- `h3 = sign("tx", SSZ(body))` with the sender's account key.
- `h2 = HMAC-SHA256(key = epoch_key(epoch_of(body.timestamp_ms)), msg = SSZ(body))`, where
  `epoch_key(e) = HKDF-SHA256(ikm = pool_key, salt = pool_id, info = b"BITMESH/v1/epoch" + u64le(e), len 32)`.
  Accepted if the epoch is current epoch −1, 0 or +1 (`auth.epoch_tolerance`).
- `h1 = HMAC-SHA256(key = session.mac_key, msg = SSZ(body))`; checked only by the direct receiver of
  the `TxRequest` on that session.
- In central mode, `h1` and `h2` are 32 zero bytes and are ignored; TLS protects the link [P-27].

### 7.2 Secure channel [P-16]
Runs inside libp2p's own encryption as the first exchange on each new connection, protocol
`/bitmesh/channel/1`.
1. Each side sends `SessionHello` with a fresh X25519 key and its certificates;
   `transcript_signature = sign("hello", initiator_eph ‖ responder_eph ‖ initiator_addr ‖ responder_addr)`;
   the initiator signs after receiving the responder's ephemeral key (three messages: I→R eph+certs,
   R→I eph+certs+sig, I→R sig).
2. `secret = X25519(own_eph, peer_eph)`;
   `okm = HKDF-SHA256(ikm = secret, salt = SHA-256(transcript), info = b"BITMESH/v1/channel", len 160)`:
   bytes 0–31 initiator's requests, 32–63 responder's replies to them, 64–95 responder's requests,
   96–127 initiator's replies to those, 128–159 `mac_key` (for h1). Requests and replies are separate streams
   with their own counters (decision 0005).
3. Every later frame on the channel = ChaCha20-Poly1305(key, nonce = 4 zero bytes ‖ u64le counter, frame).
4. Rekey after `channel.rekey_messages` messages or `channel.rekey_seconds`:
   `key' = HKDF-SHA256(ikm = key, salt = empty, info = b"BITMESH/v1/rekey", len 32)`, counter reset.
5. A connection without a completed channel carries only discovery gossip.

### 7.3 Pool key and grants [P-18, P-19]
The primary creates 32 random bytes per pool. For each member it sends `PoolKeyGrant`:
ephemeral P-256 key E; `k = HKDF-SHA256(ikm = ECDH(E, member.encryption_key), salt = pool_id,
info = b"BITMESH/v1/pool-key", len 32)`; `ciphertext = ChaCha20-Poly1305(k, nonce, pool_key)`.

### 7.4 Certificates [P-19, P-28]
- Root key (offline in production; generated in testbench) signs `IssuerCertificate` with domain `issuer-cert`.
- Issuer key signs device certificates (`device-cert`) and balance certificates (`balance-cert`),
  each over SSZ of the container without its signature.
- Nodes hold the root public key from `BITMESH_CENTRAL_ROOT_PUB` (production) or fetch it from
  central `GET /root-key` (testbench only).
- A certificate is valid if its chain verifies, it is unexpired, and its address is not in the newest
  revocation list the node has seen.

---

## 8. Behaviour

### 8.1 Node mode state machine [P-09, N-01]
States: `CENTRAL`, `PROBING`, `GATHERING`, `FREEZING`, `ELECTING`, `POOLED`, `REINTEGRATING`.

| From | Event | To / action |
|---|---|---|
| CENTRAL | `central.failed_checks` consecutive failed health checks | PROBING; publish LossReport |
| PROBING | central healthy | CENTRAL |
| PROBING | `pool.probe_seconds` elapsed, loss reports ≥ `pool.start_reports` (self included) | GATHERING; publish CapabilityReport |
| PROBING | elapsed, fewer reports | CENTRAL (keep checking) |
| GATHERING | central healthy | CENTRAL |
| GATHERING | `pool.gather_window_min_minutes` elapsed, no new member in last `pool.gather_extend_seconds`, or `pool.gather_window_max_minutes` elapsed | FREEZING; publish MemberSetAnnounce |
| FREEZING | `pool.member_settle_seconds` elapsed, members ≥ `pool.min_members` | ELECTING; compute RoleList; publish RoleBallot |
| FREEZING | members < `pool.min_members` | GATHERING (new window) |
| ELECTING | > `election.agreement_percent`% of members signed same hash within `election.ballot_seconds` | POOLED; set pool-locked; persist roles |
| ELECTING | not agreed | first time: re-measure, FREEZING; second time: GATHERING |
| POOLED | `sync.stable_checks` successful central checks within `sync.stable_window_seconds`, each under `sync.stable_rtt_ms` | REINTEGRATING |
| REINTEGRATING | primary: central acknowledged `SyncComplete`; others: own history uploaded and balance certificate received with `in_pool = false` | CENTRAL; clear pool-locked |

A pool-locked node refuses central-mode transactions [N-01]. Members joining after ELECTING send
`CapabilityReport` to the primary, which replies with `PoolKeyGrant` and replicates `MemberJoined`.
If more than `pool.production_max_nodes` reports exist at FREEZING, the top-scoring nodes form the pool
and the rest return to GATHERING [P-05].

### 8.2 Election [P-05, P-06, P-07, P-02]
1. Members = merged set of valid `CapabilityReport`s.
2. Per factor, scale to 0–1 by min–max across members (all equal → 1.0):
   reliability = mean over peers' `success_pct × (1 − rtt/max_rtt)` reported *about* this node;
   processing = `bench_score`; battery = `battery_pct`; security = `security_score[attestation]`.
3. score = Σ weight × factor (weights from config). Attestation 0 (testbench) scores as
   `election.security_score_tee`. Eligible for validator or relayer: battery ≥ `roles.min_battery_pct_stand`.
   Battery < `roles.min_battery_pct_role`: ordinary member, never on the standby list.
   Ranking tie-break: SHA-256(address ‖ pool_id) ascending.
4. Sizes with N members (production): V = max(`roles.min_validators`, ⌈validator_percent·N/100⌉);
   R = ⌈relayer_percent·N/100⌉; B = ⌈backup_percent·N/100⌉ capped at R − 1.
   Testbench with N < `pool.min_members`: V = max(1, ⌈…⌉), R = max(1, ⌈…⌉), B = min(B, R − 1) [P-07].
5. Validators = top V eligible; relayers = next R eligible; primary = relayer with lowest median RTT
   reported by peers; backups = next B relayers by rank. Remaining members are ordinary; standby list =
   ordinary members with battery ≥ `roles.min_battery_pct_stand`, by rank [P-08].
6. `role_list_hash = SHA-256(SSZ(RoleList))`. Approvals needed A = ⌊approval_must_exceed_percent·V/100⌋ + 1.

### 8.3 Transaction flow in a pool [P-25, P-26, P-04]
1. Sender looks up receiver at any relayer (`DirectoryLookup`).
2. Sender opens/uses a secure channel to each validator and to the primary.
3. Sender sends `ConsensusRequest` to the primary and `TxRequest` to every validator.
4. Each validator checks, in order, and votes no with the first failing reason: h1, h3 + sender
   certificate, h2 epoch, timestamp within `clock.max_offset_ms`, sender ≠ receiver, amount > 0,
   both accounts known, nonce = last_nonce + 1, no pending, balance ≥ amount,
   session_spent + amount ≤ `ledger.offline_cap`. If all pass it marks the transaction pending and
   votes yes. It sends `SignedVote` to the primary and every backup.
5. The primary tallies votes from distinct elected validators. Decision is approved as soon as
   yes ≥ A; rejected as soon as no > V − A; otherwise at `consensus.vote_deadline_ms` after the
   ConsensusRequest, missing votes count as no.
6. The primary assigns the next `seq`, builds `Decision` with all received signed votes, and sends it to
   every validator, backup, the sender and the receiver.
7. On a Decision, each ledger copy verifies the vote certificate, then applies (approved: debit, credit,
   last_nonce, session_spent, clear pending) or releases (rejected: clear pending).
8. Backups recount; a mismatch is audit kind `suspicious` and triggers failover [P-04].
9. A copy that sees a gap in `seq` sends `DecisionFetch` to the primary or a backup.

### 8.4 Whiteboard duties [P-02, P-11, P-12, P-26, P-31]
- Primary: directory, decision sequencing, block every `block.interval_ms` or `block.max_decisions`
  (no empty blocks), `TimeBeacon` every `clock.beacon_interval_ms`, `Heartbeat` every
  `whiteboard.heartbeat_ms`, `ReplicaUpdate` to backups for every change.
- Backups: store replicas, `ReplicaAck`, countersign blocks with `BlockAck`, recount votes.
- Failover: backups and validators that miss `whiteboard.failover_missed` heartbeats treat the
  highest-ranked live backup as primary; it publishes `RoleChange{role=3}`.
- Validator failure: a validator unreachable for `consensus.validator_failure_seconds` is replaced by the
  top standby member; the primary publishes `RoleChange{role=1}` and replicates it. A is recomputed only
  if V changes (it does not; replacement keeps V).

### 8.5 Central server [P-27, P-28, P-37, N-01, N-02]
- Enrolment: production requires attestation ≥ 1 and verified evidence (`not built` until phase 9);
  testbench accepts attestation 0.
- Central transaction: verify h3 and certificate, sender not pool-locked, nonce = last + 1,
  balance ≥ amount; apply atomically; return receipt with fresh balance certificate.
- Balance certificates are issued after every central transaction and on `BalanceCertRequest`.
- Pool sync intake: verify blocks (signature, chain, Merkle root, each decision's vote certificate),
  store, acknowledge, resume from last acknowledged height.
- On `SyncComplete`: replay all pool decisions in block order against central balances. An approved
  decision that fails (nonce used, insufficient balance, over cap, unknown account) or depends on a failed
  one is `flagged` and opens a review; central balances never go negative; the disputed amount is placed
  on hold at the receiver. Then clear pool-lock for that pool's members [N-02].
- Review actions (operator, via dashboard): approve (apply), reject (release hold, no transfer),
  hold (keep). Every action is recorded with operator and time.

---

## 9. Configuration

### 9.1 Files and merge order
`baseline.toml` (team) → `working.toml` (proposals; may not repeat a baseline key: startup error) →
testbench overrides file at `BITMESH_OVERRIDES` (testbench only; may override any key; production
ignores it and logs a warning if the variable is set). The merged configuration and the overrides are
written into every testbench run folder.

### 9.2 `working.toml` keys (values pending team review)

| Key | Value | Tag |
|---|---|---|
| `central.check_interval_seconds` | 20 | P-09 |
| `central.failed_checks` | 3 | P-09 |
| `pool.probe_seconds` | 60 | P-09 |
| `pool.start_reports` | 5 | P-09 |
| `pool.min_members` | 10 | P-09 |
| `pool.gather_extend_seconds` | 60 | P-09 |
| `pool.member_settle_seconds` | 30 | P-05 |
| `roles.min_validators` | 4 | P-07 |
| `roles.backup_percent` | 10 | P-02 |
| `roles.min_battery_pct_stand` | 30 | P-05 |
| `roles.min_battery_pct_role` | 15 | P-05 |
| `election.weight_reliability` | 0.30 | P-05 |
| `election.weight_processing` | 0.25 | P-05 |
| `election.weight_battery` | 0.25 | P-05 |
| `election.weight_security` | 0.20 | P-05 |
| `election.security_score_tee` | 0.7 | P-05 |
| `election.security_score_strongbox` | 1.0 | P-05 |
| `election.agreement_percent` | 50 | P-05 |
| `election.ballot_seconds` | 30 | P-05 |
| `consensus.vote_deadline_ms` | 1000 | P-26 |
| `consensus.validator_failure_seconds` | 60 | P-26 |
| `whiteboard.heartbeat_ms` | 2000 | P-26 |
| `whiteboard.failover_missed` | 3 | P-26 |
| `clock.beacon_interval_ms` | 10000 | P-31 |
| `clock.max_offset_ms` | 30000 | P-31 |
| `auth.epoch_tolerance` | 1 | P-18 |
| `channel.rekey_messages` | 224 | P-16 |
| `channel.rekey_seconds` | 600 | P-16 |
| `block.interval_ms` | 5000 | P-12 |
| `block.max_decisions` | 100 | P-12 |
| `ledger.offline_cap` | 500000 | P-15 (= 5,000.00 in paise; placeholder) |
| `certs.balance_refresh_seconds` | 900 | P-28 |
| `certs.device_valid_days` | 365 | P-28 |
| `certs.issuer_valid_days` | 30 | P-19 |
| `sync.stable_checks` | 3 | P-37 |
| `sync.stable_window_seconds` | 60 | P-37 |
| `sync.stable_rtt_ms` | 1000 | P-37 |
| `sync.batch_decisions` | 500 | P-37 |
| `testbench.sim_nodes_default` | 10 | P-39 |
| `testbench.min_members` | 3 | P-07 |
| `testbench.initial_balance` | 1000000 | (testbench only) |

`baseline.toml` keys stay as they are (`roles.validator_percent`, `consensus.approval_must_exceed_percent`,
pool windows, `pool.production_max_nodes`, sync windows, `auth.hash_rotation_seconds`, performance targets,
device minimums). In testbench, `pool.min_members` is replaced by `testbench.min_members` unless overridden.

### 9.3 Environment variables

| Variable | Used by | Default |
|---|---|---|
| `BITMESH_MODE` | all | `production`; any value other than `production`/`testbench` stops startup |
| `BITMESH_CONFIG_DIR` | all | `backend/config` |
| `BITMESH_OVERRIDES` | all (testbench) | unset |
| `BITMESH_SIM_NODES` | node (testbench) | `testbench.sim_nodes_default` |
| `BITMESH_LISTEN_PORT` | node | 9000 (simulated node i uses 9000 + i) |
| `BITMESH_CONTROL_PORT` | node (testbench) | 8300 |
| `BITMESH_DATA_DIR` | node, central | `./data` |
| `BITMESH_CENTRAL_URL` | node, dashboard | `http://127.0.0.1:8100` |
| `BITMESH_CENTRAL_ROOT_PUB` | node (production) | unset (required) |
| `BITMESH_DASHBOARD_URL` | node | `http://127.0.0.1:8200` |
| `BITMESH_CONTROL_URL` | dashboard (testbench) | `http://127.0.0.1:8300` |
| `BITMESH_CENTRAL_DB_URL` | central | required |
| `BITMESH_RUN_DIR` | node, dashboard (testbench) | `backend/runs` |
| `BITMESH_NODE_TOKEN` / `BITMESH_VIEWER_TOKEN` / `BITMESH_OPERATOR_TOKEN` | dashboard, node | required |
| `BITMESH_CENTRAL_ADMIN_TOKEN` | central, dashboard | required |

Ports: central 8100, dashboard 8200, testbench control 8300, nodes 9000+, frontend dev server 5173.

---

## 10. Storage

### 10.1 Node (SQLite, one file per node in `BITMESH_DATA_DIR/<address>/node.db`)
`kv(key PK, value)` mode, pool_id, roles, pool-locked, certificates ·
`accounts(address PK, balance, last_nonce, pending_tx NULL, session_spent)` ·
`decisions(seq PK, tx_id UNIQUE, approved, bytes)` · `blocks(height PK, hash, bytes, acked_by_central)` ·
`my_txs(tx_id PK, direction, status, bytes, created_ms)` ·
`directory(address PK, peer_id, multiaddrs, mac, updated_ms)` · `audit(id PK, kind, time_ms, bytes)` ·
`replica(seq PK, kind, bytes)`.

### 10.2 Central (PostgreSQL)
`accounts(address PK, balance, last_nonce, pool_locked_pool_id NULL)` ·
`devices(address PK, signing_key, encryption_key, attestation, issued_ms, expires_ms, revoked)` ·
`transactions(tx_id PK, source central|pool, pool_id NULL, height NULL, seq NULL, status settled|flagged|held|rejected|pending (`pending` added by decision 0004), bytes, created_ms)` ·
`pools(pool_id PK, formed_ms, members, last_height, completed_ms NULL)` ·
`reviews(id PK, tx_id, reason, state open|approved|rejected|held, notes, created_ms, decided_by, decided_ms)` ·
`holds(id PK, address, amount, tx_id, active)` · `audit(id PK, pool_id, kind, time_ms, subject, detail)` ·
`keys(key_id PK, kind root|issuer, public_key, private_key_path, valid_until_ms)`.

---

## 11. Interfaces between components

### 11.1 Rust traits (locked signatures)
```rust
pub trait Clock: Send + Sync { fn now_ms(&self) -> u64; }
pub trait KeyStore: Send + Sync {
    fn address(&self) -> Address;
    fn signing_key(&self) -> PublicKey;            // 33 bytes
    fn encryption_key(&self) -> PublicKey;
    fn attestation(&self) -> Attestation;
    fn sign(&self, domain: &str, ssz: &[u8]) -> Signature;
    fn agree(&self, peer: &PublicKey) -> [u8; 32];  // ECDH with the encryption key
}
#[async_trait] pub trait Network: Send + Sync {
    async fn request(&self, to: &Address, env: Envelope) -> Result<Vec<Envelope>, NetError>;
    async fn send(&self, to: &Address, env: Envelope) -> Result<(), NetError>;
    fn publish(&self, topic: Topic, env: Envelope) -> Result<(), NetError>;
    fn session_mac_key(&self, peer: &Address) -> Option<[u8; 32]>;
    fn subscribe(&self) -> tokio::sync::mpsc::Receiver<NetEvent>;
}
pub trait NodeStore: Send { /* one method per table operation, defined in phase 3 task 1 */ }
#[async_trait] pub trait TelemetrySink: Send + Sync { async fn emit(&self, event: TelemetryEvent); }
#[async_trait] pub trait CentralLink: Send + Sync {
    async fn health(&self) -> Result<u32 /*rtt ms*/, NetError>;
    async fn call(&self, env: Envelope) -> Result<Envelope, NetError>;   // over WebSocket
}
```
Pure crates expose functions and plain structs; `pool` and `whiteboard` expose `step(state, event, now) -> (state, Vec<Action>)`.

### 11.2 Node ↔ central
`GET /health` → `{"ok": true, "time_ms": …}`; `GET /root-key` (testbench); `GET /enrol/challenge` →
`{"challenge": hex32, "expires_ms": …}` (single use, 5 minutes; the attestation must cover it); WebSocket `/ws`: binary frames,
each a section 6.1 frame; client authenticates by sending a signed envelope first (any message).

### 11.3 Node → dashboard (testbench; production observers later)
`POST /api/telemetry` (bearer `BITMESH_NODE_TOKEN`) with a JSON array of events matching
`contracts/schema/telemetry.schema.json`:
`{ node, time_ms, mode, roles[], pool_id, central_reachable, peers, battery_pct, bytes_sent, bytes_received, event: {kind, ...} }`
(byte counters are cumulative per node and transport);
kinds: `heartbeat`, `mode_changed`, `role_assigned`, `election_result`, `tx_decided` (tx_id, approved,
reason, latency_ms, yes, no), `vote_cast`, `block_created`, `sync_progress`, `network_interruption`,
`network_restored`, `suspicious`, `whiteboard_change`, `node_joined`, `node_left`.
`GET /api/testbench/conditions` → conditions JSON (11.5).

### 11.4 Dashboard service ↔ frontend (bearer viewer/operator token)
Read: `GET /api/status`, `/api/pools`, `/api/pools/{id}`, `/api/nodes`, `/api/elections`,
`/api/transactions`, `/api/sync`, `/api/audit`, `/api/reviews`, `/api/central/status`; live: WebSocket `/api/live`.
Operator: `POST /api/reviews/{id}/decision` (proxied to central).
Operator, testbench only (production returns 403 `not_testbench`): `GET/PUT /api/testbench/conditions`,
`POST /api/testbench/transactions`, `POST /api/testbench/load`, `POST /api/testbench/attack`, `POST /api/testbench/credit`,
`POST /api/testbench/runs` (`start`/`stop`), `GET /api/testbench/runs/{id}`.

### 11.5 Testbench conditions and control
Conditions JSON: `{ "central_reachable": {"*": bool, "<node index>": bool}, "delay_ms": int,
"jitter_ms": int, "loss_pct": int, "partitions": [[node indexes], ...], "battery": {"<index>": pct},
"offline_nodes": [indexes] }`. Nodes poll every second and apply it in the network condition layer.
Node control API (launcher, testbench only, port `BITMESH_CONTROL_PORT`):
`POST /sim/tx {from, to, amount}` → result; `POST /sim/load {tps, seconds}`;
`POST /sim/attack {kind: replay|tamper_h2|forge_h3|wrong_epoch, from, to}`; `GET /sim/nodes`.

### 11.6 Central read and admin API (bearer `BITMESH_CENTRAL_ADMIN_TOKEN`)
`GET /api/accounts/{address}`, `/api/transactions`, `/api/pools`, `/api/reviews`, `/api/audit`;
`POST /api/reviews/{id}/decision {action, notes, operator}`; testbench only: `POST /admin/credit {address, amount}`.

---

## 12. Production vs testbench

| Concern | production | testbench |
|---|---|---|
| Keys | Android keystore (phase 8) | `SoftwareKeyStore` from `auth/standins/` |
| Attestation | verified at enrolment (phase 9) | 0 simulated, accepted |
| Nodes per process | 1 | `BITMESH_SIM_NODES` |
| Battery, benchmark | measured | from conditions or random within 40–100% |
| Network conditions | real | condition layer applied |
| Overrides file | ignored | read and recorded |
| Control API, simulation endpoints | absent / 403 | enabled |
| `pool.min_members` | 10 | `testbench.min_members` |
| Root key | from `BITMESH_CENTRAL_ROOT_PUB` | `GET /root-key` |
| Run recording | off | `BITMESH_RUN_DIR/<UTC timestamp>/` with config, overrides, events.jsonl, metrics.json |

Testbench timings can be shortened via overrides (for example gathering 20 s) and are recorded with results.

---

## 13. Definition of done (every phase)
- All tests pass: `cargo test --workspace` and `pytest tests` (from `app/backend`), `npm test` (from `app/frontend`, phases 6–7).
- `python backend/tools/check_deps.py` passes.
- No hard-coded parameter; no `TODO` without an OPEN or P tag; no secret in Git.
- Shared test vectors pass in both languages.
- `modules.md` status lines updated for modules touched.
- Section 14 documentation complete for the phase: reference documents, build log, both READMEs.

---

## 14. Documentation rules

All documents go in `backend/docs/`. The project keeps exactly two READMEs (`backend/README.md`,
`frontend/README.md`). Write for a teammate who has not seen the code: plain language, real commands,
real file paths, no placeholders.

### 14.1 After every task
- Update the **reference document** for each component the task touched, in `docs/reference/`:

| Document | Covers |
|---|---|
| `contracts.md` | Message types, encodings, IDs, test vectors and how to regenerate them |
| `config-and-modes.md` | Every setting (baseline vs working), environment variables, mode differences, overrides |
| `node.md` | Each node crate: purpose, public interface, behaviour, settings used, errors, how to run its tests |
| `security.md` | Keys, certificates, proofs H1/H2/H3, secure channel, pool key, threat model as implemented |
| `central.md` | Central server: routes, WebSocket messages, database tables, enrolment, settlement, reviews |
| `dashboard.md` | Service routes, auth, telemetry, live updates, testbench controls, run folders |
| `frontend.md` | Sections, what each shows, how it gets data, how to run and test |
| `evaluation.md` | Scenarios, metrics, how to run them, how to read reports |
| `android.md`, `relay.md`, `local-networks.md` | Phases 8–11 |
| `operations.md` | Install prerequisites, start every component, ports, logs, data folders, resetting state, troubleshooting |

  Each entry states which `[P-xx]` proposals and `OPEN-xxx` items it implements or depends on.
- Describe behaviour as built. If code and blueprint differ, stop and ask (rule 0) instead of documenting the difference.
- Commit documentation together with the code of that task.

### 14.2 After every phase
- Write `docs/build-log/phase-NN.md`: what was built; commits; test commands and results (counts);
  choices the builder made itself; deviations (none allowed without a decision record); known limits;
  what the next phase relies on.
- Update `backend/README.md`: status line (phases done), "Getting started" (prerequisites and the
  commands to build, test and run everything that now works), "Run a testbench session" once phase 4
  is done, and links to the new reference documents.
- Update `frontend/README.md` from phase 6 on: install, run, test, build, and which sections work.
- Update `docs/modules.md` status lines and `docs/open-items.md` notes if an item's working answer is now implemented.

### 14.3 Rules
- A README or reference document never claims something works unless a test or a run in the build log shows it.
- Commands in documents are tested by running them before committing.
- Diagrams, if used, are Mermaid in Markdown.

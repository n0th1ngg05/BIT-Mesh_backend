# BIT-Mesh: Proposals for Undecided Items

**Status:** Proposals for team review. **Nothing here is a decision.**
**Prepared by:** Claude, at the request of Humza (developer), 2026-11-30.
**Approach:** keep every recorded decision; fill each gap with an established mechanism that fits it;
list problems with recorded decisions separately (section 12) without replacing them.

Until the team rules on an item, `parameters.md`, `config/baseline.toml`, `architecture.md` and
`open-items.md` stay unchanged. Accepted items move into them through `change-process.md`.

---

## How to review

Every proposal ends with a verdict line. Mark one:

- **Keep:** adopt as written.
- **Modify:** adopt with the change written in the notes.
- **Change:** reject; write what the team wants instead, or "leave open".

Section 16 is a one-page summary table for recording verdicts. Section 11a holds two gaps found while
this document was reviewed (N-01, N-02) and one question only the team can answer (Q-01). The proposals depend on each other;
the main dependencies are named under each item. Reviewing sections 1 and 2 first is recommended,
because most later items build on them.

Section references like "4.2" point to the Claude baseline document in `Decisions Based DOCS`.
"New tech" marks anything the team has not yet named; all of it is also listed in section 13.

---

## 1. Deployment model

### P-00 Production on real devices, simulated pool in test mode
**Gap:** the final product targets smartphones (8.1), but nothing records how a demo or test runs.
**Proposal:**
- `BITMESH_MODE=production`: phones are real pool nodes. The Rust node core is built as a library
  and embedded in the separate user-facing mobile app (see P-23). Keys live in phone secure hardware.
  ESP32 + LoRa relays extend range (P-35).
- `BITMESH_MODE=testbench`: the same node code runs many nodes on laptops. Each simulated node has
  software keys, simulated battery and processing figures, and a network layer that can add delay,
  loss and outages. Laptops on one LAN can each run part of the pool.
- Real ESP32 relays may be attached in either mode.

**Why:** one codebase serves both the product and the research evaluation, as Humza decided.
**Affects:** all modules. **Team verdict:** Keep / Modify / Change. Notes:

### P-00a Local connectivity without internet
**Gap:** the design stores IP/MAC addresses, so it assumes an IP network exists during an outage.
Phones do not form an IP mesh with each other by themselves.
**Proposal:** a pool runs over any local IP network that survives the outage, in this order:
1. a local Wi-Fi network whose internet uplink is down (router still powered);
2. a phone hotspot or Wi-Fi Direct group formed by a pool member;
3. ESP32 + LoRa relays for nodes out of Wi-Fi reach (small messages only, P-35).

The node treats each as a transport; nothing above `network` depends on which one is used.
**Why:** this is the main practical way phones reach each other offline.
**Risk:** hotspot and Wi-Fi Direct limit group size (often around 8–10 devices per hotspot), and iOS
restricts both. Large pools will usually need a surviving Wi-Fi network or several bridged groups.
Section 12, C-08. **New tech:** none (operating-system features). **Team verdict:** Keep / Modify / Change. Notes:

---

## 2. Identity, enrolment and trust

### P-29 Account identity (OPEN-029)
**Proposal:** an account is a key pair. The **account address** is the first 20 bytes of
SHA-256(public key), shown in hex. Balances, nonces and votes are keyed by address.
IP and MAC addresses stay in the whiteboard directory as *where to reach* an address, not as identity.
"Last balance of that IP" (4.2, 9.2) is read as "last balance of the account currently at that IP".
**Why:** IPs change between networks and can be spoofed; a key cannot be claimed without its private half.
**Key type:** ECDSA P-256 (secp256r1). It is the curve that both Android StrongBox/TEE keystores and the
Apple Secure Enclave can generate and keep in hardware, so the private key never leaves the device.
**Affects:** auth, transaction, ledger, whiteboard, central. Concern C-02. **Team verdict:** Keep / Modify / Change. Notes:

### P-28 Account creation and opening balances (OPEN-028)
**Proposal:**
1. Accounts are created only by the central server while the device is online (**enrolment**).
   The phone generates its key in secure hardware and sends the public key with a hardware
   attestation (P-20). How a real person is verified is outside this project.
2. The central server issues a **device certificate**: address, public key, attestation level,
   issue and expiry dates, signed by the central server's key.
3. Money enters accounts only through the central server. In testbench, an admin control credits
   test balances.
4. While online, each device holds a **balance certificate** from the central server: address,
   balance, last nonce, time, signed. It is refreshed after every transaction and every 15 minutes.

In a pool, validators seed each account's balance from the newest balance certificate the account
presents. These certificates are the "validator records from before decentralisation" used in
conflict review (11.1).
**Why:** an offline pool cannot know anyone's balance unless something trusted carried it in.
**Affects:** central/processing, central/records, auth, ledger, pool. **Team verdict:** Keep / Modify / Change. Notes:

### P-32 / P-33 First-time trust and fake nodes (OPEN-032, OPEN-033)
**Proposal:** a node may join a pool, vote or transact only with a valid, unexpired central device
certificate. Every pool message is signed by the sender's account key. Unenrolled devices are ignored.
The central server can revoke certificates; a revocation list travels with each device's balance
certificate refresh, so pools formed later know recent revocations.
**Why:** this closes fake-node (Sybil) vote-stuffing without any offline identity process.
**Limit:** a device revoked *after* a pool forms is only blocked at reconciliation.
**Team verdict:** Keep / Modify / Change. Notes:

### P-20 Hardware identity and attestation (OPEN-020)
**Proposal:** at enrolment the central server verifies platform attestation once:
Android Key Attestation (certificate chain to Google roots) or Apple App Attest. It records the level
in the device certificate: `strongbox`, `secure_enclave`, `tee`. Offline, peers trust the certificate
and do not re-verify attestation. Devices failing attestation are not enrolled (8.4 requires hardware
security). Testbench nodes carry the level `simulated`, which production refuses.
**New tech:** Android Key Attestation, Apple App Attest. **Team verdict:** Keep / Modify / Change. Notes:

---

## 3. Pool formation and election

### P-09 Trigger, waiting period and n (OPEN-009)
**Proposal:**
1. A device checks the central server every 20 s. **Loss** = 3 failed checks in a row (60 s waiting period).
2. It then asks reachable peers for 60 s whether they also lost the server.
3. If at least **5** devices (itself included) report loss, gathering starts. Fewer: stay in central
   mode and keep checking (one or a handful offline forms no pool, 1.6).
4. Gathering lasts 5 minutes, extended up to 10 if new nodes joined in the last 60 seconds (1.4).
5. Election needs at least **10** members (**n_min**). Fewer: keep gathering in 5-minute rounds.
   Testbench may override n_min down to 3 (team: no testing minimum).

**Why:** 5 reports rule out a single faulty phone; 10 members give enough validators to tolerate one failure.
**Team verdict:** Keep / Modify / Change. Notes:

### P-05 / P-06 Election and the four factors (OPEN-005, OPEN-006)
**Proposal:**
- **Factors decide who is elected; they do not weigh votes.** Each validator's transaction vote counts once.
- During gathering every node broadcasts a signed capability report. Factors, each scaled 0–1 across
  the pool:

| Factor | Weight | Measured how |
|---|---|---|
| Node reliability | 0.30 | Peers' measured reply rate and round-trip time to this node during gathering |
| Processing power | 0.25 | 1-second hashing benchmark run at gathering |
| Remaining battery | 0.25 | Reported level; candidates need at least 30%, and phones below 15% take no role |
| Security protocols | 0.20 | Attestation level in the device certificate: strongbox/secure_enclave 1.0, tee 0.7 |

- **Member list freeze:** when gathering ends, each node broadcasts the set of signed capability
  reports it holds, waits 30 s, and merges every set it receives. The merged set is the member list.
- Every node computes the same ranking from the same reports: score high to low, ties broken by
  SHA-256(address + pool ID). Pool ID = SHA-256 of the sorted member addresses.
- If ballots disagree, nodes merge member lists again before the repeat election.
- **Late arrivals** join as ordinary members by registering with the primary whiteboard, and go to the
  end of the standby list. Roles are not recalculated.
- **More than 50 reachable** (production maximum): the top 50 by score form the pool; the rest gather
  again as a separate pool.
- Top-ranked become validators, next relayers (P-07), the rest ordinary.
- **The vote** (1.4): each node signs the hash of the role list it computed. Roles take effect when
  more than 50% of members sign the same hash within 30 s. Otherwise, measurements are refreshed and the
  election repeats once, then gathering resumes.

**Why:** weighting votes by battery or CPU lets well-equipped devices outvote others and rests on
self-reported figures; measured reliability and certificate-based security are harder to fake.
**Team verdict:** Keep / Modify / Change. Notes:

### P-07 Rounding (OPEN-007)
**Proposal:** with N members:
- validators V = max(4, ⌈0.30 N⌉); relayers R = ⌈0.20 N⌉; whiteboard group = primary + ⌈0.10 N⌉ backups, drawn from the relayers.
- approvals needed = ⌊0.70 V⌋ + 1 (strictly more than 70%).

| N | V | Approvals | R | Backups |
|---|---|---|---|---|
| 10 | 4 | 3 | 2 | 1 |
| 50 | 15 | 11 | 10 | 5 |
| 100 | 30 | 22 | 20 | 10 |

The floor of 4 validators departs from 30% for pools under 14 nodes, so one validator can fail without
stopping all transactions.

**Testbench pools under 10 nodes:** the floor of 4 does not apply. V = max(1, ⌈0.30 N⌉),
R = max(1, ⌈0.20 N⌉), and the backup count shrinks so the whiteboard group fits inside the relayers
(zero backups if there is one relayer). Validators and relayers never overlap. Results from these
pools are labelled "below production minimum". **Team verdict:** Keep / Modify / Change. Notes:

### P-08 The remaining 50% (OPEN-008)
**Proposal:** ordinary members transact, forward messages when asked, and form the **standby list**
(by election rank) that replaces failed validators or whiteboards (P-26). No extra duties.
**Team verdict:** Keep / Modify / Change. Notes:

### P-01 Validator share 25% vs 30% (OPEN-001)
**Proposal:** 30%, as both baseline documents read; mark the matrix note "25% Validator — Done" superseded.
**Team verdict:** Keep / Modify / Change. Notes:

---

## 4. Whiteboard

### P-02 Who holds the whiteboard (OPEN-002)
**Proposal:** both statements hold, nested:
- all relayers (20%) keep the **directory** (address → IP, MAC, peer ID) and answer lookups (1.3);
- inside the relayers, the **whiteboard group** is one primary (best centrality: lowest median
  round-trip time to the other members, i.e. "nearest the centre of the hub", 3.5) plus backups
  equal to 10% of the pool, which keep the full whiteboard record (3.5, 9.3).

At 50 nodes: 10 relayers, of which 1 primary + 5 backups. **Team verdict:** Keep / Modify / Change. Notes:

### P-03 Summary or complete details (OPEN-003)
**Proposal:** the whiteboard stores the full signed transaction (all six fields plus signatures and the
vote certificate). The "summary" (4.3) is how it is displayed.
**Why:** a transaction has only six fields, so the summary and the full record are nearly the same; the
whiteboard must send "every detail" to the central server (10.1) and the conflict review needs signatures.
Ordinary nodes still cannot read others' transactions (7.5). **Team verdict:** Keep / Modify / Change. Notes:

### P-04 Backup whiteboards and vote counting (OPEN-004)
**Proposal:** validators send votes to the primary and all backups. The primary decides and publishes
the decision with a **vote certificate**: the signed votes themselves. Anyone can recount it.
Backups recount; a mismatch is logged as suspicious activity and triggers whiteboard failover (P-26).
**Why:** the whiteboard cannot fake an outcome, which meets the team's anti-corruption aim.
**Team verdict:** Keep / Modify / Change. Notes:

### P-11 Keeping whiteboard copies in step (OPEN-011)
**Proposal:** primary-to-backup replication. Every directory change, decision and block carries a
sequence number; backups acknowledge; a backup that sees a gap requests the missing range.
Relayers receive directory changes only. **Team verdict:** Keep / Modify / Change. Notes:

---

## 5. Networking

### P-10 Node interaction (OPEN-010)
**Proposal:**
- Point-to-point after a directory lookup (3.5) for transaction requests and votes.
- Pool-wide messages (election, decisions, blocks, time beacons) via libp2p **gossipsub** among members.
- Ordinary nodes ignore gossip content they are not entitled to read (7.5); private fields are
  encrypted to their recipients (P-19).

**New tech:** libp2p gossipsub. **Team verdict:** Keep / Modify / Change. Notes:

### P-16 Transports and secure channel (OPEN-016)
**Proposal:**
- **Discovery** (QUIC only, 3.2): local peers found by libp2p mDNS, then identify and peer exchange over
  libp2p QUIC. "Hopping" (1.4) = members share peer lists until gathering ends.
- **Committing transient state** (TCP, 3.2): transaction requests, votes, decisions, replication over
  libp2p TCP.
- **Secure channel**, "best of RLPx and BIP324" (3.3):

| Taken from | What |
|---|---|
| BIP324 | Fresh X25519 ephemeral keys per connection (forward secrecy); ChaCha20-Poly1305 packet encryption; rekey every 224 messages or 10 minutes |
| RLPx | Handshake authenticated with each node's long-term identity (here: signed by the account key and the device certificate) |
| Both | Keys derived with HKDF-SHA256 from the exchange |

**Placement:** the channel runs **inside** libp2p's own encryption (TLS 1.3 on QUIC, Noise on TCP),
as the first exchange on each connection. This means double encryption, which costs little on Wi-Fi and
avoids writing a replacement libp2p security layer.
**Alternative noted:** use libp2p's built-in Noise alone, which already provides most of this with less risk (C-05).
**New tech:** libp2p mDNS, identify; X25519, HKDF. **Team verdict:** Keep / Modify / Change. Notes:

### P-30 Message formats (OPEN-030)
**Proposal:** every message is an SSZ container, compressed with Snappy framing (3.4), with a 1-byte type
and a 1-byte version. Message set:
`CentralCheck`, `LossReport`, `CapabilityReport`, `RoleBallot`, `DirectoryLookup/Result`, `TxRequest`,
`ConsensusRequest`, `Vote`, `Decision` (with vote certificate), `Block`, `TimeBeacon`, `Heartbeat`,
`SyncBatch/SyncAck`, `BalanceCertificate`, `DeviceCertificate`, `AuditEvent`, `Telemetry`.
Definitions live in `contracts/`; Rust and Python implement them separately and must pass the same
test vectors (rule 6). Schemas are written field by field in the implementation plan.
**New tech:** SSZ libraries (`ethereum_ssz` in Rust; `remerkleable` in Python). **Team verdict:** Keep / Modify / Change. Notes:

### P-35 ESP32 + LoRa relay (OPEN-035)
**Proposal:**
- Firmware in **C with ESP-IDF** (C appears in the team's language list with no role).
- Radio: SX1262 in India's 865–867 MHz band. Check current local rules before field use.
- Phone ↔ ESP32 over Bluetooth Low Energy; ESP32 ↔ ESP32 over LoRa; store-and-forward with
  acknowledgements and duplicate suppression.
- It carries only compact pool messages (`TxRequest`, `Vote`, `Decision`, `Heartbeat`), not QUIC/TCP
  sessions or blocks. The node's `network` crate treats it as a third transport.

**Why:** LoRa carries a few kilobits per second; full libp2p sessions would not fit.
**Risk:** a LoRa hop takes far longer than 200 ms (C-03).
**New tech:** SX1262, BLE, ESP-IDF. **Team verdict:** Keep / Modify / Change. Notes:

---

## 6. Authentication and encryption

### P-17 Three-way hashing with three keys (OPEN-017)
**Proposal (closest workable reading of 6.2):** each transaction carries three proofs, made with three
different functions and keys and sent separately. The receiver accepts only if all three verify.
Like a Bloom filter, membership is accepted only when every hash agrees.

| Proof | Function and key | Proves | Checked by |
|---|---|---|---|
| H1 | HMAC-SHA256 with the connection session key (P-16) | Came over this authenticated link | The direct receiver |
| H2 | HMAC-SHA256 with the 60-second epoch key: HKDF(pool key, epoch number) | Pool member, created in the current minute (6.1) | Any pool member |
| H3 | ECDSA P-256 signature with the hardware-held account key | The account owner authorised it | Validators, whiteboard, central server |

"Sent separately": H1 travels in the channel frame; H2 and H3 travel as separate fields.
"Decrypted" (6.2) becomes "verified", because hash outputs cannot be decrypted (C-01). The transaction
body itself is encrypted by the channel (P-16).
**Team verdict:** Keep / Modify / Change. Notes:

### P-18 Rotating hash, HMAC and ChaCha20 (OPEN-018)
**Proposal:**
- Rotating hash = H2. Epoch = ⌊pool time / 60 s⌋; epochs current ±1 are accepted.
- **Pool key:** 32 random bytes made by the primary whiteboard at election, sent to each member
  encrypted to that member's key, replaced when a new pool forms.
- HMAC-SHA256 covers the SSZ-encoded transaction: ID, nonce, timestamp, sender, receiver, amount.
- ChaCha20 is used as ChaCha20-Poly1305 for all encryption (channel, and encrypted fields in gossip).

**Team verdict:** Keep / Modify / Change. Notes:

### P-19 Key exchange, provisioning and rotation (OPEN-019)
**Proposal:**
- Account key: generated in secure hardware at enrolment, never exported, rotated only by re-enrolment.
  Used for **signing only**.
- **Encryption key:** a second P-256 key per device for key agreement, listed in the device certificate.
  On Android 12+ it is created in the keystore; on Android 10–11 it is a software key stored encrypted
  by a keystore key, because hardware key agreement arrived in Android 12.
- Session keys: per connection (P-16), forward secret.
- Pool key: per pool session (P-18).
- Encrypted fields for a specific reader use ECDH with the reader's encryption key + HKDF + ChaCha20-Poly1305.
- Central server keys: an **offline root key**, whose public half ships with the app, signs a
  short-lived **online issuing key**; the issuing key signs device and balance certificates.

**Team verdict:** Keep / Modify / Change. Notes:

### P-31 Clock drift (OPEN-031)
**Proposal:** devices take time from the central server while online. In a pool, the primary whiteboard
broadcasts a signed time beacon every 10 s; nodes track their offset from it. Messages more than 30 s
off pool time are rejected. Epoch tolerance ±1 (P-18). **Team verdict:** Keep / Modify / Change. Notes:

### P-34 Threat model (OPEN-034)
**Proposal:**

| In scope (defended) | Out of scope (stated) |
|---|---|
| Eavesdropping, replay, tampering, man-in-the-middle | A compromised central server |
| Fake (unenrolled) nodes | Rooted devices with extracted keys (made hard by secure hardware) |
| Up to 29% dishonest or failed validators | Collusion of more than 29% of validators |
| A dishonest whiteboard (caught by vote certificates) | Radio jamming and denial of service |
| Double spending inside one pool | Coercion of users |
| Double spending across pools (detected, bounded, P-15) | Side-channel attacks on hardware |

**Team verdict:** Keep / Modify / Change. Notes:

---

## 7. Transactions, consensus and ledger

### P-25 Balances, reservations and updates (OPEN-025)
**Proposal:**
- Each validator and whiteboard keeps per account: `balance`, `last_nonce`, `pending` (zero or one
  transaction ID).
- **One transaction in flight per sending account.** A validator votes yes only if: nonce = last_nonce + 1,
  nothing pending, balance ≥ amount, amount within the offline cap (P-15), and all three proofs verify.
  It then marks the transaction pending.
- On an approved `Decision`, every copy debits the sender, credits the receiver, sets last_nonce and
  clears pending. On a rejected one, it clears pending.
- Copies that miss a decision fetch it from the whiteboard by sequence number.

**Why:** this prevents double spending inside one pool without extra voting rounds.
**Team verdict:** Keep / Modify / Change. Notes:

### P-26 Timeouts and failures (OPEN-026)
**Proposal:**
- Votes are counted against **all elected validators**; a missing vote counts as no.
- Vote deadline 1,000 ms after the consensus request, then the whiteboard decides with what it has.
  (200 ms remains the target for the typical case, 13.)
- A validator unreachable for 60 s is marked failed and replaced by the top of the standby list.
  This is failure replacement, not rotation (C-06).
- Primary whiteboard: heartbeat every 2 s; after 3 missed heartbeats, the highest-ranked backup takes over
  and announces itself by gossip.

**Team verdict:** Keep / Modify / Change. Notes:

### P-12 Chain structure (OPEN-012)
**Proposal:** a **pool chain** recorded by the primary whiteboard:
- block = pool ID, height, previous block hash, time, Merkle root of its decisions, list of decisions
  each with vote certificate; signed by the primary, countersigned by backups;
- a block every 5 s or 100 decisions, whichever is first; no empty blocks.

Ethereum supplies: account model, nonces, SSZ + Snappy, discovery ideas, RLPx-style authentication.
Bitcoin supplies: hash-linked blocks with Merkle roots, BIP324-style transport encryption.
**Team verdict:** Keep / Modify / Change. Notes:

### P-13 Ordering (OPEN-013)
**Proposal:** per account by nonce; across accounts by the whiteboard's decision sequence number.
**Team verdict:** Keep / Modify / Change. Notes:

### P-14 Finality (OPEN-014)
**Proposal:** two levels.
- **Pool-final:** a decision with a valid vote certificate. Balances update at once; the user sees
  "approved, pending settlement".
- **Settled:** after central revalidation (4.5). Blocks add tamper evidence; they do not change finality.

**Team verdict:** Keep / Modify / Change. Notes:

### P-15 Double spending across pools (OPEN-015)
**Proposal:** fully preventing it offline is impossible without special hardware counters, so it is
bounded and detected:
1. Inside a pool: P-25.
2. **Offline cap:** each account may spend at most a set amount per disruption session (proposed
   default 5,000 units, team to set), on top of its balance limit.
3. An account belongs to one pool at a time; joining a second pool needs the first pool's signed
   balance hand-over or starts from its last central balance certificate. Either way the nonce chain continues.
4. On reconciliation the central server sees two transactions with the same account and nonce and
   sends both to review (11.1). The loss is at most the cap.

**Team verdict:** Keep / Modify / Change. Notes:

---

## 8. Central server

### P-27 Normal-mode processing (OPEN-027)
**Proposal:** the phone sends the same signed transaction (H3 only; TLS replaces H1 and H2) over an
authenticated WebSocket. Inside one database transaction the server checks signature, nonce and balance,
commits, and returns a signed receipt plus fresh balance certificates for both parties.
**Team verdict:** Keep / Modify / Change. Notes:

### P-37 Reconnection and sync (OPEN-037)
**Proposal:**
- **Stable** = 3 successful health checks in a row over 60 s, each under 1,000 ms round trip.
- The primary whiteboard syncs the pool chain in batches of 500 decisions in block order. Each batch is
  acknowledged; a dropped connection resumes from the last acknowledged height. Records are idempotent by
  transaction ID.
- The pool keeps operating until the central server acknowledges the last batch, then returns to central
  mode. If sync is unfinished at 10 minutes, it continues and the delay is logged.
- Devices upload their own histories as they reconnect (10.2); the central server matches them to the chain.

**Team verdict:** Keep / Modify / Change. Notes:

---

## 9. Storage, software and hardware

### P-22 Storage engines (OPEN-022)
**Proposal:** **SQLite** (WAL mode) on every node, including phones; **PostgreSQL** for the central
server, in both modes. Pool data is kept until the central server confirms settlement, then pruned to
the device's own history.
**Why:** SQLite ships on Android and iOS and fits the 200–250 MB limit; PostgreSQL handles the central
server's concurrent writes. **New tech:** SQLite, PostgreSQL. **Team verdict:** Keep / Modify / Change. Notes:

### P-23 Language roles (OPEN-023)
**Proposal:**
- **Rust:** the whole node, built as a binary for laptops and as a library for phones.
- **Kotlin / Swift:** thin platform layers in the mobile app for secure-hardware keys, Bluetooth and
  background running, connected to the Rust library through generated bindings.
- **Flutter:** the user-facing app's screens, if that app team chooses Flutter (outside this codebase).
- **Python:** central server and dashboard service.
- **C:** ESP32 relay firmware (P-35).
- "One central software" (8.2) = one Rust node codebase for every device.

**New tech:** UniFFI (Rust-to-Kotlin/Swift bindings). **Team verdict:** Keep / Modify / Change. Notes:

### P-21 Device minimums and acceleration (OPEN-021)
**Proposal:** 64-bit ARM phone with 4+ cores, Android 10+ or iOS 15+, plus the recorded 4 GB RAM,
200–250 MB storage and secure hardware. Battery thresholds as in P-05. Hardware acceleration: use the
phone CPU's built-in AES/SHA instructions through standard Rust crypto libraries; no special hardware.
**Team verdict:** Keep / Modify / Change. Notes:

---

## 10. Dashboard, test mode and evaluation

### P-36 Dashboard stack and access (OPEN-036)
**Proposal:** frontend in **React + TypeScript (Vite)**; dashboard service and central server in
**FastAPI**, with WebSocket live updates. Two roles: viewer (read-only) and operator (system controls;
simulation controls only in testbench). The dashboard never edits balances, votes or records.
**New tech:** React, TypeScript, Vite, FastAPI. **Team verdict:** Keep / Modify / Change. Notes:

### P-40 How the dashboard sees pools (OPEN-040)
**Proposal:**
- Nodes emit signed `Telemetry` events (role, peers, votes, sync progress).
- **Testbench:** streamed live to the dashboard service over the LAN.
- **Production:** during an outage the dashboard cannot reach the pool. Telemetry is buffered in the
  pool and uploaded with the sync; the dashboard shows "last known" state until then. An optional
  **observer** device (enrolled, no vote) can stream live if it has any uplink.

**Team verdict:** Keep / Modify / Change. Notes:

### P-41 Network interruptions (OPEN-041)
**Proposal:** keep them out of the audit log (team decision), but show them live in the dashboard and
record them in testbench results, because evaluation measures recovery time. **Team verdict:** Keep / Modify / Change. Notes:

### P-39 Launching a simulated pool (OPEN-039)
**Proposal:** with `BITMESH_MODE=testbench`, the node program reads `BITMESH_SIM_NODES` (default 10) and
starts that many nodes in one process, each with its own port and software keys. Several laptops on one
LAN can each start a share; they find each other by discovery. In production the program runs exactly one
node and ignores `BITMESH_SIM_NODES`. Simulated keys are an approved-stand-in candidate (section 13).
**Team verdict:** Keep / Modify / Change. Notes:

### P-24 Throughput (OPEN-024)
**Proposal:** keep "depends" as the team decided, and report measured throughput. Working goal for the
report: at least 5 transactions per second for a 50-node pool on Wi-Fi. **Team verdict:** Keep / Modify / Change. Notes:

### P-38 Tests and measurements (OPEN-038)
**Proposal:** each testbench run saves its settings, overrides and results as one folder named by time.

| Scenario | Measures |
|---|---|
| Normal transactions at rising load | Latency (median, 95th percentile), throughput |
| Outage → pool formation | Time to form pool and elect roles |
| Replay, tampered and forged transactions | Rejection rate (expected 100%) |
| Validator failures up to 29% and beyond | Approval success; behaviour past the limit |
| Whiteboard failure | Failover time |
| Double-spend attempt inside a pool and across two pools | Blocked in-pool; detected and capped across pools |
| Reconnection | Sync time vs the 5–10 minute window; data completeness |
| Bandwidth | Peak and average vs the 10 Mbps limit |
| LoRa relay (hardware) | Message delay, loss and range |

Acceptance: every security scenario passes; latency and sync measured against targets and reported.
**Team verdict:** Keep / Modify / Change. Notes:

---

## 11. Team notes outside the baseline

### P-42 Matrix leftovers (OPEN-042)
**Proposal:** treat "Neural Networks Based Mesh", bit-switching, "break and reconstruct", the transformer
LLM and BitTorrent as dropped. Note that the more-than-70% validator vote already gives the
fault tolerance that BFT is used for (with up to 29% faulty). **This one is the team's call.**
**Team verdict:** Keep / Modify / Change. Notes:

### P-43 Mizan's and Prameya's alternative designs (OPEN-043)
**Proposal:** do not adopt either design. Several of their ideas reappear here in forms that fit the
baseline: per-account nonces and reservation (P-25), hardware trust levels (P-05, P-20), batch blocks
(P-12). **This one is the team's call.** **Team verdict:** Keep / Modify / Change. Notes:

---

## 11a. Gaps found while reviewing this document

### N-01 Central transactions while a pool is unsettled
**Gap:** a pool member might reach the central server through mobile data while its pool is still
offline. The central server would approve against a balance that misses the pool's debits.
**Proposal:** an account that joined a pool is **pool-locked** until the central server settles that
pool. A pool-locked device refuses central-mode transactions. Its balance certificate is marked
"in pool" and the central server rejects central transactions from it until settlement; it may only
upload its history (10.2), which triggers settlement of what it carries.
**Team verdict:** Keep / Modify / Change. Notes:

### N-02 Transactions that depend on a rejected one
**Gap:** if the central server rejects transaction A, the receiver may already have spent A's funds in B.
**Proposal:**
1. The central server replays the pool chain in block order against its own balances.
2. Every transaction that fails the replay, including dependants of a rejected one, is flagged and goes
   to review (11.1).
3. Central balances never go negative.
4. "Hold" freezes the disputed amount on the receiving account, not the whole account.

**Team verdict:** Keep / Modify / Change. Notes:

### Q-01 For the team: what must physically run and be measured?
Production is the final target and the testbench simulates it (P-00). The team still needs to say:
- Android only, or iOS too? (iOS adds App Attest, Secure Enclave and stricter local-network rules.)
- How many real phones and ESP32 + LoRa units will be available for measurements?
- Who integrates the Rust node library into the user-facing mobile app, and by when?

The answers set the build order and which hardware results appear in the report.
**Team answer:**

---

## 12. Concerns with recorded decisions

These decisions stay as recorded. Each concern explains what cannot work exactly as written and how the
proposals above handle it.

| ID | Recorded decision | Concern | Handled by |
|---|---|---|---|
| C-01 | 3-way hashing is "decrypted" by the receiver (6.2) | Hashes are one-way and cannot be decrypted; Bloom filters cannot be decrypted either | Read as three independent proofs that are verified (P-17) |
| C-02 | Balances recorded per IP (4.2, 9.2) | IPs change and can be spoofed | Keyed by account address; IP is only a locator (P-29) |
| C-03 | 200 ms latency (13) | Several network round trips plus up to 15 validator votes on phones is tight on Wi-Fi; over LoRa a single hop already exceeds it | 200 ms as a Wi-Fi target, measured; LoRa reported separately (P-26, P-38) |
| C-04 | 10 Mbps maximum bandwidth (13) | Applies to Wi-Fi; LoRa runs at kilobits per second | Limit applied per transport (P-35) |
| C-05 | Best of RLPx and BIP324 (3.3) | A custom handshake is easy to get wrong; libp2p Noise is proven | Custom mapping proposed, Noise noted as the safer alternative (P-16) |
| C-06 | No validator rotation (5.2) | Without replacement, failed validators can stop all approvals | Failure replacement only (P-26) |
| C-07 | Whiteboard as single coordinator (5.4) | Single point of failure and of trust | Backups, failover and vote certificates (P-04, P-26) |
| C-08 | IP/MAC directory (3.5) | Phones need a local IP network during an outage; hotspots limit group size; iOS is restrictive | Connectivity order in P-00a |
| C-09 | 5–10 minute gathering (1.4) | No pool transactions are possible during gathering | Stated as a known cost; window kept |
| C-10 | Double spending left open (4.4) | Offline double spending across pools can be limited, not prevented | Cap + detection + review (P-15) |
| C-11 | Self-reported battery and processing for selection (5.1) | Easy to inflate | Reliability measured by peers; security from certificates (P-05) |
| C-12 | 200–250 MB storage (8.4) | Pool chains grow during long outages | Pruning after settlement (P-22) |
| C-13 | Python central revalidates rules written in Rust | Two implementations can drift | Shared test vectors (rule 6) |
| C-14 | Account key also used for key agreement (P-19 draft) | Hardware key agreement needs Android 12, while the minimum is Android 10 | Separate encryption key (P-19) |

---

## 13. New technologies for approval

| Technology | Used for | Item |
|---|---|---|
| ECDSA P-256 keys | Account identity in phone secure hardware | P-29 |
| Android Key Attestation, Apple App Attest | Enrolment checks | P-20 |
| libp2p mDNS, identify, gossipsub | Discovery and pool-wide messages | P-10, P-16 |
| X25519, HKDF-SHA256, ChaCha20-Poly1305 | Secure channel and encrypted fields | P-16, P-19 |
| `ethereum_ssz` (Rust), `remerkleable` (Python) | SSZ encoding | P-30 |
| SQLite, PostgreSQL | Storage | P-22 |
| UniFFI | Rust library on phones | P-23 |
| FastAPI | Central server and dashboard service | P-36 |
| React, TypeScript, Vite | Dashboard frontend | P-36 |
| ESP-IDF (C), SX1262, Bluetooth LE | Relay | P-35 |
| Software keys, simulated battery and network | Testbench stand-ins | P-00, P-39 |

---

## 14. Proposed parameter values

Not in `baseline.toml` until accepted.

| Parameter | Proposed value | Item |
|---|---|---|
| Central health check interval | 20 s | P-09 |
| Failed checks before loss | 3 | P-09 |
| Peer loss reports needed to start gathering | 5 (including self) | P-09 |
| Minimum members to elect (n_min) | 10 (testbench may go down to 3) | P-09 |
| Gathering | 5 min, extend to 10 if joins in last 60 s | P-09 |
| Minimum validators | 4 | P-07 |
| Whiteboard backups | ⌈10% of N⌉ | P-02, P-07 |
| Factor weights | reliability 0.30, processing 0.25, battery 0.25, security 0.20 | P-05 |
| Role battery minimum | 30% to stand; below 15% no role | P-05 |
| Election agreement | more than 50% sign the same role list within 30 s | P-05 |
| Vote deadline | 1,000 ms | P-26 |
| Validator failure | unreachable 60 s | P-26 |
| Whiteboard heartbeat / failover | every 2 s / after 3 missed | P-26 |
| Time beacon / maximum offset | 10 s / 30 s | P-31 |
| Epoch tolerance | ±1 epoch | P-18 |
| Session rekey | 224 messages or 10 min | P-16 |
| Block interval | 5 s or 100 decisions | P-12 |
| Balance certificate refresh | after each transaction and every 15 min | P-28 |
| Offline spending cap | 5,000 units per disruption session (team to set) | P-15 |
| Reconnection stability | 3 checks in 60 s, each under 1,000 ms | P-37 |
| Sync batch | 500 decisions | P-37 |
| Simulated nodes default | 10 | P-39 |
| Member list settle time | 30 s | P-05 |
| Testbench minimum | 3 nodes, small-pool role rule | P-07 |

---

## 15. Effects on the approved structure

If accepted, these need a decision record under `change-process.md`:
- `node/crates/ffi/`: phone bindings (P-23). New folder.
- `node/crates/network`: three transports (Wi-Fi/IP, LoRa bridge, simulated network in testbench).
- `node/crates/auth/standins/`: software keys for testbench (P-39).
- `node/crates/app`: multi-node launch in testbench (P-39).
- `contracts/`: the message set in P-30.
- `config/`: new section for accepted values from section 14.

No other change to folders, module responsibilities or dependency rules.

---

## 16. Review summary

| Item | Topic | Verdict (Keep / Modify / Change) | Notes |
|---|---|---|---|
| P-00 | Production vs testbench | | |
| P-00a | Local connectivity | | |
| P-29 | Account identity | | |
| P-28 | Enrolment and balances | | |
| P-32/33 | Trust and fake nodes | | |
| P-20 | Attestation | | |
| P-09 | Trigger and n | | |
| P-05/06 | Election and factors | | |
| P-07 | Rounding | | |
| P-08 | Remaining 50% | | |
| P-01 | 25% vs 30% | | |
| P-02 | Whiteboard holders | | |
| P-03 | Whiteboard data | | |
| P-04 | Backup counting | | |
| P-11 | Whiteboard replication | | |
| P-10 | Node interaction | | |
| P-16 | Transports and channel | | |
| P-30 | Message formats | | |
| P-35 | LoRa relay | | |
| P-17 | Three-way hashing | | |
| P-18 | Rotating hash and ChaCha20 | | |
| P-19 | Keys | | |
| P-31 | Clock | | |
| P-34 | Threat model | | |
| P-25 | Balances and reservation | | |
| P-26 | Timeouts and failures | | |
| P-12 | Chain structure | | |
| P-13 | Ordering | | |
| P-14 | Finality | | |
| P-15 | Cross-pool double spending | | |
| P-27 | Central processing | | |
| P-37 | Reconnection and sync | | |
| P-22 | Storage | | |
| P-23 | Languages | | |
| P-21 | Device minimums | | |
| P-36 | Dashboard stack | | |
| P-40 | Dashboard visibility | | |
| P-41 | Network interruptions | | |
| P-39 | Simulated pool launch | | |
| P-24 | Throughput | | |
| P-38 | Tests | | |
| P-42 | Matrix leftovers | | |
| P-43 | Alternative designs | | |
| N-01 | Pool-locked accounts | | |
| N-02 | Rejection replay and holds | | |
| Q-01 | Hardware and mobile scope | | |
| Section 12 | Concerns acknowledged | | |
| Section 13 | New technologies | | |
| Section 14 | Parameter values | | |
| Section 15 | Structure changes | | |

# BIT-Mesh message definitions

> Copy of master blueprint section 6 (`docs/blueprints/00-master-blueprint.md`); **master wins if they differ.**
> Machine-checked: `tests/test_telemetry_schema.py` verifies every message name of the type-code table appears here.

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
AttestationEvidence { sign_chain: List[BL[4096], 8], enc_chain: List[BL[4096], 8] }   [decision 0007]
                  the SSZ of this container is the `evidence` of an EnrolRequest with attestation 1 or 2 (certificates DER, leaf first)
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

"""Every container of master blueprint section 6.2 (Python mirror of ``messages.rs``).

Field names, order and limits must stay identical to the Rust definitions; the shared vectors prove it.
"""
from remerkleable.basic import boolean, uint8, uint16, uint32, uint64
from remerkleable.byte_arrays import ByteList
from remerkleable.complex import Container, List

from .types import Address, Hash32, Mac6, PublicKeyBytes, SignatureBytes


class TxBody(Container):
    nonce: uint64
    timestamp_ms: uint64
    sender: Address
    receiver: Address
    amount: uint64


class SignedTx(Container):
    body: TxBody
    h2: Hash32
    h3: SignatureBytes


class TxRequest(Container):
    tx: SignedTx
    h1: Hash32


class ConsensusRequest(Container):
    tx_id: Hash32
    sender: Address


class Vote(Container):
    tx_id: Hash32
    pool_id: Hash32
    validator: Address
    approve: boolean
    reason: uint8


class SignedVote(Container):
    vote: Vote
    signature: SignatureBytes


class Decision(Container):
    seq: uint64
    pool_id: Hash32
    tx: SignedTx
    approved: boolean
    votes: List[SignedVote, 64]


class DecisionFetch(Container):
    pool_id: Hash32
    from_seq: uint64
    to_seq: uint64


class Block(Container):
    pool_id: Hash32
    height: uint64
    prev_hash: Hash32
    time_ms: uint64
    merkle_root: Hash32
    decisions: List[Decision, 128]
    signature: SignatureBytes


class BlockAck(Container):
    pool_id: Hash32
    height: uint64
    block_hash: Hash32


class IssuerCertificate(Container):
    key_id: Hash32
    public_key: PublicKeyBytes
    valid_from_ms: uint64
    valid_until_ms: uint64
    root_signature: SignatureBytes


class DeviceCertificate(Container):
    address: Address
    signing_key: PublicKeyBytes
    encryption_key: PublicKeyBytes
    attestation: uint8
    issued_ms: uint64
    expires_ms: uint64
    issuer_key_id: Hash32
    signature: SignatureBytes


class BalanceCertificate(Container):
    address: Address
    balance: uint64
    last_nonce: uint64
    issued_ms: uint64
    in_pool: boolean
    revoked: List[Address, 1024]
    issuer_key_id: Hash32
    signature: SignatureBytes


class PeerRtt(Container):
    peer: Address
    rtt_ms: uint32
    success_pct: uint8


class CapabilityReport(Container):
    device_cert: DeviceCertificate
    issuer_cert: IssuerCertificate
    balance_cert: BalanceCertificate
    battery_pct: uint8
    bench_score: uint32
    rtts: List[PeerRtt, 64]
    peer_id: ByteList[64]
    multiaddrs: List[ByteList[128], 8]
    mac: Mac6


class SignedReport(Container):
    """A full signed Envelope (bytes) carrying a CapabilityReport."""

    envelope_bytes: ByteList[16384]


class LossReport(Container):
    lost_since_ms: uint64


class MemberSetAnnounce(Container):
    reports: List[SignedReport, 64]


class RoleList(Container):
    """Computed by every member, never sent on its own."""

    pool_id: Hash32
    validators: List[Address, 64]
    relayers: List[Address, 64]
    primary: Address
    backups: List[Address, 64]


class RoleBallot(Container):
    pool_id: Hash32
    role_list_hash: Hash32


class PoolKeyGrant(Container):
    pool_id: Hash32
    recipient: Address
    ephemeral_key: PublicKeyBytes
    nonce: ByteList[12]
    ciphertext: ByteList[64]


class MemberJoined(Container):
    report: SignedReport


class DirectoryLookup(Container):
    address: Address


class DirectoryResult(Container):
    found: boolean
    address: Address
    peer_id: ByteList[64]
    multiaddrs: List[ByteList[128], 8]
    mac: Mac6


class TimeBeacon(Container):
    pool_id: Hash32
    pool_time_ms: uint64


class Heartbeat(Container):
    pool_id: Hash32
    seq: uint64


class RoleChange(Container):
    pool_id: Hash32
    seq: uint64
    failed: Address
    replacement: Address
    role: uint8


class ReplicaUpdate(Container):
    pool_id: Hash32
    seq: uint64
    kind: uint8
    body: ByteList[1048576]


class ReplicaAck(Container):
    pool_id: Hash32
    seq: uint64


class SessionHello(Container):
    ephemeral_x25519: Hash32
    device_cert: DeviceCertificate
    issuer_cert: IssuerCertificate
    transcript_signature: SignatureBytes


class PoolInfo(Container):
    """``ballots`` and ``role_changes`` hold complete signed Envelope bytes (RoleBallot, RoleChange)."""

    pool_id: Hash32
    formed_ms: uint64
    members: List[Address, 64]
    roles: RoleList
    ballots: List[ByteList[2048], 64]
    role_changes: List[ByteList[1024], 64]


class AuditRecord(Container):
    kind: uint8
    time_ms: uint64
    pool_id: Hash32
    subject: Address
    detail: ByteList[256]


class SyncBatch(Container):
    pool_info: PoolInfo
    from_height: uint64
    blocks: List[Block, 64]
    audit: List[AuditRecord, 4096]


class SyncAck(Container):
    pool_id: Hash32
    up_to_height: uint64


class SyncComplete(Container):
    pool_id: Hash32
    final_height: uint64


class DeviceHistory(Container):
    txs: List[SignedTx, 4096]
    decisions: List[Decision, 4096]


class EnrolRequest(Container):
    challenge: Hash32
    signing_key: PublicKeyBytes
    encryption_key: PublicKeyBytes
    attestation: uint8
    evidence: ByteList[16384]


class AttestationEvidence(Container):
    # content of EnrolRequest.evidence for attestation 1 or 2 (decision 0007); DER certificates, leaf first
    sign_chain: List[ByteList[4096], 8]
    enc_chain: List[ByteList[4096], 8]


class EnrolResponse(Container):
    device_cert: DeviceCertificate
    issuer_cert: IssuerCertificate
    balance_cert: BalanceCertificate


class BalanceCertRequest(Container):
    address: Address


class BalanceCertResponse(Container):
    balance_cert: BalanceCertificate
    issuer_cert: IssuerCertificate


class CentralTxSubmit(Container):
    tx: SignedTx


class CentralTxReceipt(Container):
    tx_id: Hash32
    approved: boolean
    reason: uint8
    balance_cert: BalanceCertificate


class ErrorMsg(Container):
    code: uint16
    detail: ByteList[256]

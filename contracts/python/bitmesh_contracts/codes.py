"""Message type codes and enumerations (master blueprint 6.3 and 6.4). Mirror of ``codes.rs``."""
from enum import IntEnum


class MsgType(IntEnum):
    """Wire message type. Code 12 is reserved and never valid."""

    LossReport = 1
    CapabilityReport = 2
    MemberSetAnnounce = 3
    RoleBallot = 4
    PoolKeyGrant = 5
    MemberJoined = 6
    DirectoryLookup = 7
    DirectoryResult = 8
    TxRequest = 9
    ConsensusRequest = 10
    Decision = 11
    DecisionFetch = 13
    Block = 14
    BlockAck = 15
    TimeBeacon = 16
    Heartbeat = 17
    RoleChange = 18
    ReplicaUpdate = 19
    ReplicaAck = 20
    SessionHello = 21
    PoolInfo = 22
    SyncBatch = 23
    SyncAck = 24
    SyncComplete = 25
    DeviceHistory = 26
    EnrolRequest = 27
    EnrolResponse = 28
    BalanceCertRequest = 29
    BalanceCertResponse = 30
    CentralTxSubmit = 31
    CentralTxReceipt = 32
    ErrorMsg = 33
    SignedVote = 34


class Attestation(IntEnum):
    SIMULATED = 0
    TEE = 1
    STRONGBOX = 2


class Reason(IntEnum):
    OK = 0
    BAD_SIGNATURE = 1
    BAD_H2 = 2
    BAD_H1 = 3
    BAD_NONCE = 4
    PENDING_EXISTS = 5
    INSUFFICIENT_BALANCE = 6
    OVER_OFFLINE_CAP = 7
    STALE_TIMESTAMP = 8
    UNKNOWN_ACCOUNT = 9
    POOL_LOCKED = 10
    SAME_SENDER_RECEIVER = 11
    ZERO_AMOUNT = 12


class Role(IntEnum):
    ORDINARY = 0
    VALIDATOR = 1
    RELAYER = 2
    PRIMARY = 3
    BACKUP = 4


class ReplicaKind(IntEnum):
    DIRECTORY_ENTRY = 1
    DECISION = 2
    BLOCK = 3
    ROLE_CHANGE = 4
    MEMBER_JOINED = 5


class AuditKind(IntEnum):
    """Network interruptions are deliberately not an audit kind [P-41]."""

    NODE_JOINED = 1
    NODE_LEFT = 2
    ELECTION_RESULT = 3
    VOTE_RECORD = 4
    TX_APPROVED = 5
    TX_REJECTED = 6
    AUTH_FAILED = 7
    SUSPICIOUS = 8
    WHITEBOARD_CHANGE = 9
    SYNC_EVENT = 10


class ErrorCode(IntEnum):
    OK = 0
    MALFORMED = 1
    UNAUTHORISED = 2
    NOT_BUILT = 3
    UNDECIDED = 4
    NOT_TESTBENCH = 5
    CONFLICT = 6

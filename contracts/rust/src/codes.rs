//! Message type codes and enumerations (master blueprint 6.3 and 6.4).
use crate::types::ContractError;

macro_rules! coded_enum {
    ($(#[$doc:meta])* $name:ident : $repr:ty { $($variant:ident = $value:expr),+ $(,)? }) => {
        $(#[$doc])*
        #[repr($repr)]
        #[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
        pub enum $name { $($variant = $value),+ }
        impl TryFrom<$repr> for $name {
            type Error = ContractError;
            fn try_from(v: $repr) -> Result<Self, ContractError> {
                match v { $($value => Ok($name::$variant),)+ other => Err(ContractError::UnknownEnum(other as u64)) }
            }
        }
        impl $name {
            pub const ALL: &'static [$name] = &[$($name::$variant),+];
            pub fn code(self) -> $repr { self as $repr }
        }
    };
}

coded_enum!(
    /// Wire message type (master 6.3). Code 12 is reserved and never valid.
    MsgType: u8 {
        LossReport = 1, CapabilityReport = 2, MemberSetAnnounce = 3, RoleBallot = 4, PoolKeyGrant = 5,
        MemberJoined = 6, DirectoryLookup = 7, DirectoryResult = 8, TxRequest = 9, ConsensusRequest = 10,
        Decision = 11, DecisionFetch = 13, Block = 14, BlockAck = 15, TimeBeacon = 16, Heartbeat = 17,
        RoleChange = 18, ReplicaUpdate = 19, ReplicaAck = 20, SessionHello = 21, PoolInfo = 22,
        SyncBatch = 23, SyncAck = 24, SyncComplete = 25, DeviceHistory = 26, EnrolRequest = 27,
        EnrolResponse = 28, BalanceCertRequest = 29, BalanceCertResponse = 30, CentralTxSubmit = 31,
        CentralTxReceipt = 32, ErrorMsg = 33, SignedVote = 34,
    }
);

impl MsgType {
    pub fn name(self) -> String {
        format!("{self:?}")
    }
}

coded_enum!(
    /// Hardware attestation level (master 6.4).
    Attestation: u8 { Simulated = 0, Tee = 1, Strongbox = 2 }
);

coded_enum!(
    /// Vote reason and receipt reason (master 6.4).
    Reason: u8 {
        Ok = 0, BadSignature = 1, BadH2 = 2, BadH1 = 3, BadNonce = 4, PendingExists = 5,
        InsufficientBalance = 6, OverOfflineCap = 7, StaleTimestamp = 8, UnknownAccount = 9,
        PoolLocked = 10, SameSenderReceiver = 11, ZeroAmount = 12,
    }
);

coded_enum!(
    /// Node role (master 6.4).
    Role: u8 { Ordinary = 0, Validator = 1, Relayer = 2, Primary = 3, Backup = 4 }
);

coded_enum!(
    /// Replica update kind (master 6.4).
    ReplicaKind: u8 { DirectoryEntry = 1, Decision = 2, Block = 3, RoleChange = 4, MemberJoined = 5 }
);

coded_enum!(
    /// Audit record kind (master 6.4). Network interruptions are deliberately not here [P-41].
    AuditKind: u8 {
        NodeJoined = 1, NodeLeft = 2, ElectionResult = 3, VoteRecord = 4, TxApproved = 5, TxRejected = 6,
        AuthFailed = 7, Suspicious = 8, WhiteboardChange = 9, SyncEvent = 10,
    }
);

coded_enum!(
    /// `ErrorMsg.code` (master 6.4).
    ErrorCode: u16 {
        Ok = 0, Malformed = 1, Unauthorised = 2, NotBuilt = 3, Undecided = 4, NotTestbench = 5, Conflict = 6,
    }
);

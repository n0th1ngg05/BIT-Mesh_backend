//! BIT-Mesh consensus rules (master blueprint sections 8.2 and 8.3): role sizes, candidate scoring and
//! ranking, role assignment, stand-by list, vote tally and vote certificates. Pure functions, no I/O.
//! All parameters come from the caller (`config/baseline.toml` and `config/working.toml`); nothing is
//! hard-coded here.
mod certificate;
mod election;
mod sizes;
mod tally;

pub use certificate::verify_vote_certificate;
pub use election::{assign_roles, rank, role_list_hash, standby, Candidate, Ranked, RttMatrix, Weights};
pub use sizes::{role_sizes, RoleParams, RoleSizes};
pub use tally::{Tally, TallyState};

use bitmesh_contracts::Address;

/// Errors from the consensus rules.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ConsensusError {
    #[error("not enough eligible members: {needed} needed (validators plus one relayer), {eligible} eligible")]
    NotEnoughEligible { needed: usize, eligible: usize },
    #[error("the decision's outcome flag does not match its votes")]
    OutcomeMismatch,
    #[error("a vote does not belong to this transaction and pool")]
    VoteMismatch,
    #[error("the decision belongs to a different pool than the role list")]
    PoolMismatch,
    #[error("bad vote signature from {0:?}")]
    BadVoteSignature(Address),
    #[error("no public key known for validator {0:?}")]
    UnknownValidatorKey(Address),
}

//! Checking the votes attached to a decision (master 8.3 step 8).
use std::collections::{HashMap, HashSet};

use bitmesh_auth::verify;
use bitmesh_contracts::{address_from_key, tx_id, Address, Decision, PublicKeyBytes, RoleList};
use ssz::Encode;

use crate::ConsensusError;

/// Verify a decision's vote certificate against the pool's role list. Votes from non-validators and repeat
/// votes of a validator are ignored; the outcome is recomputed from the rest (approved when at least
/// `approvals` distinct validators said yes) and must equal the decision's flag. Returns that outcome.
pub fn verify_vote_certificate(
    decision: &Decision,
    roles: &RoleList,
    keys: &HashMap<Address, PublicKeyBytes>,
    approvals: usize,
) -> Result<bool, ConsensusError> {
    if roles.pool_id != decision.pool_id {
        return Err(ConsensusError::PoolMismatch);
    }
    let id = tx_id(&decision.tx.body);
    let mut seen: HashSet<Address> = HashSet::new();
    let mut yes = 0usize;
    for sv in decision.votes.iter() {
        let v = &sv.vote;
        if !roles.validators.contains(&v.validator) || !seen.insert(v.validator) {
            continue;
        }
        if v.tx_id != id || v.pool_id != decision.pool_id {
            return Err(ConsensusError::VoteMismatch);
        }
        let key = keys.get(&v.validator).ok_or(ConsensusError::UnknownValidatorKey(v.validator))?;
        if address_from_key(key) != v.validator || !verify(key, "vote", &v.as_ssz_bytes(), &sv.signature) {
            return Err(ConsensusError::BadVoteSignature(v.validator));
        }
        if v.approve {
            yes += 1;
        }
    }
    let outcome = yes >= approvals;
    if outcome == decision.approved { Ok(outcome) } else { Err(ConsensusError::OutcomeMismatch) }
}

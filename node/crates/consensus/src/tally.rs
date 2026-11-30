//! Vote tally for one transaction (master 8.3 steps 5-7).
use std::collections::HashSet;

use bitmesh_auth::verify;
use bitmesh_contracts::{address_from_key, Address, Hash32, PublicKeyBytes, SignedVote};
use ssz::Encode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TallyState {
    Pending,
    Approved,
    Rejected,
}

/// Collects validator votes. Only the first valid vote of each validator counts; votes from other members,
/// forged votes and votes for another transaction are ignored. The first decision is final, later votes
/// are still recorded.
#[derive(Debug, Clone)]
pub struct Tally {
    tx_id: Hash32,
    validators: HashSet<Address>,
    approvals: usize,
    votes: Vec<SignedVote>,
    seen: HashSet<Address>,
    yes: usize,
    no: usize,
    state: TallyState,
}

impl Tally {
    pub fn new(tx_id: Hash32, validators: &[Address], approvals: usize) -> Self {
        Tally {
            tx_id,
            validators: validators.iter().copied().collect(),
            approvals,
            votes: vec![],
            seen: HashSet::new(),
            yes: 0,
            no: 0,
            state: TallyState::Pending,
        }
    }

    /// Add a vote together with the voter's signing key; returns the state afterwards.
    pub fn add(&mut self, vote: &SignedVote, key: &PublicKeyBytes) -> TallyState {
        let v = &vote.vote;
        if v.tx_id != self.tx_id
            || !self.validators.contains(&v.validator)
            || self.seen.contains(&v.validator)
            || address_from_key(key) != v.validator
            || !verify(key, "vote", &v.as_ssz_bytes(), &vote.signature)
        {
            return self.state;
        }
        self.seen.insert(v.validator);
        self.votes.push(vote.clone());
        if v.approve { self.yes += 1 } else { self.no += 1 }
        if self.state == TallyState::Pending {
            let allowed_no = self.validators.len().saturating_sub(self.approvals);
            if self.yes >= self.approvals {
                self.state = TallyState::Approved;
            } else if self.no > allowed_no {
                self.state = TallyState::Rejected;
            }
        }
        self.state
    }

    pub fn votes(&self) -> &[SignedVote] {
        &self.votes
    }

    /// At the deadline every missing vote counts as no.
    pub fn finish_at_deadline(&mut self) -> TallyState {
        if self.state == TallyState::Pending {
            self.state = TallyState::Rejected;
        }
        self.state
    }
}

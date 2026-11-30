use std::collections::HashMap;

use bitmesh_contracts::{tx_id, Address, BalanceCertificate, Decision, Hash32, Reason, SignedTx};

/// Ledger parameters; `offline_cap` comes from `ledger.offline_cap` in the configuration [P-15].
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct LedgerParams {
    pub offline_cap: u64,
}

/// What the pool ledger knows about one account.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AccountState {
    pub balance: u64,
    pub last_nonce: u64,
    /// Total sent from this account inside the pool since it was seeded.
    pub session_spent: u64,
    /// Id of the transaction this validator has voted yes on and not yet seen decided.
    pub pending: Option<Hash32>,
}

/// Result of offering a decision to the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ApplyOutcome {
    /// Approved: money moved.
    Applied,
    /// Rejected: only the pending mark was cleared.
    Released,
    /// Decisions are missing: `missing_from` is the first seq still needed. Nothing was applied.
    Gap { missing_from: u64 },
    /// This seq was already applied. Nothing changed.
    Duplicate,
}

/// An approved decision that the ledger state cannot honour. Nothing is changed and the seq is not used.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum LedgerError {
    #[error("unknown account {0:?}")]
    UnknownAccount(Address),
    #[error("nonce is not last_nonce + 1")]
    BadNonce,
    #[error("balance is lower than the amount")]
    InsufficientBalance,
    #[error("credit would overflow the receiver's balance")]
    Overflow,
    #[error("sender and receiver are the same account")]
    SameAccount,
    #[error("block has no decisions")]
    EmptyBlock,
    #[error("block does not link to the previous block")]
    BadPrevHash,
    #[error("block Merkle root does not match its decisions")]
    BadMerkleRoot,
    #[error("bad block signature")]
    BadBlockSignature,
}

struct Entry {
    state: AccountState,
    cert_issued_ms: u64,
}

pub struct Ledger {
    params: LedgerParams,
    accounts: HashMap<Address, Entry>,
    next_seq: u64,
}

impl Ledger {
    pub fn new(params: LedgerParams) -> Self {
        Ledger { params, accounts: HashMap::new(), next_seq: 1 }
    }

    /// Load balance certificates. For each address the certificate with the newest `issued_ms` wins; a
    /// newer certificate for a known account replaces balance and nonce but keeps spending and the pending mark.
    pub fn seed(&mut self, certs: &[(Address, BalanceCertificate)]) {
        for (address, c) in certs {
            match self.accounts.get_mut(address) {
                Some(e) if c.issued_ms <= e.cert_issued_ms => {}
                Some(e) => {
                    e.state.balance = c.balance;
                    e.state.last_nonce = c.last_nonce;
                    e.cert_issued_ms = c.issued_ms;
                }
                None => {
                    let state = AccountState { balance: c.balance, last_nonce: c.last_nonce, session_spent: 0, pending: None };
                    self.accounts.insert(*address, Entry { state, cert_issued_ms: c.issued_ms });
                }
            }
        }
    }

    /// The ledger part of a validator's vote, in master 8.3 order: both accounts known (9), nonce is
    /// last_nonce + 1 (4), nothing pending (5), balance covers the amount (6), session spending stays within
    /// the offline cap (7). Does not change anything; call `reserve` after a yes vote.
    pub fn check_vote(&self, tx: &SignedTx) -> Result<(), Reason> {
        let b = &tx.body;
        let (Some(sender), Some(_receiver)) = (self.accounts.get(&b.sender), self.accounts.get(&b.receiver)) else {
            return Err(Reason::UnknownAccount);
        };
        let s = &sender.state;
        if s.last_nonce.checked_add(1) != Some(b.nonce) {
            return Err(Reason::BadNonce);
        }
        if s.pending.is_some() {
            return Err(Reason::PendingExists);
        }
        if s.balance < b.amount {
            return Err(Reason::InsufficientBalance);
        }
        if u128::from(s.session_spent) + u128::from(b.amount) > u128::from(self.params.offline_cap) {
            return Err(Reason::OverOfflineCap);
        }
        Ok(())
    }

    /// Mark the sender's transaction pending (after a yes vote).
    pub fn reserve(&mut self, tx: &SignedTx) {
        if let Some(e) = self.accounts.get_mut(&tx.body.sender) {
            e.state.pending = Some(tx_id(&tx.body));
        }
    }

    /// Apply a decision whose vote certificate has already been verified. Decisions must arrive in `seq`
    /// order starting at 1: an older seq is a duplicate, a newer one reports the gap and applies nothing.
    pub fn apply(&mut self, d: &Decision) -> Result<ApplyOutcome, LedgerError> {
        if d.seq < self.next_seq {
            return Ok(ApplyOutcome::Duplicate);
        }
        if d.seq > self.next_seq {
            return Ok(ApplyOutcome::Gap { missing_from: self.next_seq });
        }
        let b = &d.tx.body;
        let id = tx_id(b);
        if !d.approved {
            if let Some(e) = self.accounts.get_mut(&b.sender) {
                if e.state.pending == Some(id) {
                    e.state.pending = None;
                }
            }
            self.next_seq += 1;
            return Ok(ApplyOutcome::Released);
        }
        // approved: check everything first so a failure changes nothing
        if b.sender == b.receiver {
            return Err(LedgerError::SameAccount);
        }
        let sender = self.accounts.get(&b.sender).ok_or(LedgerError::UnknownAccount(b.sender))?;
        let receiver = self.accounts.get(&b.receiver).ok_or(LedgerError::UnknownAccount(b.receiver))?;
        if sender.state.last_nonce.checked_add(1) != Some(b.nonce) {
            return Err(LedgerError::BadNonce);
        }
        let new_sender_balance = sender.state.balance.checked_sub(b.amount).ok_or(LedgerError::InsufficientBalance)?;
        let new_receiver_balance = receiver.state.balance.checked_add(b.amount).ok_or(LedgerError::Overflow)?;
        let new_spent = sender.state.session_spent.saturating_add(b.amount);

        let s = &mut self.accounts.get_mut(&b.sender).expect("checked above").state;
        s.balance = new_sender_balance;
        s.last_nonce = b.nonce;
        s.session_spent = new_spent;
        if s.pending == Some(id) {
            s.pending = None;
        }
        self.accounts.get_mut(&b.receiver).expect("checked above").state.balance = new_receiver_balance;
        self.next_seq += 1;
        Ok(ApplyOutcome::Applied)
    }

    pub fn account(&self, a: &Address) -> Option<AccountState> {
        self.accounts.get(a).map(|e| e.state.clone())
    }

    /// The next decision sequence number this ledger expects.
    pub fn next_seq(&self) -> u64 {
        self.next_seq
    }
}

//! BIT-Mesh pool ledger (master blueprint 8.3 steps 4 and 7): per-account state seeded from balance
//! certificates, the validator's ledger checks with reservations, and applying certified decisions.
//! Pure, no I/O.
mod ledger;

pub use ledger::{AccountState, ApplyOutcome, Ledger, LedgerError, LedgerParams};

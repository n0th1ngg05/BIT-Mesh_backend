//! BIT-Mesh pool ledger (master blueprint 8.3 steps 4 and 7): per-account state seeded from balance
//! certificates, the validator's ledger checks with reservations, and applying certified decisions.
//! Pure, no I/O.
mod blocks;
mod ledger;

pub use blocks::{block_hash, verify_block, BlockBuilder};

pub use ledger::{AccountState, ApplyOutcome, Ledger, LedgerError, LedgerParams};

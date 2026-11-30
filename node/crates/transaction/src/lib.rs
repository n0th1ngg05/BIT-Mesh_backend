//! Transaction building and stateless checks (pure; no I/O). Stateful checks (nonce, pending, balance, cap)
//! belong to the ledger; the H1 check belongs to the network layer, which owns session keys.
pub mod build;
pub mod check;

pub use build::build_tx;
pub use check::{check_stateless, StatelessParams};

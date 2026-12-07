//! Node storage (master 10.1, 11.1): the `NodeStore` trait and its SQLite implementation.
//!
//! Every method takes `&self`; a store is owned by one node and is `Send`, not `Sync`.
mod sqlite;

pub use sqlite::SqliteStore;

use bitmesh_contracts::{Address, AuditRecord, Block, Decision, DirectoryResult, Hash32, SignedTx};

#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),
    #[error("stored bytes could not be decoded: {0}")]
    Decode(String),
    /// A row with the same key but different content already exists.
    #[error("conflict: {0}")]
    Conflict(String),
    #[error("invalid argument: {0}")]
    Invalid(String),
    #[error("file error: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, StoreError>;

/// What a node remembers about one account (master 10.1 `accounts`). The runtime converts to and from the ledger's state;
/// this crate may not depend on the ledger.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StoredAccount {
    pub balance: u64,
    pub last_nonce: u64,
    pub pending_tx: Option<Hash32>,
    pub session_spent: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TxDirection {
    Sent,
    Received,
}

/// One of the node's own transactions. `status` is free text: the master does not list its values (OPEN-052).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MyTx {
    pub tx_id: Hash32,
    pub direction: TxDirection,
    pub status: String,
    pub tx: SignedTx,
    pub created_ms: u64,
}

pub trait NodeStore: Send {
    fn get_kv(&self, key: &str) -> Result<Option<Vec<u8>>>;
    fn put_kv(&self, key: &str, value: &[u8]) -> Result<()>;

    fn load_accounts(&self) -> Result<Vec<(Address, StoredAccount)>>;
    fn save_account(&self, address: &Address, account: &StoredAccount) -> Result<()>;

    /// Idempotent for an identical decision; a different decision under the same seq, or the same transaction under
    /// another seq, is `StoreError::Conflict`.
    fn put_decision(&self, decision: &Decision) -> Result<()>;
    /// Decisions with `seq >= from`, in seq order.
    fn decisions_from(&self, from: u64) -> Result<Vec<Decision>>;

    fn put_block(&self, block: &Block) -> Result<()>;
    /// Blocks with `height >= from`, in height order.
    fn blocks_from(&self, from: u64) -> Result<Vec<Block>>;
    fn unacked_blocks(&self) -> Result<Vec<Block>>;
    /// Marks every block with `height <= up_to` as acknowledged by central.
    fn mark_blocks_acked(&self, up_to: u64) -> Result<()>;

    /// Inserts or updates by transaction id. `created_ms` is the transaction's own `timestamp_ms`.
    fn put_my_tx(&self, tx_id: &Hash32, direction: TxDirection, status: &str, tx: &SignedTx) -> Result<()>;
    fn my_txs(&self) -> Result<Vec<MyTx>>;

    /// Only found results are stored (`Invalid` otherwise).
    fn upsert_directory(&self, result: &DirectoryResult, now_ms: u64) -> Result<()>;
    fn lookup_directory(&self, address: &Address) -> Result<Option<DirectoryResult>>;

    /// Returns the new row id (increasing).
    fn append_audit(&self, record: &AuditRecord) -> Result<u64>;
    /// Rows with `id >= from`, oldest first.
    fn audit_from(&self, from: u64) -> Result<Vec<(u64, AuditRecord)>>;

    fn put_replica(&self, seq: u64, kind: u8, bytes: &[u8]) -> Result<()>;
    fn replica_from(&self, from: u64) -> Result<Vec<(u64, u8, Vec<u8>)>>;
}

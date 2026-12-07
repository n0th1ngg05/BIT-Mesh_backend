//! Blocks (master 6.2 `Block`, 5 Merkle root, 8.4 [P-12]): batches of decisions, hash-linked and signed
//! by the primary with domain `block`.
use bitmesh_auth::{verify, KeyStore};
use bitmesh_contracts::{container_hash, merkle_root, Block, Decision, Hash32, PublicKeyBytes, SignatureBytes};
use ssz::Encode;
use ssz_derive::Encode;
use ssz_types::typenum::U128;
use ssz_types::VariableList;

use crate::LedgerError;

/// `Block` without `signature`: what the primary signs.
#[derive(Encode)]
struct BlockBody {
    pool_id: Hash32,
    height: u64,
    prev_hash: Hash32,
    time_ms: u64,
    merkle_root: Hash32,
    decisions: VariableList<Decision, U128>,
}

fn body_of(b: &Block) -> BlockBody {
    BlockBody {
        pool_id: b.pool_id,
        height: b.height,
        prev_hash: b.prev_hash,
        time_ms: b.time_ms,
        merkle_root: b.merkle_root,
        decisions: b.decisions.clone(),
    }
}

/// Hash of a block: SHA-256 of the SSZ of the whole signed block (RULING: the contract names `block_hash`
/// in `BlockAck` but does not say what is hashed).
pub fn block_hash(b: &Block) -> Hash32 {
    container_hash(b)
}

fn decision_root(decisions: &[Decision]) -> Option<Hash32> {
    let leaves: Vec<Hash32> = decisions.iter().map(container_hash).collect();
    merkle_root(&leaves)
}

/// Collects decisions and cuts blocks: due at `max_decisions` pending decisions or once `interval_ms` has
/// passed since the last block (or since `start_ms` for the first), never empty [P-12].
pub struct BlockBuilder {
    pool_id: Hash32,
    interval_ms: u64,
    max_decisions: usize,
    window_start_ms: u64,
    pending: Vec<Decision>,
}

impl BlockBuilder {
    /// `start_ms` is when the first interval begins (RULING: the interface in the plan has no start time,
    /// but the interval needs one).
    pub fn new(pool_id: Hash32, interval_ms: u64, max_decisions: usize, start_ms: u64) -> Self {
        BlockBuilder { pool_id, interval_ms, max_decisions: max_decisions.clamp(1, 128), window_start_ms: start_ms, pending: vec![] }
    }

    pub fn push(&mut self, d: Decision) {
        self.pending.push(d);
    }

    /// Decisions waiting for a block.
    pub fn pending_len(&self) -> usize {
        self.pending.len()
    }

    pub fn due(&self, now_ms: u64) -> bool {
        !self.pending.is_empty()
            && (self.pending.len() >= self.max_decisions || now_ms.saturating_sub(self.window_start_ms) >= self.interval_ms)
    }

    /// Cut a block from up to `max_decisions` pending decisions, in order. `prev` is the previous block;
    /// without one this is height 1 with an all-zero `prev_hash` (RULING). `None` if nothing is pending.
    pub fn build(&mut self, ks: &dyn KeyStore, now_ms: u64, prev: Option<&Block>) -> Option<Block> {
        if self.pending.is_empty() {
            return None;
        }
        let take = self.pending.len().min(self.max_decisions);
        let taken: Vec<Decision> = self.pending.drain(..take).collect();
        let root = decision_root(&taken).expect("non-empty");
        let (height, prev_hash) = match prev {
            Some(p) => (p.height + 1, block_hash(p)),
            None => (1, Hash32([0; 32])),
        };
        let mut block = Block {
            pool_id: self.pool_id,
            height,
            prev_hash,
            time_ms: now_ms,
            merkle_root: root,
            decisions: VariableList::new(taken).expect("at most 128"),
            signature: SignatureBytes([0; 64]),
        };
        block.signature = ks.sign("block", &body_of(&block).as_ssz_bytes());
        self.window_start_ms = now_ms;
        Some(block)
    }
}

/// Check a block: not empty, `prev_hash` matches, Merkle root matches its decisions, and the primary's
/// signature. Chain height and each decision's vote certificate are checked by the caller.
pub fn verify_block(b: &Block, prev_hash: &Hash32, primary_key: &PublicKeyBytes) -> Result<(), LedgerError> {
    if b.decisions.is_empty() {
        return Err(LedgerError::EmptyBlock);
    }
    if b.prev_hash != *prev_hash {
        return Err(LedgerError::BadPrevHash);
    }
    if decision_root(&b.decisions) != Some(b.merkle_root) {
        return Err(LedgerError::BadMerkleRoot);
    }
    if !verify(primary_key, "block", &body_of(b).as_ssz_bytes(), &b.signature) {
        return Err(LedgerError::BadBlockSignature);
    }
    Ok(())
}

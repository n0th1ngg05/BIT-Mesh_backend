//! Pool chain upload (master 8.1 REINTEGRATING, 8.5, 6.2 `SyncBatch`/`SyncAck`/`SyncComplete`, proposal P-37).
//!
//! The primary (or a backup that takes over) sends the pool chain to central in batches of whole blocks, from the first
//! height central has not acknowledged, and finishes with `SyncComplete`. A dropped connection is retried with the
//! same batch: central treats a batch it already holds as a duplicate and answers with the acknowledgement again.
use std::sync::Arc;
use std::time::Duration;

use bitmesh_auth::{seal_envelope, KeyStore};
use bitmesh_contracts::{
    AuditRecord, Block, CentralLink, Clock, DeviceHistory, Envelope, ErrorMsg, MsgType, NetError, PoolInfo, SyncAck, SyncBatch,
    SyncComplete,
};
use ssz::{Decode, Encode};
use ssz_types::VariableList;

/// Largest payload one envelope carries (master 6.1: 1 MiB).
pub const MAX_PAYLOAD: usize = 1_048_576;
/// Blocks per `SyncBatch` and audit records per `SyncBatch` (master 6.2).
const MAX_BLOCKS: usize = 64;
const MAX_AUDIT: usize = 4096;

#[derive(Debug, Clone, Copy)]
pub struct SyncParams {
    /// `sync.batch_decisions` (P-37).
    pub batch_decisions: usize,
    /// Pause before a failed call is repeated. No configuration key exists for it [OPEN-063].
    pub retry_ms: u64,
}

#[derive(Debug, thiserror::Error)]
pub enum SyncError {
    #[error("block {0} is too large for one message")]
    BlockTooLarge(u64),
    #[error("central did not acknowledge any further height")]
    NoProgress,
    #[error("{0}")]
    Net(#[from] NetError),
}

type Result<T> = std::result::Result<T, SyncError>;

/// Builds the next `SyncBatch` from the blocks and audit records still to send. Returns the batch, how many blocks and
/// how many audit records it used.
///
/// A batch holds whole blocks, at most `max_decisions` decisions (a single block always goes, even when it has more)
/// and at most 64 blocks, and never more than one message can carry. Audit records go with the first batch whose last
/// block is not older than they are; the last batch also takes whatever is left [OPEN-063].
pub fn next_batch(info: &PoolInfo, blocks: &[Block], audit: &[AuditRecord], max_decisions: usize) -> Result<(SyncBatch, usize, usize)> {
    let mut take = 0usize;
    let mut decisions = 0usize;
    for b in blocks.iter().take(MAX_BLOCKS) {
        if take > 0 && decisions + b.decisions.len() > max_decisions {
            break;
        }
        decisions += b.decisions.len();
        take += 1;
    }
    let assemble = |k: usize, audit_limit: usize| -> Result<(SyncBatch, usize)> {
        let used = &blocks[..k];
        let last_batch = k == blocks.len();
        let n = match used.last() {
            Some(last) => {
                let by_time = audit.iter().take_while(|a| a.time_ms <= last.time_ms).count();
                (if last_batch { audit.len() } else { by_time }).min(MAX_AUDIT).min(audit_limit)
            }
            None => audit.len().min(MAX_AUDIT).min(audit_limit),
        };
        let batch = SyncBatch {
            pool_info: info.clone(),
            from_height: used.first().map(|b| b.height).unwrap_or(0),
            blocks: VariableList::new(used.to_vec()).map_err(|_| SyncError::BlockTooLarge(used.first().map(|b| b.height).unwrap_or(0)))?,
            audit: VariableList::new(audit[..n].to_vec()).map_err(|_| SyncError::BlockTooLarge(0))?,
        };
        Ok((batch, n))
    };
    let mut audit_limit = usize::MAX;
    loop {
        let (batch, n) = assemble(take, audit_limit)?;
        if batch.as_ssz_bytes().len() <= MAX_PAYLOAD {
            return Ok((batch, take, n));
        }
        if take > 1 {
            take -= 1;
        } else if n > 0 {
            audit_limit = n / 2;
        } else {
            return Err(SyncError::BlockTooLarge(blocks.first().map(|b| b.height).unwrap_or(0)));
        }
    }
}

fn reply_payload(reply: &Envelope, want: MsgType) -> std::result::Result<Vec<u8>, NetError> {
    let got = reply.msg_type().map_err(|e| NetError::BadFrame(e.to_string()))?;
    if got == MsgType::ErrorMsg {
        let err = ErrorMsg::from_ssz_bytes(reply.payload.as_slice()).map_err(|e| NetError::BadFrame(format!("{e:?}")))?;
        return Err(NetError::Refused(format!("central error {}: {}", err.code, String::from_utf8_lossy(err.detail.as_slice()))));
    }
    if got != want {
        return Err(NetError::Refused(format!("expected {want:?}, central sent {got:?}")));
    }
    Ok(reply.payload.as_slice().to_vec())
}

/// Central says "done" with `ErrorMsg{code: 0}` (the master names no other reply for `SyncComplete` or `DeviceHistory`) [OPEN-063].
fn expect_ok(reply: &Envelope) -> std::result::Result<(), NetError> {
    let got = reply.msg_type().map_err(|e| NetError::BadFrame(e.to_string()))?;
    if got != MsgType::ErrorMsg {
        return Err(NetError::Refused(format!("expected an ok reply, central sent {got:?}")));
    }
    let err = ErrorMsg::from_ssz_bytes(reply.payload.as_slice()).map_err(|e| NetError::BadFrame(format!("{e:?}")))?;
    if err.code != 0 {
        return Err(NetError::Refused(format!("central error {}: {}", err.code, String::from_utf8_lossy(err.detail.as_slice()))));
    }
    Ok(())
}

pub struct SyncEngine {
    link: Arc<dyn CentralLink>,
    ks: Arc<dyn KeyStore>,
    clock: Arc<dyn Clock>,
    params: SyncParams,
}

impl SyncEngine {
    /// The plan hands the engine the node store; a store is not `Sync` and belongs to the runtime's task, so the runtime
    /// reads blocks and audit records itself and passes them in [OPEN-063].
    pub fn new(link: Arc<dyn CentralLink>, ks: Arc<dyn KeyStore>, clock: Arc<dyn Clock>, params: SyncParams) -> SyncEngine {
        SyncEngine { link, ks, clock, params }
    }

    /// One request to central. A transport failure (closed, unreachable, timed out) is repeated after `retry_ms` with the same
    /// bytes, for as long as the caller lets the future run; an answer from central is returned (an `ErrorMsg` is an answer).
    async fn call(&self, msg_type: MsgType, payload: Vec<u8>) -> std::result::Result<Envelope, NetError> {
        loop {
            let env = seal_envelope(self.ks.as_ref(), msg_type, self.clock.now_ms(), payload.clone());
            match self.link.call(env).await {
                Ok(reply) => return Ok(reply),
                // central answered, or its answer cannot be read: sending the same bytes again will not change that
                Err(e @ (NetError::Refused(_) | NetError::BadFrame(_))) => return Err(e),
                Err(_) => tokio::time::sleep(Duration::from_millis(self.params.retry_ms)).await,
            }
        }
    }

    async fn send_batch(&self, batch: &SyncBatch) -> Result<u64> {
        let reply = self.call(MsgType::SyncBatch, batch.as_ssz_bytes()).await?;
        let ack = SyncAck::from_ssz_bytes(&reply_payload(&reply, MsgType::SyncAck)?).map_err(|e| NetError::BadFrame(format!("{e:?}")))?;
        Ok(ack.up_to_height)
    }

    /// Uploads the pool chain from the first height above `acked`, then sends `SyncComplete`. `progress` is called with the
    /// acknowledged height after every batch. Returns the final acknowledged height.
    pub async fn run_primary(
        &self,
        info: PoolInfo,
        mut blocks: Vec<Block>,
        audit: Vec<AuditRecord>,
        acked: u64,
        progress: &(dyn Fn(u64) + Send + Sync),
    ) -> Result<u64> {
        let mut acked = acked;
        blocks.retain(|b| b.height > acked);
        let (mut bi, mut ai) = (0usize, 0usize);
        while bi < blocks.len() {
            let (batch, used_blocks, used_audit) = next_batch(&info, &blocks[bi..], &audit[ai..], self.params.batch_decisions)?;
            let up_to = self.send_batch(&batch).await?;
            let sent_last = batch.blocks.last().map(|b| b.height).unwrap_or(0);
            if up_to >= sent_last {
                bi += used_blocks;
                ai += used_audit;
            } else {
                let moved = blocks[bi..bi + used_blocks].iter().take_while(|b| b.height <= up_to).count();
                if moved == 0 {
                    return Err(SyncError::NoProgress);
                }
                bi += moved;
            }
            acked = acked.max(up_to);
            progress(acked);
        }
        while ai < audit.len() {
            let (mut batch, _, used) = next_batch(&info, &[], &audit[ai..], self.params.batch_decisions)?;
            batch.from_height = acked + 1;
            self.send_batch(&batch).await?;
            ai += used.max(1);
        }
        let complete = SyncComplete { pool_id: info.pool_id, final_height: acked };
        expect_ok(&self.call(MsgType::SyncComplete, complete.as_ssz_bytes()).await?)?;
        Ok(acked)
    }

    /// Sends the device's own history, one message per chunk (see `build_history`).
    pub async fn upload_history(&self, chunks: Vec<DeviceHistory>) -> Result<()> {
        for chunk in chunks {
            expect_ok(&self.call(MsgType::DeviceHistory, chunk.as_ssz_bytes()).await?)?;
        }
        Ok(())
    }
}

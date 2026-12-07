//! Reintegration (master 8.1 REINTEGRATING, 8.5; proposal P-37): the pool chain goes to central, then every member's own history,
//! and the node returns to central mode. Readings the master leaves open are marked `[OPEN-063]`.
use bitmesh_audit::EventBody;
use bitmesh_contracts::{AuditKind, Block, PoolInfo};
use bitmesh_pool::{Mode as PoolMode, PoolEvent};
use bitmesh_sync::{build_history, SyncEngine, SyncParams};
use ssz::Decode;

use crate::runtime::{Internal, Node};

/// A sync that is still running after this long logs a `sync_event` audit record and a telemetry warning (plan, review focus),
/// and goes on. No configuration key exists for the 10 minutes [OPEN-063].
pub(crate) const SYNC_WARN_MS: u64 = 600_000;

/// What the runtime keeps while it reintegrates.
#[derive(Default)]
pub(crate) struct SyncState {
    pub started_ms: u64,
    /// This node should upload the pool chain (the primary at once; a backup if the pool is still locked after the stable window).
    pub want_chain: bool,
    pub chain_running: bool,
    pub chain_done: bool,
    pub history_running: bool,
    pub history_done: bool,
    pub retry_at_ms: u64,
    pub warned: bool,
    /// A balance certificate showed the pool locked at central: from then on `in_pool = false` means settled [OPEN-064].
    pub seen_locked: bool,
    pub tasks: Vec<tokio::task::JoinHandle<()>>,
}

impl SyncState {
    /// A backup that sees the pool settled at central has nothing to upload.
    fn seen_locked_and_settled(&self, settled: bool) -> bool {
        self.seen_locked && settled
    }

    pub fn reset(&mut self) {
        for t in self.tasks.drain(..) {
            t.abort();
        }
        *self = SyncState::default();
    }
}

impl Node {
    pub(crate) fn pool_info(&self) -> Option<PoolInfo> {
        let c = self.ctx.as_ref()?;
        let ballots = c.ballots.iter().filter_map(|b| bitmesh_contracts::ByteList::new(bitmesh_contracts::encode_frame(b)).ok()).collect::<Vec<_>>();
        let role_changes =
            c.role_change_envs.iter().filter_map(|b| bitmesh_contracts::ByteList::new(bitmesh_contracts::encode_frame(b)).ok()).collect::<Vec<_>>();
        Some(PoolInfo {
            pool_id: c.pool_id,
            formed_ms: c.formed_ms,
            members: ssz_types::VariableList::new(c.members.clone()).ok()?,
            roles: c.roles.clone(),
            ballots: ssz_types::VariableList::new(ballots).ok()?,
            role_changes: ssz_types::VariableList::new(role_changes).ok()?,
        })
    }

    fn engine(&self) -> SyncEngine {
        SyncEngine::new(
            self.central.clone(),
            self.ks.clone(),
            self.clock.clone(),
            SyncParams { batch_decisions: self.cfg.sync_batch_decisions, retry_ms: self.cfg.repeat_ms },
        )
    }

    /// `Action::StartReintegration`: the primary cuts a last block and uploads the chain; everybody waits for the pool to be
    /// settled at central and then uploads its own history.
    pub(crate) fn start_reintegration(&mut self) {
        let now = self.now();
        self.sync.reset();
        self.sync.started_ms = now;
        let is_primary = self.ctx.as_ref().is_some_and(|c| c.roles.primary == self.me);
        self.record_audit(AuditKind::SyncEvent, "reintegration started", self.me);
        if is_primary {
            self.sync.want_chain = true;
            let ks = self.ks.clone();
            let actions = self.ctx.as_mut().and_then(|c| c.wb.as_mut()).map(|wb| wb.flush_blocks(ks.as_ref(), now)).unwrap_or_default();
            self.exec_wb(actions);
            self.try_start_chain();
        }
    }

    pub(crate) fn try_start_chain(&mut self) {
        let now = self.now();
        if !self.sync.want_chain || self.sync.chain_running || self.sync.chain_done || now < self.sync.retry_at_ms {
            return;
        }
        let Some(info) = self.pool_info() else { return };
        // blocks central has not acknowledged, in height order; what is acknowledged is skipped (resume)
        let unacked: Vec<Block> = self.store.unacked_blocks().unwrap_or_default();
        let acked = match unacked.first() {
            Some(b) => b.height.saturating_sub(1),
            None => self.store.blocks_from(0).ok().and_then(|v| v.last().map(|b| b.height)).unwrap_or(0),
        };
        let pool_id = info.pool_id;
        let audit: Vec<_> = self.store.audit_from(0).unwrap_or_default().into_iter().map(|(_, r)| r).filter(|r| r.pool_id == pool_id).collect();
        let engine = self.engine();
        let tx = self.int_tx.clone();
        self.sync.chain_running = true;
        self.sync.tasks.push(tokio::spawn(async move {
            let progress = tx.clone();
            let r = engine.run_primary(info, unacked, audit, acked, &move |h| {
                let _ = progress.send(Internal::SyncProgress(h));
            })
            .await;
            let _ = tx.send(match r {
                Ok(h) => Internal::ChainSynced(h),
                Err(e) => Internal::SyncFailed(e.to_string()),
            });
        }));
    }

    pub(crate) fn try_start_history(&mut self) {
        let now = self.now();
        if self.sync.history_running || self.sync.history_done || now < self.sync.retry_at_ms {
            return;
        }
        let mine = self.store.my_txs().unwrap_or_default();
        let decisions = self.store.decisions_from(0).unwrap_or_default();
        let chunks = build_history(&mine, &decisions);
        let engine = self.engine();
        let tx = self.int_tx.clone();
        self.sync.history_running = true;
        self.sync.tasks.push(tokio::spawn(async move {
            let _ = tx.send(match engine.upload_history(chunks).await {
                Ok(()) => Internal::HistoryDone,
                Err(e) => Internal::SyncFailed(format!("history: {e}")),
            });
        }));
    }

    pub(crate) fn on_sync_internal(&mut self, i: Internal) {
        let now = self.now();
        match i {
            Internal::SyncProgress(h) => {
                let _ = self.store.mark_blocks_acked(h);
                self.tel(EventBody::SyncProgress { acked_height: h });
            }
            Internal::ChainSynced(h) => {
                self.sync.chain_running = false;
                self.sync.chain_done = true;
                self.tel(EventBody::SyncProgress { acked_height: h });
                self.record_audit(AuditKind::SyncEvent, &format!("pool chain acknowledged up to height {h}"), self.me);
                self.try_start_history();
            }
            Internal::HistoryDone => {
                self.sync.history_running = false;
                self.sync.history_done = true;
                self.record_audit(AuditKind::SyncEvent, "history uploaded", self.me);
                self.feed(PoolEvent::SyncFinished);
            }
            Internal::SyncFailed(why) => {
                // the chain or the history will be tried again after `repeat_ms`
                self.sync.chain_running = false;
                self.sync.history_running = false;
                self.sync.retry_at_ms = now + self.cfg.repeat_ms;
                self.record_audit(AuditKind::SyncEvent, &format!("sync attempt failed: {why}"), self.me);
            }
            _ => {}
        }
    }

    /// Called every tick while REINTEGRATING.
    pub(crate) fn sync_tick(&mut self) {
        if self.pool.mode != PoolMode::Reintegrating {
            return;
        }
        let now = self.now();
        if self.balance_cert.in_pool {
            self.sync.seen_locked = true;
        }
        let window_over = now.saturating_sub(self.sync.started_ms) >= self.cfg.pool.stable_window_ms;
        // `in_pool = false` only says "settled" once the lock was seen, or once the stable window passed without an upload [OPEN-064]
        let settled = !self.balance_cert.in_pool && (self.sync.seen_locked || now.saturating_sub(self.sync.started_ms) >= 2 * self.cfg.pool.stable_window_ms);
        // a backup, or a backup that became primary when the primary was lost during the sync
        let is_backup = self.ctx.as_ref().is_some_and(|c| c.roles.backups.contains(&self.me) || c.roles.primary == self.me);
        // a backup takes over the upload when the pool is still locked after the stable window [plan task 1]
        if is_backup && !self.sync.want_chain && !self.sync.seen_locked_and_settled(settled) && window_over {
            self.sync.want_chain = true;
            self.record_audit(AuditKind::SyncEvent, "backup takes over the chain upload", self.me);
        }
        self.try_start_chain();
        if self.sync.history_running || self.sync.history_done {
            // nothing
        } else if self.sync.chain_done || (!self.sync.want_chain && settled) {
            // the pool is settled at central (or my own upload settled it): my own history goes now
            self.try_start_history();
        }
        if !self.sync.warned && now.saturating_sub(self.sync.started_ms) >= SYNC_WARN_MS {
            self.sync.warned = true;
            let detail = "sync has not finished after 10 minutes; it goes on".to_string();
            self.record_audit(AuditKind::SyncEvent, &detail, self.me);
            self.tel(EventBody::Suspicious { detail });
        }
    }
}

/// Decodes a replicated block body (`ReplicaUpdate.kind == KIND_BLOCK`).
pub(crate) fn block_of(body: &[u8]) -> Option<Block> {
    Block::from_ssz_bytes(body).ok()
}

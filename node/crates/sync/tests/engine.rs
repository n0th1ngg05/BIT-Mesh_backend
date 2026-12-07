//! Phase 5, task 1: the node sync engine, tested against a stub of the central server (a `CentralLink` in memory).
use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bitmesh_auth::standins::SoftwareKeyStore;
use bitmesh_auth::{seal_envelope, KeyStore};
use bitmesh_contracts::samples::{block, decision, h32, list, pool_info, signed_tx};
use bitmesh_contracts::{
    AuditRecord, Block, ByteList, CentralLink, Clock, DeviceHistory, Envelope, ErrorMsg, ManualClock, MsgType, NetError, SyncAck,
    SyncBatch, SyncComplete,
};
use bitmesh_sync::{build_history, next_batch, SyncEngine, SyncError, SyncParams};
use rand::rngs::StdRng;
use rand::SeedableRng;
use ssz::{Decode, Encode};

const NOW: u64 = 1_800_000_000_000;

/// A block at `height` with `n` decisions, cut at `time_ms`.
fn blk(height: u64, n: usize, time_ms: u64) -> Block {
    let mut b = block(1);
    b.pool_id = h32(9);
    b.height = height;
    b.time_ms = time_ms;
    b.decisions = list((0..n).map(|i| decision(i as u8 + 1)).collect());
    b
}

fn audit(time_ms: u64) -> AuditRecord {
    AuditRecord { kind: 5, time_ms, pool_id: h32(9), subject: bitmesh_contracts::samples::addr(1), detail: ByteList::new(b"x".to_vec()).unwrap() }
}

#[derive(Default)]
struct Stub {
    batches: Mutex<Vec<SyncBatch>>,
    completes: Mutex<Vec<SyncComplete>>,
    histories: Mutex<Vec<DeviceHistory>>,
    /// Calls (1-based) that fail with `NetError::Closed` before reaching central, and calls whose reply is lost after central stored the batch.
    fail_before: Mutex<Vec<usize>>,
    lose_reply: Mutex<Vec<usize>>,
    refuse_complete: Mutex<bool>,
    calls: AtomicUsize,
    ks: Option<SoftwareKeyStore>,
}

fn reply(ks: &SoftwareKeyStore, t: MsgType, payload: Vec<u8>) -> Envelope {
    seal_envelope(ks, t, NOW, payload)
}

#[async_trait]
impl CentralLink for Stub {
    async fn health(&self) -> Result<u32, NetError> {
        Ok(5)
    }
    async fn call(&self, env: Envelope) -> Result<Envelope, NetError> {
        let n = self.calls.fetch_add(1, Ordering::SeqCst) + 1;
        if self.fail_before.lock().unwrap().contains(&n) {
            return Err(NetError::Closed);
        }
        let ks = self.ks.as_ref().unwrap();
        let out = match env.msg_type().unwrap() {
            MsgType::SyncBatch => {
                let b = SyncBatch::from_ssz_bytes(env.payload.as_slice()).unwrap();
                let up_to = b.blocks.last().map(|x| x.height).unwrap_or(b.from_height.saturating_sub(1));
                let pool_id = b.pool_info.pool_id;
                self.batches.lock().unwrap().push(b);
                reply(ks, MsgType::SyncAck, SyncAck { pool_id, up_to_height: up_to }.as_ssz_bytes())
            }
            MsgType::SyncComplete => {
                if *self.refuse_complete.lock().unwrap() {
                    return Ok(reply(ks, MsgType::ErrorMsg, ErrorMsg { code: 6, detail: ByteList::new(b"conflict".to_vec()).unwrap() }.as_ssz_bytes()));
                }
                self.completes.lock().unwrap().push(SyncComplete::from_ssz_bytes(env.payload.as_slice()).unwrap());
                reply(ks, MsgType::ErrorMsg, ErrorMsg { code: 0, detail: ByteList::new(vec![]).unwrap() }.as_ssz_bytes())
            }
            MsgType::DeviceHistory => {
                self.histories.lock().unwrap().push(DeviceHistory::from_ssz_bytes(env.payload.as_slice()).unwrap());
                reply(ks, MsgType::ErrorMsg, ErrorMsg { code: 0, detail: ByteList::new(vec![]).unwrap() }.as_ssz_bytes())
            }
            other => panic!("unexpected {other:?}"),
        };
        if self.lose_reply.lock().unwrap().contains(&n) {
            return Err(NetError::Closed);
        }
        Ok(out)
    }
}

fn engine(stub: Arc<Stub>, batch_decisions: usize) -> (SyncEngine, SoftwareKeyStore) {
    let mut rng = StdRng::seed_from_u64(3);
    let node = SoftwareKeyStore::generate(&mut rng);
    let clock: Arc<dyn Clock> = Arc::new(ManualClock::new(NOW));
    let ks: Arc<dyn KeyStore> = Arc::new(SoftwareKeyStore::generate(&mut StdRng::seed_from_u64(3)));
    (SyncEngine::new(stub, ks, clock, SyncParams { batch_decisions, retry_ms: 1 }), node)
}

fn stub() -> Arc<Stub> {
    Arc::new(Stub { ks: Some(SoftwareKeyStore::generate(&mut StdRng::seed_from_u64(99))), ..Default::default() })
}

#[test]
fn a_batch_holds_whole_blocks_up_to_the_decision_limit_and_never_more_than_64_blocks() {
    let blocks: Vec<Block> = (1..=10).map(|h| blk(h, 3, 1000 * h)).collect();
    let (b, used_blocks, _) = next_batch(&pool_info(1), &blocks, &[], 7).unwrap();
    assert_eq!(b.from_height, 1);
    assert_eq!(used_blocks, 2, "3 blocks would be 9 decisions");
    let one = vec![blk(1, 5, 1000)];
    assert_eq!(next_batch(&pool_info(1), &one, &[], 2).unwrap().1, 1, "a single block always goes, even when it is over the limit");
    let many: Vec<Block> = (1..=100).map(|h| blk(h, 1, h)).collect();
    assert_eq!(next_batch(&pool_info(1), &many, &[], 10_000).unwrap().1, 64);
}

#[test]
fn audit_records_travel_with_the_batch_whose_last_block_is_not_older_and_the_rest_with_the_last_batch() {
    let blocks: Vec<Block> = (1..=4).map(|h| blk(h, 3, 1000 * h)).collect();
    let records = vec![audit(500), audit(1500), audit(2500), audit(9000)];
    let (b, used_blocks, used_audit) = next_batch(&pool_info(1), &blocks, &records, 6).unwrap();
    assert_eq!((used_blocks, used_audit), (2, 2), "records at 500 and 1500 are not newer than block 2 (2000)");
    assert_eq!(b.audit.len(), 2);
    let (last, _, used_audit) = next_batch(&pool_info(1), &blocks[2..], &records[2..], 6).unwrap();
    assert_eq!((last.blocks.len(), used_audit), (2, 2), "the last batch also takes what is left");
}

#[test]
fn a_block_that_cannot_fit_in_one_message_is_an_error() {
    let mut b = blk(1, 1, 1);
    b.decisions = list((0..128).map(|i| { let mut d = decision(1); d.seq = i; d.tx = signed_tx(1); d }).collect());
    // one decision is about 600 bytes with the sample votes; 128 fit. Make each decision carry 64 big votes instead.
    let mut d = decision(1);
    d.votes = list((0..64).map(|i| bitmesh_contracts::samples::signed_vote(i as u8, true)).collect());
    let mut big = blk(1, 1, 1);
    big.decisions = list(vec![d; 128]);
    // 128 decisions of 64 votes is around 1.5 MiB
    assert!(matches!(next_batch(&pool_info(1), &[big], &[], 500), Err(SyncError::BlockTooLarge(1))));
    assert!(next_batch(&pool_info(1), &[b], &[], 500).is_ok());
}

#[tokio::test]
async fn run_primary_sends_batches_in_order_then_sync_complete_and_reports_progress() {
    let s = stub();
    let (e, _) = engine(s.clone(), 6);
    let blocks: Vec<Block> = (1..=5).map(|h| blk(h, 3, 1000 * h)).collect();
    let seen = Arc::new(Mutex::new(vec![]));
    let sink = seen.clone();
    let done = e.run_primary(pool_info(1), blocks, vec![audit(100)], 0, &move |h| sink.lock().unwrap().push(h)).await.unwrap();
    assert_eq!(done, 5);
    let sent: Vec<(u64, usize)> = s.batches.lock().unwrap().iter().map(|b| (b.from_height, b.blocks.len())).collect();
    assert_eq!(sent, vec![(1, 2), (3, 2), (5, 1)]);
    assert_eq!(*seen.lock().unwrap(), vec![2, 4, 5]);
    assert_eq!(s.completes.lock().unwrap().len(), 1);
    assert_eq!(s.completes.lock().unwrap()[0].final_height, 5);
}

#[tokio::test]
async fn it_resumes_from_the_first_unacknowledged_height_and_skips_what_is_acknowledged() {
    let s = stub();
    let (e, _) = engine(s.clone(), 6);
    let blocks: Vec<Block> = (1..=5).map(|h| blk(h, 3, 1000 * h)).collect();
    let done = e.run_primary(pool_info(1), blocks, vec![], 2, &|_| {}).await.unwrap();
    assert_eq!(done, 5);
    let first = s.batches.lock().unwrap()[0].from_height;
    assert_eq!(first, 3, "heights 1 and 2 were acknowledged before");
}

#[tokio::test]
async fn a_dropped_connection_is_retried_and_a_lost_acknowledgement_resends_the_same_batch() {
    let s = stub();
    *s.fail_before.lock().unwrap() = vec![2]; // the second call never reaches central
    *s.lose_reply.lock().unwrap() = vec![3]; // central stored batch 2 but the acknowledgement was lost
    let (e, _) = engine(s.clone(), 6);
    let blocks: Vec<Block> = (1..=4).map(|h| blk(h, 3, 1000 * h)).collect();
    let done = e.run_primary(pool_info(1), blocks, vec![], 0, &|_| {}).await.unwrap();
    assert_eq!(done, 4);
    let heights: Vec<u64> = s.batches.lock().unwrap().iter().map(|b| b.from_height).collect();
    assert_eq!(heights, vec![1, 3, 3], "batch 3..4 reached central twice; central treats the second as a duplicate");
    assert_eq!(s.completes.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn a_refused_sync_complete_is_an_error() {
    let s = stub();
    *s.refuse_complete.lock().unwrap() = true;
    let (e, _) = engine(s, 6);
    let r = e.run_primary(pool_info(1), vec![blk(1, 1, 1)], vec![], 0, &|_| {}).await;
    assert!(matches!(r, Err(SyncError::Net(NetError::Refused(_)))));
}

#[test]
fn history_is_the_nodes_own_transactions_with_their_decisions_in_messages_that_fit() {
    use bitmesh_storage::{MyTx, TxDirection};
    let mine: Vec<MyTx> = (1..=3u8)
        .map(|i| MyTx { tx_id: bitmesh_contracts::tx_id(&signed_tx(i).body), direction: TxDirection::Sent, status: "decided".into(), tx: signed_tx(i), created_ms: i as u64 })
        .collect();
    let decisions = vec![decision(1), decision(3), decision(9)];
    let h = build_history(&mine, &decisions);
    assert_eq!(h.len(), 1);
    assert_eq!(h[0].txs.len(), 3);
    assert_eq!(h[0].decisions.iter().map(|d| d.seq).collect::<Vec<_>>(), vec![decision(1).seq, decision(3).seq], "only decisions of my own transactions");
    // 400 decisions with 64 votes each do not fit in one message
    let mut d = decision(1);
    d.votes = list((0..64).map(|i| bitmesh_contracts::samples::signed_vote(i as u8, true)).collect());
    let chunks = build_history(&mine, &vec![d; 400]);
    assert!(chunks.len() > 1 && chunks.iter().all(|c| c.as_ssz_bytes().len() <= 1_048_576));
    assert_eq!(chunks.iter().map(|c| c.decisions.len()).sum::<usize>(), 400);
    assert_eq!(chunks.iter().map(|c| c.txs.len()).sum::<usize>(), 3, "every transaction exactly once");
    // more than 4096 transactions are split by count
    let many: Vec<MyTx> = (0..5000u64)
        .map(|i| { let mut t = signed_tx(1); t.body.nonce = i; MyTx { tx_id: bitmesh_contracts::tx_id(&t.body), direction: TxDirection::Sent, status: "decided".into(), tx: t, created_ms: i } })
        .collect();
    let chunks = build_history(&many, &[]);
    assert_eq!(chunks.iter().map(|c| c.txs.len()).sum::<usize>(), 5000);
    assert!(chunks.iter().all(|c| c.txs.len() <= 4096));
}

#[tokio::test]
async fn upload_history_sends_every_chunk_once() {
    let s = stub();
    let (e, _) = engine(s.clone(), 500);
    let h = vec![DeviceHistory { txs: list(vec![signed_tx(1)]), decisions: list(vec![decision(1)]) }, DeviceHistory { txs: list(vec![signed_tx(2)]), decisions: list(vec![]) }];
    e.upload_history(h).await.unwrap();
    assert_eq!(s.histories.lock().unwrap().len(), 2);
}

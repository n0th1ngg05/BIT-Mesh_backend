//! Phase 4, task 1: node storage (master 10.1).
use bitmesh_contracts::samples::{addr, bl, decision, h32, list, mac, signed_tx};
use bitmesh_contracts::{tx_id, AuditRecord, Block, DirectoryResult, SignedTx};
use bitmesh_storage::{MyTx, NodeStore, SqliteStore, StoreError, StoredAccount, TxDirection};

fn open() -> (tempfile::TempDir, SqliteStore) {
    let dir = tempfile::tempdir().unwrap();
    let store = SqliteStore::open(&dir.path().join("node.db")).unwrap();
    (dir, store)
}

fn dec(seq: u64) -> bitmesh_contracts::Decision {
    let mut d = decision(seq as u8);
    d.seq = seq;
    d
}

fn block(height: u64) -> Block {
    let mut b = bitmesh_contracts::samples::block(height as u8);
    b.height = height;
    b
}

#[test]
fn kv_round_trip_and_overwrite() {
    let (_d, s) = open();
    assert_eq!(s.get_kv("mode").unwrap(), None);
    s.put_kv("mode", b"pooled").unwrap();
    assert_eq!(s.get_kv("mode").unwrap().unwrap(), b"pooled");
    s.put_kv("mode", b"central").unwrap();
    assert_eq!(s.get_kv("mode").unwrap().unwrap(), b"central");
}

#[test]
fn accounts_round_trip_and_update() {
    let (_d, s) = open();
    assert!(s.load_accounts().unwrap().is_empty());
    let a = StoredAccount { balance: 100, last_nonce: 2, pending_tx: Some(h32(9)), session_spent: 7 };
    s.save_account(&addr(1), &a).unwrap();
    s.save_account(&addr(2), &StoredAccount { balance: 5, last_nonce: 0, pending_tx: None, session_spent: 0 }).unwrap();
    let mut loaded = s.load_accounts().unwrap();
    loaded.sort_by_key(|(a, _)| *a);
    assert_eq!(loaded.len(), 2);
    assert_eq!(loaded[0], (addr(1), a.clone()));
    s.save_account(&addr(1), &StoredAccount { pending_tx: None, balance: 90, ..a }).unwrap();
    let again = s.load_accounts().unwrap();
    assert_eq!(again.iter().find(|(x, _)| *x == addr(1)).unwrap().1.balance, 90);
    assert_eq!(again.iter().find(|(x, _)| *x == addr(1)).unwrap().1.pending_tx, None);
}

#[test]
fn decisions_are_kept_in_sequence_and_read_from_a_seq() {
    let (_d, s) = open();
    for seq in [3u64, 1, 2] {
        s.put_decision(&dec(seq)).unwrap();
    }
    let all = s.decisions_from(1).unwrap();
    assert_eq!(all.iter().map(|d| d.seq).collect::<Vec<_>>(), vec![1, 2, 3]);
    assert_eq!(s.decisions_from(3).unwrap().len(), 1);
    assert!(s.decisions_from(4).unwrap().is_empty());
    assert_eq!(all[1], dec(2));
}

#[test]
fn putting_the_same_decision_twice_is_fine_but_a_conflicting_one_is_refused() {
    let (_d, s) = open();
    s.put_decision(&dec(1)).unwrap();
    s.put_decision(&dec(1)).unwrap();
    let mut other = dec(1);
    other.approved = !other.approved;
    assert!(matches!(s.put_decision(&other), Err(StoreError::Conflict(_))));
    // the same transaction under a different seq is also a conflict (tx_id is unique)
    let mut moved = dec(1);
    moved.seq = 2;
    assert!(matches!(s.put_decision(&moved), Err(StoreError::Conflict(_))));
    assert_eq!(s.decisions_from(1).unwrap().len(), 1);
}

#[test]
fn blocks_round_trip_and_acks() {
    let (_d, s) = open();
    for h in 1..=3 {
        s.put_block(&block(h)).unwrap();
    }
    assert_eq!(s.blocks_from(2).unwrap().iter().map(|b| b.height).collect::<Vec<_>>(), vec![2, 3]);
    assert_eq!(s.blocks_from(1).unwrap()[0], block(1));
    assert_eq!(s.unacked_blocks().unwrap().len(), 3);
    s.mark_blocks_acked(2).unwrap();
    assert_eq!(s.unacked_blocks().unwrap().iter().map(|b| b.height).collect::<Vec<_>>(), vec![3]);
}

#[test]
fn my_txs_round_trip_and_status_update() {
    let (_d, s) = open();
    let tx: SignedTx = signed_tx(4);
    let id = tx_id(&tx.body);
    s.put_my_tx(&id, TxDirection::Sent, "pending", &tx).unwrap();
    let rows = s.my_txs().unwrap();
    assert_eq!(rows.len(), 1);
    assert_eq!(rows[0], MyTx { tx_id: id, direction: TxDirection::Sent, status: "pending".into(), tx: tx.clone(), created_ms: tx.body.timestamp_ms });
    s.put_my_tx(&id, TxDirection::Sent, "approved", &tx).unwrap();
    let rows = s.my_txs().unwrap();
    assert_eq!((rows.len(), rows[0].status.as_str()), (1, "approved"));
}

#[test]
fn directory_upsert_and_lookup() {
    let (_d, s) = open();
    let r = DirectoryResult { found: true, address: addr(5), peer_id: bl(6, 10), multiaddrs: list(vec![bl(7, 12), bl(8, 12)]), mac: mac(9) };
    assert_eq!(s.lookup_directory(&addr(5)).unwrap(), None);
    s.upsert_directory(&r, 1_000).unwrap();
    assert_eq!(s.lookup_directory(&addr(5)).unwrap().unwrap(), r);
    let newer = DirectoryResult { mac: mac(10), ..r.clone() };
    s.upsert_directory(&newer, 2_000).unwrap();
    assert_eq!(s.lookup_directory(&addr(5)).unwrap().unwrap().mac, mac(10));
    let missing = DirectoryResult { found: false, ..r };
    assert!(matches!(s.upsert_directory(&missing, 3_000), Err(StoreError::Invalid(_))));
}

#[test]
fn audit_is_append_only_with_increasing_ids() {
    let (_d, s) = open();
    let rec = |k: u8| AuditRecord { kind: k, time_ms: 100 + k as u64, pool_id: h32(1), subject: addr(2), detail: bl(3, 5) };
    let a = s.append_audit(&rec(1)).unwrap();
    let b = s.append_audit(&rec(2)).unwrap();
    assert!(b > a);
    let all = s.audit_from(0).unwrap();
    assert_eq!(all.len(), 2);
    assert_eq!(all[0], (a, rec(1)));
    assert_eq!(s.audit_from(b).unwrap().len(), 1);
}

#[test]
fn replica_log_round_trip() {
    let (_d, s) = open();
    s.put_replica(2, 1, b"two").unwrap();
    s.put_replica(1, 2, b"one").unwrap();
    assert_eq!(s.replica_from(1).unwrap(), vec![(1, 2, b"one".to_vec()), (2, 1, b"two".to_vec())]);
    assert_eq!(s.replica_from(2).unwrap().len(), 1);
}

#[test]
fn reopening_keeps_everything_and_wal_is_on() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("node.db");
    {
        let s = SqliteStore::open(&path).unwrap();
        assert_eq!(s.journal_mode().unwrap().to_lowercase(), "wal");
        s.put_kv("pool_id", b"abc").unwrap();
        s.put_decision(&dec(1)).unwrap();
        s.put_block(&block(1)).unwrap();
        s.save_account(&addr(1), &StoredAccount { balance: 1, last_nonce: 1, pending_tx: None, session_spent: 0 }).unwrap();
    }
    let s = SqliteStore::open(&path).unwrap();
    assert_eq!(s.get_kv("pool_id").unwrap().unwrap(), b"abc");
    assert_eq!(s.decisions_from(1).unwrap().len(), 1);
    assert_eq!(s.blocks_from(1).unwrap().len(), 1);
    assert_eq!(s.load_accounts().unwrap().len(), 1);
}

#[test]
fn a_file_that_is_not_a_database_is_an_error_not_a_panic() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("node.db");
    std::fs::write(&path, b"this is not sqlite at all, just some bytes that are long enough to look like a header").unwrap();
    assert!(SqliteStore::open(&path).is_err());
}

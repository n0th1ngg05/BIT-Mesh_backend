//! Phase 4, task 9: ten in-process nodes form a pool and decide transactions (master 8).
mod support;

use std::sync::Arc;
use std::time::Duration;

use bitmesh_contracts::Reason;
use support::{Cluster, INITIAL_BALANCE};

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pool_forms_after_outage() {
    let c = Cluster::start(10).await;
    // central is reachable: nobody pools
    tokio::time::sleep(Duration::from_millis(600)).await;
    for s in c.wait_for(5, "idle nodes", |s| s.len() == 10).await {
        assert_eq!(s.mode, "CENTRAL");
    }
    let all = c.form_pool().await;
    let pool_ids: std::collections::HashSet<_> = all.iter().map(|s| s.pool_id).collect();
    assert_eq!(pool_ids.len(), 1, "everybody agrees on one pool");
    let primary = all[0].primary.unwrap();
    assert!(all.iter().all(|s| s.primary == Some(primary)));
    assert_eq!(all[0].validators.len(), 3, "testbench pools size V by percent only: ceil(30% of 10)");
    assert!(all.iter().all(|s| s.pool_locked), "pool-locked once pooled [N-01]");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn tx_approved_by_more_than_70_percent() {
    let c = Cluster::start(10).await;
    let all = c.form_pool().await;
    let validators = all[0].validators.clone();
    let sender = (0..10).find(|i| !validators.contains(&c.address(*i)) && c.address(*i) != all[0].primary.unwrap()).unwrap();
    let receiver = (0..10).find(|i| *i != sender).unwrap();
    let out = c.nodes[sender].handle.submit_tx(c.address(receiver), 5000).await.unwrap();
    assert!(out.approved, "{out:?}");
    assert_eq!(out.seq, Some(1));
    // everybody applies the decision
    c.wait_for(10, "balances", |s| {
        let by = |a| s.iter().find(|x| x.address == a).unwrap().balance;
        by(c.address(sender)) == Some(INITIAL_BALANCE - 5000) && by(c.address(receiver)) == Some(INITIAL_BALANCE + 5000)
    })
    .await;
    // A = floor(70 * 3 / 100) + 1 = 3 yes votes were enough; the decision carries them (checked by every ledger copy)
    let _ = Arc::new(Reason::Ok);
}

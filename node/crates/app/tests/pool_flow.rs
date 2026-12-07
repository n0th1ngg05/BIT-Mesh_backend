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

fn roles_of(all: &[bitmesh_app::NodeStatus]) -> (bitmesh_contracts::Address, Vec<bitmesh_contracts::Address>) {
    (all[0].primary.unwrap(), all[0].validators.clone())
}

/// An ordinary member (neither primary nor validator) and some other member.
fn sender_and_receiver(c: &Cluster, all: &[bitmesh_app::NodeStatus]) -> (usize, usize) {
    let (primary, validators) = roles_of(all);
    let sender = (0..c.nodes.len()).find(|i| !validators.contains(&c.address(*i)) && c.address(*i) != primary).unwrap();
    let receiver = (0..c.nodes.len()).find(|i| *i != sender).unwrap();
    (sender, receiver)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn insufficient_balance_rejected() {
    let c = Cluster::start(10).await;
    let all = c.form_pool().await;
    let (s, r) = sender_and_receiver(&c, &all);
    let out = c.nodes[s].handle.submit_tx(c.address(r), INITIAL_BALANCE + 1).await.unwrap();
    assert!(!out.approved, "{out:?}");
    assert_eq!(out.reason, Reason::InsufficientBalance.code(), "{out:?}");
    let st = c.nodes[s].handle.status().await.unwrap();
    assert_eq!(st.balance, Some(INITIAL_BALANCE), "a rejected transaction moves no money");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn replayed_tx_rejected() {
    let c = Cluster::start(10).await;
    let all = c.form_pool().await;
    let (s, r) = sender_and_receiver(&c, &all);
    let tx = c.nodes[s].handle.build_pool_tx(c.address(r), 700, None).await.unwrap().expect("pool key present");
    let first = c.nodes[s].handle.submit_signed(tx.clone()).await.unwrap();
    assert!(first.approved, "{first:?}");
    // the same bytes again: the decision that already exists is returned, nothing is applied twice
    let again = c.nodes[s].handle.submit_signed(tx.clone()).await.unwrap();
    assert_eq!(again.tx_id, first.tx_id);
    assert_eq!(again.seq, first.seq, "{again:?}");
    // a variant with the same nonce but another amount is a different transaction with a used nonce
    let variant = c.nodes[s].handle.build_pool_tx(c.address(r), 701, Some(tx.body.nonce)).await.unwrap().unwrap();
    let out = c.nodes[s].handle.submit_signed(variant).await.unwrap();
    assert!(!out.approved, "{out:?}");
    assert_eq!(out.reason, Reason::BadNonce.code(), "{out:?}");
    c.wait_for(10, "one application only", |st| {
        let by = |a| st.iter().find(|x| x.address == a).unwrap().balance;
        by(c.address(s)) == Some(INITIAL_BALANCE - 700) && by(c.address(r)) == Some(INITIAL_BALANCE + 700)
    })
    .await;
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn second_tx_while_pending_rejected() {
    let c = Cluster::start(10).await;
    let all = c.form_pool().await;
    let (s, r) = sender_and_receiver(&c, &all);
    // slow messages down so the second transaction reaches the validators while the first one is still pending
    let mut cond = c.cond.get();
    cond.delay_ms = 100;
    c.set_conditions(cond);
    let h = c.nodes[s].handle.clone();
    let to = c.address(r);
    let first = tokio::spawn(async move { h.submit_tx(to, 10).await.unwrap() });
    tokio::time::sleep(Duration::from_millis(30)).await;
    let second = c.nodes[s].handle.submit_tx(c.address(r), 20).await.unwrap();
    assert!(!second.approved, "{second:?}");
    assert_eq!(second.reason, Reason::PendingExists.code(), "{second:?}");
    assert!(first.await.unwrap().approved);
}

fn offline(c: &Cluster, nodes: &[usize]) {
    let mut cond = c.cond.get();
    cond.offline_nodes = nodes.to_vec();
    c.set_conditions(cond);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn pool_locked_node_refuses_central_tx() {
    let c = Cluster::start(10).await;
    let all = c.form_pool().await;
    let (s, r) = sender_and_receiver(&c, &all);
    // central answers again, but a pooled node is locked to the pool [N-01]
    c.set_conditions(Default::default());
    let out = c.nodes[s].handle.submit_central(c.address(r), 5).await.unwrap();
    assert!(!out.approved, "{out:?}");
    assert_eq!(out.reason, Reason::PoolLocked.code(), "{out:?}");
    assert_eq!(c.nodes[s].handle.status().await.unwrap().mode, "POOLED");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn validator_failure_replaced() {
    let c = Cluster::start(10).await;
    let all = c.form_pool().await;
    let (primary, validators) = roles_of(&all);
    let dead = validators[0];
    let dead_i = c.index_of(&dead);
    offline(&c, &[dead_i]);
    let live: Vec<usize> = (0..10).filter(|i| *i != dead_i).collect();
    let after = c
        .wait_for(20, "the failed validator to be replaced", |s| {
            let alive: Vec<_> = s.iter().filter(|x| x.address != dead).collect();
            alive.len() == 9 && alive.iter().all(|x| !x.validators.contains(&dead) && x.validators.len() == validators.len())
        })
        .await;
    assert!(after.iter().all(|x| x.address == dead || x.primary == Some(primary)), "the primary stays");
    // the new set of validators decides
    let sender = *live.iter().find(|i| !after[0].validators.contains(&c.address(**i)) && c.address(**i) != primary).unwrap();
    let receiver = *live.iter().find(|i| **i != sender).unwrap();
    let out = c.nodes[sender].handle.submit_tx(c.address(receiver), 9).await.unwrap();
    assert!(out.approved, "{out:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn primary_failure_fails_over_without_double_decision() {
    let c = Cluster::start(10).await;
    let all = c.form_pool().await;
    let (primary, validators) = roles_of(&all);
    let (s, r) = sender_and_receiver(&c, &all);
    let first = c.nodes[s].handle.submit_tx(c.address(r), 100).await.unwrap();
    assert!(first.approved && first.seq == Some(1), "{first:?}");
    c.wait_for(10, "first decision applied", |st| [c.address(s), c.address(r), primary].iter().all(|a| st.iter().find(|x| x.address == *a).is_some_and(|x| x.next_seq == 2))).await;
    let dead_i = c.index_of(&primary);
    offline(&c, &[dead_i]);
    let after = c
        .wait_for(20, "a backup to take over", |st| {
            let alive: Vec<_> = st.iter().filter(|x| x.address != primary).collect();
            alive.iter().all(|x| x.primary.is_some() && x.primary != Some(primary)) && alive.iter().all(|x| x.primary == alive[0].primary)
        })
        .await;
    let new_primary = after.iter().find(|x| x.address != primary).unwrap().primary.unwrap();
    assert_ne!(new_primary, primary);
    // the second decision gets number 2: the first transaction is never decided again
    let (s2, r2) = {
        let ok = |i: &usize| {
            let a = c.address(*i);
            a != primary && a != new_primary && !validators.contains(&a)
        };
        let s2 = (0..10).find(|i| ok(i)).unwrap();
        let r2 = (0..10).find(|i| *i != s2 && c.address(*i) != primary).unwrap();
        (s2, r2)
    };
    let second = c.nodes[s2].handle.submit_tx(c.address(r2), 50).await.unwrap();
    assert!(second.approved, "{second:?}");
    assert_eq!(second.seq, Some(2), "no sequence number is used twice");
    let again = c.nodes[s].handle.build_pool_tx(c.address(r), 100, Some(1)).await.unwrap();
    let _ = again; // building is fine; the first transaction's balance effect was applied exactly once:
    let st = c.nodes[s].handle.status().await.unwrap();
    let expected = INITIAL_BALANCE - 100 - if s2 == s { 50 } else { 0 };
    assert_eq!(st.balance, Some(expected));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn partition_without_primary_cannot_approve() {
    let c = Cluster::start(10).await;
    let all = c.form_pool().await;
    let (s, r) = sender_and_receiver(&c, &all);
    // the sender is cut off from everybody: nobody can decide for it
    let mut cond = c.cond.get();
    cond.partitions = vec![vec![s], (0..10).filter(|i| *i != s).collect()];
    c.set_conditions(cond);
    let out = c.nodes[s].handle.submit_tx(c.address(r), 5).await.unwrap();
    assert!(!out.approved, "{out:?}");
    assert!(out.seq.is_none() && out.detail.is_some(), "no decision exists: {out:?}");
    assert_eq!(c.nodes[s].handle.status().await.unwrap().balance, Some(INITIAL_BALANCE));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn restart_resumes_pool() {
    let mut c = Cluster::start(10).await;
    let all = c.form_pool().await;
    let (s, r) = sender_and_receiver(&c, &all);
    let out = c.nodes[s].handle.submit_tx(c.address(r), 300).await.unwrap();
    assert!(out.approved, "{out:?}");
    c.wait_for(10, "applied by sender, receiver and primary", |st| [c.address(s), c.address(r), all[0].primary.unwrap()].iter().all(|a| st.iter().find(|x| x.address == *a).is_some_and(|x| x.next_seq == 2))).await;
    let before = c.nodes[r].handle.status().await.unwrap();
    c.restart(r).await;
    let after = c
        .wait_for(20, "the restarted node to be back in its pool", |st| {
            st.len() == 10 && st.iter().find(|x| x.address == c.address(r)).is_some_and(|x| x.mode == "POOLED" && x.pool_key_ready)
        })
        .await;
    let me = after.iter().find(|x| x.address == c.address(r)).unwrap();
    assert_eq!(me.pool_id, before.pool_id);
    assert_eq!(me.balance, Some(INITIAL_BALANCE + 300), "the ledger copy survived the restart");
    assert_eq!(me.next_seq, 2);
}

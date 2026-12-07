//! Phase 5, task 1: a pool returns to central mode through the node runtime (master 8.1 REINTEGRATING, 8.5), against the fake central.
mod support;

use std::time::Duration;

use support::{Cluster, INITIAL_BALANCE};

fn sender_and_receiver(c: &Cluster, all: &[bitmesh_app::NodeStatus]) -> (usize, usize) {
    let (primary, validators) = (all[0].primary.unwrap(), all[0].validators.clone());
    let sender = (0..c.nodes.len()).find(|i| !validators.contains(&c.address(*i)) && c.address(*i) != primary).unwrap();
    let receiver = (0..c.nodes.len()).find(|i| *i != sender).unwrap();
    (sender, receiver)
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn the_pool_uploads_its_chain_and_every_node_goes_back_to_central_mode() {
    let c = Cluster::start(10).await;
    let all = c.form_pool().await;
    let (s, r) = sender_and_receiver(&c, &all);
    for (i, amount) in [100u64, 200, 300].into_iter().enumerate() {
        let out = c.nodes[s].handle.submit_tx(c.address(r), amount).await.unwrap();
        assert!(out.approved, "{out:?}");
        assert_eq!(out.seq, Some(i as u64 + 1));
    }
    c.set_conditions(Default::default()); // central is reachable again
    c.wait_for(40, "every node back in central mode, unlocked", |st| st.len() == 10 && st.iter().all(|x| x.mode == "CENTRAL" && !x.pool_locked)).await;
    // central received the chain, replayed it once and settled it
    assert_eq!(c.central.balance_of(&c.address(s)), Some(INITIAL_BALANCE - 600));
    assert_eq!(c.central.balance_of(&c.address(r)), Some(INITIAL_BALANCE + 600));
    let decisions: usize = c.central.batches.lock().unwrap().iter().flat_map(|b| b.blocks.iter()).map(|b| b.decisions.len()).sum();
    assert_eq!(decisions, 3, "three decisions, each in exactly one block that central holds");
    assert!(!c.central.completes.lock().unwrap().is_empty());
    // the sender's history reached central: its three transactions and their decisions
    let sent: usize = c.central.histories.lock().unwrap().iter().map(|h| h.txs.len()).sum();
    assert!(sent >= 3, "history upload carries my own transactions ({sent})");
    // every node is back to ordinary central operation
    let out = c.nodes[s].handle.submit_central(c.address(r), 5).await.unwrap();
    assert!(out.approved, "{out:?}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_backup_uploads_the_chain_when_the_primary_is_gone() {
    let c = Cluster::start(10).await;
    let all = c.form_pool().await;
    let (s, r) = sender_and_receiver(&c, &all);
    let out = c.nodes[s].handle.submit_tx(c.address(r), 700).await.unwrap();
    assert!(out.approved, "{out:?}");
    tokio::time::sleep(Duration::from_millis(1500)).await; // the block interval is 500 ms: the decision is in a block, replicated to the backups
    let primary = c.index_of(&all[0].primary.unwrap());
    c.nodes[primary].handle.stop();
    c.set_conditions(Default::default());
    c.wait_for(60, "the other nine back in central mode", |st| st.len() == 9 && st.iter().all(|x| x.mode == "CENTRAL" && !x.pool_locked)).await;
    assert_eq!(c.central.balance_of(&c.address(s)), Some(INITIAL_BALANCE - 700));
    assert_eq!(c.central.balance_of(&c.address(r)), Some(INITIAL_BALANCE + 700));
}

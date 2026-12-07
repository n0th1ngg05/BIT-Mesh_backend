//! Phase 4, task 10: the testbench control API (master 11.5) in front of ten in-memory nodes.
mod support;

use std::sync::Arc;
use std::time::Duration;

use bitmesh_app::control_api::{router, SimNodeInfo, SimState};
use bitmesh_app::mode::Mode;
use bitmesh_contracts::Reason;
use serde_json::{json, Value};
use support::{Cluster, INITIAL_BALANCE};

async fn serve(app: axum::Router) -> String {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let addr = listener.local_addr().unwrap();
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    format!("http://{addr}")
}

fn state(c: &Cluster) -> Arc<SimState> {
    let nodes = c.nodes.iter().enumerate().map(|(i, n)| SimNodeInfo { index: i, address: c.address(i), port: 9000 + i as u16, handle: n.handle.clone() }).collect();
    SimState::new(nodes, 86_400, 1)
}

async fn post(base: &str, path: &str, body: Value) -> (u16, Value) {
    let r = reqwest::Client::new().post(format!("{base}{path}")).json(&body).send().await.unwrap();
    (r.status().as_u16(), r.json().await.unwrap_or(Value::Null))
}

/// An ordinary member that can send, and another member.
fn pair(c: &Cluster, all: &[bitmesh_app::NodeStatus]) -> (usize, usize) {
    let (primary, validators) = (all[0].primary.unwrap(), all[0].validators.clone());
    let s = (0..10).find(|i| !validators.contains(&c.address(*i)) && c.address(*i) != primary).unwrap();
    (s, (0..10).find(|i| *i != s).unwrap())
}

#[tokio::test]
async fn production_has_no_control_api() {
    // even with a simulation handed in, production answers 404 for every path and method
    let c = Cluster::start(2).await;
    let base = serve(router(Mode::Production, Some(state(&c)))).await;
    let client = reqwest::Client::new();
    for path in ["/sim/nodes", "/sim/tx", "/sim/load", "/sim/attack", "/anything"] {
        assert_eq!(client.get(format!("{base}{path}")).send().await.unwrap().status(), 404, "GET {path}");
        assert_eq!(client.post(format!("{base}{path}")).json(&json!({})).send().await.unwrap().status(), 404, "POST {path}");
    }
    let base = serve(router(Mode::Production, None)).await;
    assert_eq!(client.get(format!("{base}/sim/nodes")).send().await.unwrap().status(), 404);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn sim_tx_returns_the_decision() {
    let c = Cluster::start(10).await;
    let all = c.form_pool().await;
    let base = serve(router(Mode::Testbench, Some(state(&c)))).await;
    let (s, r) = pair(&c, &all);

    let (code, out) = post(&base, "/sim/tx", json!({"from": s, "to": r, "amount": 25})).await;
    assert_eq!(code, 200, "{out}");
    assert_eq!(out["approved"], true, "{out}");
    assert_eq!(out["seq"], 1);
    assert_eq!(out["reason"], 0);

    // a rejection is also an answer, not an HTTP error
    let (code, out) = post(&base, "/sim/tx", json!({"from": s, "to": r, "amount": INITIAL_BALANCE + 1})).await;
    assert_eq!(code, 200);
    assert_eq!(out["approved"], false);
    assert_eq!(out["reason"], Reason::InsufficientBalance.code());

    // bad requests
    assert_eq!(post(&base, "/sim/tx", json!({"from": 99, "to": r, "amount": 1})).await.0, 404);
    assert_eq!(post(&base, "/sim/tx", json!({"from": s, "to": r})).await.0, 422);
    assert_eq!(post(&base, "/sim/tx", json!({"from": s, "to": r, "amount": -5})).await.0, 422);

    let nodes: Value = reqwest::get(format!("{base}/sim/nodes")).await.unwrap().json().await.unwrap();
    let list = nodes["nodes"].as_array().unwrap();
    assert_eq!(list.len(), 10);
    assert!(list.iter().all(|n| n["mode"] == "POOLED"));
    assert_eq!(list[s]["balance"], INITIAL_BALANCE - 25);
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn attacks_are_refused_the_way_the_rules_say() {
    let c = Cluster::start(10).await;
    let all = c.form_pool().await;
    let base = serve(router(Mode::Testbench, Some(state(&c)))).await;
    let (s, r) = pair(&c, &all);

    let (code, out) = post(&base, "/sim/attack", json!({"kind": "replay", "from": s, "to": r})).await;
    assert_eq!(code, 200, "{out}");
    assert_eq!(out["first"]["approved"], true);
    assert_eq!(out["replayed"]["seq"], out["first"]["seq"], "the old decision comes back, nothing is applied twice");

    let (_, out) = post(&base, "/sim/attack", json!({"kind": "tamper_h2", "from": s, "to": r})).await;
    assert_eq!(out["result"]["approved"], false, "{out}");
    assert_eq!(out["result"]["reason"], Reason::BadH2.code(), "{out}");

    let (_, out) = post(&base, "/sim/attack", json!({"kind": "forge_h3", "from": s, "to": r})).await;
    assert_eq!(out["result"]["approved"], false, "{out}");
    assert_eq!(out["result"]["reason"], Reason::BadSignature.code(), "{out}");

    let (_, out) = post(&base, "/sim/attack", json!({"kind": "wrong_epoch", "from": s, "to": r})).await;
    assert_eq!(out["result"]["approved"], false, "{out}");
    assert!(out["result"]["reason"] == Reason::BadH2.code() || out["result"]["reason"] == Reason::StaleTimestamp.code(), "{out}");

    assert_eq!(post(&base, "/sim/attack", json!({"kind": "dance", "from": s, "to": r})).await.0, 422);
    // only the replay's one transaction moved money
    let me = c.nodes[s].handle.status().await.unwrap();
    assert_eq!(me.balance, Some(INITIAL_BALANCE - 1));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn load_runs_in_the_background_and_reports_progress() {
    let c = Cluster::start(10).await;
    c.form_pool().await;
    let base = serve(router(Mode::Testbench, Some(state(&c)))).await;
    assert_eq!(post(&base, "/sim/load", json!({"tps": 0, "seconds": 1})).await.0, 422);
    assert_eq!(post(&base, "/sim/load", json!({"tps": 5, "seconds": 0})).await.0, 422);
    let (code, out) = post(&base, "/sim/load", json!({"tps": 5, "seconds": 2})).await;
    assert_eq!(code, 202, "{out}");
    assert_eq!(out["planned"], 10);
    assert_eq!(post(&base, "/sim/load", json!({"tps": 5, "seconds": 2})).await.0, 409, "one run at a time");
    let mut stats = Value::Null;
    for _ in 0..200 {
        stats = reqwest::get(format!("{base}/sim/load")).await.unwrap().json().await.unwrap();
        if stats["running"] == false {
            break;
        }
        tokio::time::sleep(Duration::from_millis(100)).await;
    }
    assert_eq!(stats["running"], false, "{stats}");
    assert_eq!(stats["sent"], 10);
    let done = stats["approved"].as_u64().unwrap() + stats["rejected"].as_u64().unwrap() + stats["failed"].as_u64().unwrap();
    assert_eq!(done, 10);
    assert!(stats["approved"].as_u64().unwrap() >= 1, "{stats}");
}

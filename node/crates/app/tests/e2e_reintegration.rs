//! Phase 5, task 5 end-to-end tests: the real Python central server on PostgreSQL and ten libp2p nodes started by the
//! launcher. An outage makes a pool; the pool works; central comes back; the pool uploads its chain, central replays it,
//! the nodes return to central mode.
//!
//! Run one test at a time (each takes one to two minutes; the central port 8100 is fixed, so a gate also serialises them):
//!   BITMESH_PYTHON=... tools/with-postgres.sh cargo test -p bitmesh-app --features e2e --test e2e_reintegration <name>
#![cfg(feature = "e2e")]

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use bitmesh_app::control_api::router;
use bitmesh_app::launcher::{launch, Launched, LauncherEnv};
use bitmesh_app::mode::Mode;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

static GATE: tokio::sync::Mutex<()> = tokio::sync::Mutex::const_new(());

struct Central(Child);
impl Drop for Central {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const BASE: &str = r#"
[central]
check_interval_seconds = 1
failed_checks = 2

[pool]
probe_seconds = 2
gather_window_min_minutes = 0.05
gather_window_max_minutes = 0.1
gather_extend_seconds = 1
member_settle_seconds = 1

[election]
ballot_seconds = 10

[certs]
balance_refresh_seconds = 1

[sync]
stable_window_seconds = 4

[block]
interval_ms = 200
"#;

struct Stack {
    _central: Central,
    _tmp: tempfile::TempDir,
    shutdown: CancellationToken,
    launched: Launched,
    api: String,
    http: reqwest::Client,
}

impl Stack {
    async fn start(extra: &str) -> Stack {
        let db = std::env::var("BITMESH_TEST_DB_URL").expect("BITMESH_TEST_DB_URL (run through tools/with-postgres.sh)");
        let backend = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
        let tmp = tempfile::tempdir().unwrap();
        let python = std::env::var("BITMESH_PYTHON").unwrap_or_else(|_| "python3".into());
        let wipe = Command::new(&python)
            .current_dir(&backend)
            .args(["-c", "import sys; from sqlalchemy import create_engine; from central.records import schema; schema.metadata.drop_all(create_engine(sys.argv[1]))", &db])
            .status()
            .expect("run python");
        assert!(wipe.success(), "could not empty the test database");
        // the block section may be overridden by a test: a repeated table would be an error, so tests send the whole [block]
        // `extra` may replace the default [block] and [sync] sections; TOML does not allow a table twice
        let mut base = BASE.to_string();
        if extra.contains("[block]") {
            base = base.replace("[block]\ninterval_ms = 200\n", "");
        }
        if extra.contains("[sync]") {
            base = base.replace("[sync]\nstable_window_seconds = 4\n", "");
        }
        let overrides = base + extra;
        std::fs::write(tmp.path().join("overrides.toml"), &overrides).unwrap();
        let central = Central(
            Command::new(&python)
                .args(["-m", "central.app"])
                .current_dir(&backend)
                .env("BITMESH_MODE", "testbench")
                .env("BITMESH_CENTRAL_DB_URL", &db)
                .env("BITMESH_CENTRAL_ADMIN_TOKEN", "admin")
                .env("BITMESH_DATA_DIR", tmp.path().join("central"))
                .env("BITMESH_OVERRIDES", tmp.path().join("overrides.toml"))
                .stdout(Stdio::null())
                .stderr(Stdio::inherit())
                .spawn()
                .expect("start central"),
        );
        let http = reqwest::Client::new();
        let start = Instant::now();
        loop {
            if http.get("http://127.0.0.1:8100/health").send().await.is_ok_and(|r| r.status().is_success()) {
                break;
            }
            assert!(start.elapsed() < Duration::from_secs(60), "central did not come up");
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
        let env = LauncherEnv {
            sim_nodes: Some(10),
            listen_port: 19000,
            control_port: 18300,
            data_dir: tmp.path().join("data"),
            run_dir: tmp.path().join("runs"),
            config_dir: backend.join("config"),
            overrides: Some(tmp.path().join("overrides.toml")),
            central_url: "http://127.0.0.1:8100".into(),
            dashboard_url: "http://127.0.0.1:1".into(),
            node_token: "n".into(),
            operator_token: "o".into(),
            admin_token: "admin".into(),
        };
        let shutdown = CancellationToken::new();
        let launched = launch(&env, shutdown.clone()).await.expect("launcher starts ten nodes");
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = router(Mode::Testbench, Some(launched.sim.clone()));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Stack { _central: central, _tmp: tmp, shutdown, launched, api: format!("http://{addr}"), http }
    }

    async fn nodes(&self) -> Vec<Value> {
        reqwest::get(format!("{}/sim/nodes", self.api)).await.unwrap().json::<Value>().await.unwrap()["nodes"].as_array().unwrap().clone()
    }

    async fn wait(&self, what: &str, secs: u64, ok: impl Fn(&[Value]) -> bool) -> Vec<Value> {
        let start = Instant::now();
        loop {
            let list = self.nodes().await;
            if ok(&list) {
                return list;
            }
            if start.elapsed() >= Duration::from_secs(secs) {
                let pools = self.central("/api/pools").await;
                let audit = self.central("/api/audit?limit=40").await;
                panic!("timed out waiting for {what}: {}\ncentral pools: {pools}\ncentral audit: {audit}", json!(list.iter().map(|n| (&n["mode"], &n["pool_locked"], &n["balance"])).collect::<Vec<_>>()));
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }

    async fn central(&self, path: &str) -> Value {
        let r = self.http.get(format!("http://127.0.0.1:8100{path}")).bearer_auth("admin").send().await.unwrap();
        assert!(r.status().is_success(), "{path}: {}", r.status());
        r.json().await.unwrap()
    }

    fn central_reachable(&self, nodes: &[usize], reachable: bool) {
        let mut c = self.launched.cond.get();
        if nodes.is_empty() {
            c.central_reachable.clear();
            c.central_reachable.insert("*".into(), reachable);
        } else {
            for n in nodes {
                c.central_reachable.insert(n.to_string(), reachable);
            }
        }
        self.launched.cond.set(c);
    }

    fn restore_central(&self) {
        let mut c = self.launched.cond.get();
        c.central_reachable.clear();
        self.launched.cond.set(c);
    }

    async fn send(&self, from: usize, to: usize, amount: u64) -> Value {
        // the pool key reaches the members a moment after the pool forms: "pool key not received yet" is retried for a few seconds
        let start = Instant::now();
        loop {
            let r = self.http.post(format!("{}/sim/tx", self.api)).json(&json!({"from": from, "to": to, "amount": amount})).send().await.unwrap();
            let out: Value = r.json().await.unwrap();
            if out["detail"] != "pool key not received yet" || start.elapsed() > Duration::from_secs(10) {
                return out;
            }
            tokio::time::sleep(Duration::from_millis(300)).await;
        }
    }

    /// Outage, then wait until all ten nodes are in one pool.
    async fn pool_forms(&self) -> Vec<Value> {
        self.wait("credited balances", 30, |l| l.len() == 10 && l.iter().all(|n| n["mode"] == "CENTRAL" && n["balance"] == 1_000_000)).await;
        self.central_reachable(&[], false);
        let list = self.wait("the pool", 120, |l| l.iter().all(|n| n["mode"] == "POOLED")).await;
        assert_eq!(list.iter().map(|n| n["pool_id"].to_string()).collect::<std::collections::HashSet<_>>().len(), 1, "one pool");
        list
    }
}

impl Drop for Stack {
    fn drop(&mut self) {
        self.shutdown.cancel();
    }
}

fn roles(n: &Value) -> Vec<String> {
    n["roles"].as_array().unwrap().iter().filter_map(|r| r.as_str()).map(String::from).collect()
}

fn plain(list: &[Value]) -> Vec<usize> {
    (0..list.len()).filter(|i| roles(&list[*i]).iter().all(|r| r == "ordinary")).collect()
}

fn total(list: &[Value]) -> u64 {
    list.iter().map(|n| n["balance"].as_u64().unwrap()).sum()
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn twenty_pool_transactions_are_settled_at_central_and_every_node_is_back_in_central_mode() {
    let _gate = GATE.lock().await;
    let s = Stack::start("").await;
    let list = s.pool_forms().await;
    let senders = plain(&list);
    assert!(senders.len() >= 3, "plain members: {senders:?}");
    for i in 0..20usize {
        let from = senders[i % senders.len()];
        let to = (from + 1 + i % 3) % 10;
        let out = s.send(from, to, 10 + i as u64).await;
        assert_eq!(out["approved"], true, "tx {i}: {out}");
    }
    s.restore_central();
    let list = s.wait("every node back in central mode", 120, |l| l.len() == 10 && l.iter().all(|n| n["mode"] == "CENTRAL" && n["pool_locked"] == false)).await;
    // central settled all twenty and holds every balance; no money was created or lost
    let txs = s.central("/api/transactions?limit=200").await;
    let pool_txs: Vec<&Value> = txs.as_array().unwrap().iter().filter(|t| t["source"] == "pool").collect();
    assert_eq!(pool_txs.len(), 20, "twenty pool transactions at central");
    assert!(pool_txs.iter().all(|t| t["status"] == "settled"), "{}", json!(pool_txs.iter().map(|t| &t["status"]).collect::<Vec<_>>()));
    let pools = s.central("/api/pools").await;
    assert!(pools[0]["completed_ms"].is_number() && pools[0]["last_height"].as_u64().unwrap() >= 1, "{pools}");
    let mut sum = 0u64;
    for n in &list {
        let a = s.central(&format!("/api/accounts/{}", n["address"].as_str().unwrap())).await;
        assert!(a["pool_locked_pool_id"].is_null(), "{a}");
        sum += a["balance"].as_u64().unwrap();
    }
    assert_eq!(sum, 10_000_000);
    assert_eq!(s.central("/api/reviews").await.as_array().unwrap().len(), 0, "nothing needed a review");
    // the nodes show what central holds, and ordinary central transactions work again
    s.wait("node balances equal central", 30, |l| total(l) == 10_000_000).await;
    let out = s.send(senders[0], (senders[0] + 1) % 10, 5).await;
    assert_eq!(out["approved"], true, "{out}");
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn an_interrupted_sync_resumes_where_central_stopped_acknowledging() {
    let _gate = GATE.lock().await;
    // one decision per block and per batch: twenty batches, so there is something to interrupt
    let s = Stack::start("[block]\ninterval_ms = 100\nmax_decisions = 1\n\n[sync]\nstable_window_seconds = 4\nbatch_decisions = 1\n").await;
    let list = s.pool_forms().await;
    let senders = plain(&list);
    for i in 0..20usize {
        let from = senders[i % senders.len()];
        let out = s.send(from, (from + 1) % 10, 10 + i as u64).await;
        assert_eq!(out["approved"], true, "tx {i}: {out}");
    }
    s.restore_central();
    // as soon as central holds some blocks but not all, cut the line
    let start = Instant::now();
    let cut_at = loop {
        let pools = s.central("/api/pools").await;
        let h = pools.as_array().and_then(|p| p.first()).map(|p| p["last_height"].as_u64().unwrap()).unwrap_or(0);
        if h >= 1 {
            s.central_reachable(&[], false);
            break h;
        }
        assert!(start.elapsed() < Duration::from_secs(120), "no upload began");
        tokio::time::sleep(Duration::from_millis(10)).await;
    };
    tokio::time::sleep(Duration::from_secs(3)).await; // the link is down: nothing more may arrive
    let held = s.central("/api/pools").await[0]["last_height"].as_u64().unwrap();
    assert!(held < 20, "the sync finished (height {held}) before it could be interrupted; cut at {cut_at}");
    assert!(s.central("/api/pools").await[0]["completed_ms"].is_null());
    s.restore_central();
    s.wait("every node back in central mode", 120, |l| l.len() == 10 && l.iter().all(|n| n["mode"] == "CENTRAL" && n["pool_locked"] == false)).await;
    let pools = s.central("/api/pools").await;
    assert_eq!(pools[0]["last_height"], 20);
    assert!(pools[0]["completed_ms"].is_number());
    let txs = s.central("/api/transactions?limit=200").await;
    let pool_txs: Vec<&Value> = txs.as_array().unwrap().iter().filter(|t| t["source"] == "pool").collect();
    assert_eq!(pool_txs.len(), 20, "each decision once, however often a batch was sent");
    assert!(pool_txs.iter().all(|t| t["status"] == "settled"));
}

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn a_member_that_spends_the_same_nonce_at_central_before_the_chain_arrives_is_flagged_for_review() {
    let _gate = GATE.lock().await;
    let s = Stack::start("").await;
    let list = s.pool_forms().await;
    let senders = plain(&list);
    let x = senders[0];
    let y = (x + 1) % 10;
    let out = s.send(x, y, 700).await;
    assert_eq!(out["approved"], true, "{out}");
    // central is back for everybody except the primary and the backup, who are the only ones that upload the chain
    let uploaders: Vec<usize> = (0..10).filter(|i| roles(&list[*i]).iter().any(|r| r == "primary" || r == "backup")).collect();
    assert!(!uploaders.is_empty());
    s.central_reachable(&uploaders, false);
    let mut c = s.launched.cond.get();
    c.central_reachable.remove("*");
    s.launched.cond.set(c);
    s.wait("the others back in central mode", 120, |l| (0..10).filter(|i| !uploaders.contains(i)).all(|i| l[i]["mode"] == "CENTRAL" && l[i]["pool_locked"] == false)).await;
    // x is free at central (nothing there knows the pool yet) and spends nonce 1 again
    s.wait("x holds central's view", 20, |l| l[x]["balance"] == 1_000_000).await;
    let again = s.send(x, y, 500).await;
    assert_eq!(again["approved"], true, "{again}");
    // now the chain arrives
    s.restore_central();
    s.wait("everybody back in central mode", 120, |l| l.len() == 10 && l.iter().all(|n| n["mode"] == "CENTRAL" && n["pool_locked"] == false)).await;
    let txs = s.central("/api/transactions?limit=200").await;
    let flagged: Vec<&Value> = txs.as_array().unwrap().iter().filter(|t| t["status"] == "flagged").collect();
    assert_eq!(flagged.len(), 1, "{txs}");
    assert_eq!(flagged[0]["source"], "pool");
    let reviews = s.central("/api/reviews").await;
    assert_eq!(reviews.as_array().unwrap().len(), 1);
    assert_eq!(reviews[0]["state"], "open");
    assert!(reviews[0]["reason"].as_str().unwrap().contains("nonce"), "{reviews}");
    // central kept the transfer it saw first; money is conserved
    let mut sum = 0u64;
    for n in s.nodes().await {
        let a = s.central(&format!("/api/accounts/{}", n["address"].as_str().unwrap())).await;
        sum += a["balance"].as_u64().unwrap();
        if n["address"] == list[x]["address"] {
            assert_eq!(a["balance"], 1_000_000 - 500, "x spent only the central transfer");
        }
    }
    assert_eq!(sum, 10_000_000);
    // the operator rejects the flagged transfer through the API: no transfer, the review is closed
    let r = s.http.post(format!("http://127.0.0.1:8100/api/reviews/{}/decision", reviews[0]["id"])).bearer_auth("admin")
        .json(&json!({"action": "reject", "notes": "user confirms double spend", "operator": "ops"})).send().await.unwrap();
    assert!(r.status().is_success());
    assert_eq!(s.central("/api/reviews").await[0]["state"], "rejected");
}

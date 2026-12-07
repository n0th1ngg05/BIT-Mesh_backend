//! Phase 4, task 10 end-to-end test: the real Python central server on PostgreSQL, ten libp2p nodes started by the
//! launcher, a central outage set through the conditions, a pool that forms, and a transaction through `/sim/tx`.
//!
//! Run: `tools/with-postgres.sh cargo test -p bitmesh-app --features e2e --test e2e`
//! Needs: `BITMESH_TEST_DB_URL` (set by `with-postgres.sh`), a Python with the central requirements (`BITMESH_PYTHON`,
//! default `python3`), and port 8100 free (central's port is fixed).
#![cfg(feature = "e2e")]

use std::path::Path;
use std::process::{Child, Command, Stdio};
use std::time::{Duration, Instant};

use bitmesh_app::control_api::router;
use bitmesh_app::launcher::{launch, LauncherEnv};
use bitmesh_app::mode::Mode;
use serde_json::{json, Value};
use tokio_util::sync::CancellationToken;

struct Central(Child);
impl Drop for Central {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

const OVERRIDES: &str = r#"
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
"#;

#[tokio::test(flavor = "multi_thread", worker_threads = 4)]
async fn ten_nodes_pool_after_an_outage_and_approve_a_transaction() {
    let db = std::env::var("BITMESH_TEST_DB_URL").expect("BITMESH_TEST_DB_URL (run through tools/with-postgres.sh)");
    let backend = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../..");
    let tmp = tempfile::tempdir().unwrap();
    let python = std::env::var("BITMESH_PYTHON").unwrap_or_else(|_| "python3".into());
    // a clean database: issuer keys are rows in it, their files live in this run's temporary folder
    let wipe = Command::new(&python)
        .current_dir(&backend)
        .args(["-c", "import sys; from sqlalchemy import create_engine; from central.records import schema; schema.metadata.drop_all(create_engine(sys.argv[1]))", &db])
        .status()
        .expect("run python");
    assert!(wipe.success(), "could not empty the test database");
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
    std::fs::write(tmp.path().join("overrides.toml"), OVERRIDES).unwrap();
    let client = reqwest::Client::new();
    let start = Instant::now();
    loop {
        if client.get("http://127.0.0.1:8100/health").send().await.is_ok_and(|r| r.status().is_success()) {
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
        dashboard_url: "http://127.0.0.1:1".into(), // no dashboard: conditions are set directly below
        node_token: "n".into(),
        operator_token: "o".into(),
        admin_token: "admin".into(),
    };
    let shutdown = CancellationToken::new();
    let launched = launch(&env, shutdown.clone()).await.expect("launcher starts ten nodes");
    assert!(launched.run_folder.as_ref().is_some_and(|f| f.join("launcher.json").exists()));

    let api = {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = router(Mode::Testbench, Some(launched.sim.clone()));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        format!("http://{addr}")
    };
    let nodes = |api: String| async move { reqwest::get(format!("{api}/sim/nodes")).await.unwrap().json::<Value>().await.unwrap()["nodes"].as_array().unwrap().clone() };
    let wait = |what: &'static str, secs: u64, api: String, ok: fn(&[Value]) -> bool| async move {
        let start = Instant::now();
        loop {
            let list = nodes(api.clone()).await;
            if ok(&list) {
                return list;
            }
            assert!(start.elapsed() < Duration::from_secs(secs), "timed out waiting for {what}: {}", json!(list.iter().map(|n| (&n["mode"], &n["balance"])).collect::<Vec<_>>()));
            tokio::time::sleep(Duration::from_millis(500)).await;
        }
    };

    // central is reachable: everybody stays in CENTRAL and gets the credited balance
    let list = wait("credited balances", 30, api.clone(), |l| l.len() == 10 && l.iter().all(|n| n["mode"] == "CENTRAL" && n["balance"] == 1_000_000)).await;
    assert_eq!(list.len(), 10);

    // the outage is set the way the dashboard would set it: through the conditions
    let mut cond = launched.cond.get();
    cond.central_reachable.insert("*".into(), false);
    launched.cond.set(cond);
    let list = wait("the pool", 120, api.clone(), |l| l.iter().all(|n| n["mode"] == "POOLED")).await;
    let pool_ids: std::collections::HashSet<_> = list.iter().map(|n| n["pool_id"].to_string()).collect();
    assert_eq!(pool_ids.len(), 1, "one pool");

    let roles = |n: &Value| n["roles"].as_array().unwrap().iter().filter_map(|r| r.as_str()).map(String::from).collect::<Vec<_>>();
    // a sender that holds no consensus role: nodes cannot send to themselves over the real network [OPEN-062]
    let sender = list.iter().position(|n| roles(n).iter().all(|r| r == "ordinary")).unwrap_or_else(|| panic!("no plain member: {}", json!(list.iter().map(roles).collect::<Vec<_>>())));
    let receiver = (sender + 1) % 10;
    let r = client.post(format!("{api}/sim/tx")).json(&json!({"from": sender, "to": receiver, "amount": 1234})).send().await.unwrap();
    let out: Value = r.json().await.unwrap();
    assert_eq!(out["approved"], true, "{out}");
    assert_eq!(out["seq"], 1);
    wait("balances", 20, api.clone(), |l| l.iter().any(|n| n["balance"] == 1_000_000 + 1234) && l.iter().any(|n| n["balance"] == 1_000_000 - 1234)).await;

    shutdown.cancel();
    drop(central);
}

//! Phase 8, task 1: the platform-neutral runtime API (`bitmesh_app::platform`): configuration from strings,
//! input checks, a refused start leaves nothing running, recent transactions from the node's own database.
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

use bitmesh_app::config::{load_config, load_config_from_contents, ConfigError};
use bitmesh_app::mode::Mode;
use bitmesh_app::platform::{battery_fn, fetch_enrol_challenge, recent_txs_in, start_node, BatteryInfo, NodeConfigInput, PlatformDeps, PlatformError};
use bitmesh_audit::NullSink;
use bitmesh_auth::standins::SoftwareKeyStore;
use bitmesh_contracts::samples::signed_tx;
use bitmesh_contracts::tx_id;
use bitmesh_storage::{NodeStore, SqliteStore, TxDirection};
use rand::SeedableRng;

fn config_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../config")
}

fn real_files() -> Vec<(String, String)> {
    ["baseline.toml", "working.toml"].iter().map(|n| (n.to_string(), std::fs::read_to_string(config_dir().join(n)).unwrap())).collect()
}

fn file(name: &str, text: &str) -> (String, String) {
    (name.to_string(), text.to_string())
}

// ---------- configuration from strings (Android assets) ----------
#[test]
fn configuration_from_strings_equals_configuration_from_the_folder() {
    for mode in [Mode::Production, Mode::Testbench] {
        let a = load_config(&config_dir(), mode, None).unwrap();
        let b = load_config_from_contents(&real_files(), mode).unwrap();
        assert_eq!(a.values, b.values);
        assert!(b.overrides_applied.is_empty() && b.warnings.is_empty());
        assert_eq!(a.get_u64("pool.min_members").unwrap(), b.get_u64("pool.min_members").unwrap());
    }
}

#[test]
fn a_missing_baseline_or_working_file_is_named() {
    let only_working: Vec<_> = real_files().into_iter().filter(|(n, _)| n == "working.toml").collect();
    assert!(matches!(load_config_from_contents(&only_working, Mode::Testbench), Err(ConfigError::Unreadable(n)) if n.contains("baseline.toml")));
    let only_baseline: Vec<_> = real_files().into_iter().filter(|(n, _)| n == "baseline.toml").collect();
    assert!(matches!(load_config_from_contents(&only_baseline, Mode::Testbench), Err(ConfigError::Unreadable(n)) if n.contains("working.toml")));
}

#[test]
fn bad_toml_and_a_repeated_baseline_key_are_refused() {
    let mut files = real_files();
    files[1] = file("working.toml", "[roles]\nvalidator_percent = 1\n");
    assert!(matches!(load_config_from_contents(&files, Mode::Testbench), Err(ConfigError::RepeatedKey(k)) if k == "roles.validator_percent"));
    files[1] = file("working.toml", "this is = = not toml");
    assert!(matches!(load_config_from_contents(&files, Mode::Testbench), Err(ConfigError::BadToml(n, _)) if n == "working.toml"));
}

#[test]
fn an_overrides_file_applies_in_testbench_and_is_ignored_in_production() {
    let mut files = real_files();
    files.push(file("overrides.toml", "[pool]\nprobe_seconds = 2\n"));
    let t = load_config_from_contents(&files, Mode::Testbench).unwrap();
    assert_eq!(t.get_u64("pool.probe_seconds").unwrap(), 2);
    assert_eq!(t.overrides_applied.len(), 1);
    let p = load_config_from_contents(&files, Mode::Production).unwrap();
    assert_ne!(p.get_u64("pool.probe_seconds").unwrap(), 2);
    assert!(p.overrides_applied.is_empty() && p.warnings.len() == 1);
    files[2] = file("overrides.toml", "[pool]\nno_such_key = 1\n");
    assert!(matches!(load_config_from_contents(&files, Mode::Testbench), Err(ConfigError::UnknownOverride(k)) if k == "pool.no_such_key"));
}

// ---------- starting ----------
struct Fixed(u8);
impl BatteryInfo for Fixed {
    fn percent(&self) -> u8 {
        self.0
    }
}

fn deps() -> PlatformDeps {
    let mut rng = rand::rngs::StdRng::seed_from_u64(7);
    PlatformDeps { keys: Arc::new(SoftwareKeyStore::generate(&mut rng)), battery: Arc::new(Fixed(80)), telemetry: Arc::new(NullSink), relay: None }
}

fn input(dir: &Path) -> NodeConfigInput {
    NodeConfigInput {
        mode: Mode::Testbench,
        config_dir_contents: real_files(),
        data_dir: dir.to_path_buf(),
        central_url: "http://127.0.0.1:1".into(),
        dashboard_url: "http://127.0.0.1:2".into(),
        root_pub: Some(vec![2; 33]),
        listen_port: 0,
    }
}

fn refused(i: NodeConfigInput) -> String {
    match start_node(i, deps()) {
        Ok(_) => panic!("the start should have been refused"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn bad_input_is_refused_with_a_message_that_names_it() {
    let d = tempfile::tempdir().unwrap();
    let mut i = input(d.path());
    i.central_url = "central.example".into();
    assert!(refused(i).contains("central_url"));
    let mut i = input(d.path());
    i.dashboard_url = "ftp://x".into();
    assert!(refused(i).contains("dashboard_url"));
    let mut i = input(d.path());
    i.root_pub = Some(vec![1; 32]);
    assert!(refused(i).contains("root_pub") && refused({ let mut j = input(d.path()); j.root_pub = Some(vec![1; 32]); j }).contains("33"));
    let mut i = input(d.path());
    i.mode = Mode::Production;
    i.root_pub = None;
    assert!(refused(i).contains("root_pub"), "production needs the root key");
    let mut i = input(d.path());
    i.config_dir_contents.retain(|(n, _)| n != "baseline.toml");
    assert!(matches!(start_node(i, deps()), Err(PlatformError::Config(_))));
}

#[test]
fn an_unreachable_central_server_ends_the_start_with_an_enrolment_error_and_leaves_the_database() {
    let d = tempfile::tempdir().unwrap();
    let began = Instant::now();
    let err = start_node(input(d.path()), deps()).err().expect("no central, no start");
    assert!(matches!(err, PlatformError::Runtime(_)), "{err}");
    assert!(began.elapsed() < Duration::from_secs(60));
    assert!(d.path().join("node.db").exists(), "the node's own database was opened");
}

#[test]
fn a_data_folder_that_cannot_be_used_is_a_storage_error() {
    let d = tempfile::tempdir().unwrap();
    let blocker = d.path().join("file");
    std::fs::write(&blocker, b"x").unwrap();
    let mut i = input(d.path());
    i.data_dir = blocker.join("below");
    assert!(matches!(start_node(i, deps()), Err(PlatformError::Storage(_))));
}

// ---------- battery and recent transactions ----------
#[test]
fn the_battery_reading_is_passed_on_and_never_above_100() {
    assert_eq!(battery_fn(Arc::new(Fixed(37)))(), 37);
    assert_eq!(battery_fn(Arc::new(Fixed(250)))(), 100);
}

#[test]
fn recent_transactions_come_from_the_nodes_database_newest_first() {
    let d = tempfile::tempdir().unwrap();
    assert!(recent_txs_in(d.path()).unwrap().is_empty(), "no database yet: nothing, not an error");
    let store = SqliteStore::open(&d.path().join("node.db")).unwrap();
    for seed in [3u8, 4, 5] {
        let tx = signed_tx(seed);
        store.put_my_tx(&tx_id(&tx.body), TxDirection::Sent, "approved", &tx).unwrap();
    }
    let rows = recent_txs_in(d.path()).unwrap();
    assert_eq!(rows.len(), 3);
    assert!(rows.windows(2).all(|w| w[0].created_ms >= w[1].created_ms));
}


/// Serves one canned HTTP answer per connection on a free port; returns the base URL.
fn canned_server(status: &'static str, body: String) -> String {
    use std::io::{Read, Write};
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    std::thread::spawn(move || {
        for conn in listener.incoming() {
            let mut c = conn.unwrap();
            let mut buf = [0u8; 2048];
            let _ = c.read(&mut buf);
            let _ = write!(c, "HTTP/1.1 {status}\r\ncontent-type: application/json\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}", body.len());
        }
    });
    url
}

#[test]
fn fetch_enrol_challenge_reads_the_32_byte_challenge() {
    let hex = "ab".repeat(32);
    let url = canned_server("200 OK", format!(r#"{{"challenge":"0x{hex}","expires_ms":5}}"#));
    assert_eq!(fetch_enrol_challenge(&url).unwrap(), [0xab; 32]);
}

#[test]
fn fetch_enrol_challenge_refuses_a_bad_answer() {
    let short = canned_server("200 OK", r#"{"challenge":"0xabcd"}"#.into());
    assert!(matches!(fetch_enrol_challenge(&short), Err(PlatformError::Network(m)) if m.contains("32 bytes")));
    let down = canned_server("503 Service Unavailable", "{}".into());
    assert!(matches!(fetch_enrol_challenge(&down), Err(PlatformError::Network(_))));
    assert!(matches!(fetch_enrol_challenge("not a url"), Err(PlatformError::Input(_))));
}

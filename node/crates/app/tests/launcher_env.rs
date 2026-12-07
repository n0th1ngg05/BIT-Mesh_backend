//! Phase 4, task 10: the launcher's environment rules (master 9.3, 12).
use std::collections::HashMap;
use std::path::Path;

use bitmesh_app::config::load_config;
use bitmesh_app::launcher::{LauncherEnv, LauncherError, PRODUCTION_NOT_BUILT};
use bitmesh_app::mode::Mode;
use bitmesh_app::params::RuntimeParams;

fn good() -> HashMap<&'static str, String> {
    [
        ("BITMESH_MODE", "testbench"),
        ("BITMESH_NODE_TOKEN", "n"),
        ("BITMESH_OPERATOR_TOKEN", "o"),
        ("BITMESH_CENTRAL_ADMIN_TOKEN", "a"),
    ]
    .into_iter()
    .map(|(k, v)| (k, v.to_string()))
    .collect()
}

fn read(vars: &HashMap<&'static str, String>) -> Result<LauncherEnv, LauncherError> {
    LauncherEnv::read(&|k| vars.get(k).cloned())
}

fn with(k: &'static str, v: &str) -> HashMap<&'static str, String> {
    let mut m = good();
    m.insert(k, v.to_string());
    m
}

fn config_dir() -> std::path::PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../config")
}

#[test]
fn production_stops_with_the_not_built_message() {
    for mode in [None, Some("production")] {
        let mut m = good();
        m.remove("BITMESH_MODE");
        if let Some(v) = mode {
            m.insert("BITMESH_MODE", v.to_string());
        }
        let e = read(&m).unwrap_err();
        assert!(matches!(e, LauncherError::NotBuilt));
        assert_eq!(e.to_string(), "not built: production nodes run on Android (phase 8)");
        assert_eq!(e.to_string(), PRODUCTION_NOT_BUILT);
    }
}

#[test]
fn only_the_two_mode_names_are_accepted() {
    for bad in ["Testbench", "test", " testbench", "PRODUCTION", ""] {
        assert!(read(&with("BITMESH_MODE", bad)).is_err(), "{bad:?}");
    }
}

#[test]
fn defaults_follow_the_environment_table() {
    let e = read(&good()).unwrap();
    assert_eq!((e.listen_port, e.control_port), (9000, 8300));
    assert_eq!(e.central_url, "http://127.0.0.1:8100");
    assert_eq!(e.dashboard_url, "http://127.0.0.1:8200");
    assert!(e.sim_nodes.is_none() && e.overrides.is_none());
    let config = load_config(&config_dir(), Mode::Testbench, None).unwrap();
    assert_eq!(e.nodes(&config).unwrap(), 10, "testbench.sim_nodes_default");
}

#[test]
fn node_count_must_be_a_whole_number_in_range() {
    for bad in ["abc", "0", "-3", "1001", "", "1.5", " 5", "5 ", "0x10"] {
        let e = read(&with("BITMESH_SIM_NODES", bad)).unwrap_err();
        assert!(e.to_string().starts_with("BITMESH_SIM_NODES"), "{bad:?}: {e}");
    }
    assert_eq!(read(&with("BITMESH_SIM_NODES", "1")).unwrap().sim_nodes, Some(1));
    assert_eq!(read(&with("BITMESH_SIM_NODES", "1000")).unwrap().sim_nodes, Some(1000));
}

#[test]
fn ports_must_be_real_and_not_collide() {
    for (var, bad) in [("BITMESH_LISTEN_PORT", "0"), ("BITMESH_LISTEN_PORT", "65536"), ("BITMESH_LISTEN_PORT", "abc"), ("BITMESH_LISTEN_PORT", "9000 "), ("BITMESH_CONTROL_PORT", "0"), ("BITMESH_CONTROL_PORT", "-1"), ("BITMESH_CONTROL_PORT", "99999")] {
        let e = read(&with(var, bad)).unwrap_err();
        assert!(e.to_string().starts_with(var), "{var}={bad:?}: {e}");
    }
    // node i uses listen_port + i
    let mut m = with("BITMESH_LISTEN_PORT", "65530");
    m.insert("BITMESH_SIM_NODES", "10".into());
    assert!(read(&m).unwrap_err().to_string().contains("65535"));
    let mut m = with("BITMESH_CONTROL_PORT", "9003");
    m.insert("BITMESH_SIM_NODES", "10".into());
    assert!(read(&m).unwrap_err().to_string().contains("inside the node ports"));
    // the default count is checked once the configuration is known
    let e = read(&with("BITMESH_CONTROL_PORT", "9003")).unwrap();
    let config = load_config(&config_dir(), Mode::Testbench, None).unwrap();
    assert!(e.nodes(&config).is_err());
}

#[test]
fn tokens_and_urls_are_required_and_checked() {
    for var in ["BITMESH_NODE_TOKEN", "BITMESH_OPERATOR_TOKEN", "BITMESH_CENTRAL_ADMIN_TOKEN"] {
        let mut m = good();
        m.remove(var);
        assert!(read(&m).unwrap_err().to_string().starts_with(var), "{var} missing");
        assert!(read(&with(var, "  ")).is_err(), "{var} blank");
    }
    for var in ["BITMESH_CENTRAL_URL", "BITMESH_DASHBOARD_URL"] {
        for bad in ["127.0.0.1:8100", "ftp://x", "http://", "http://a b"] {
            assert!(read(&with(var, bad)).unwrap_err().to_string().starts_with(var), "{var}={bad:?}");
        }
        assert_eq!(read(&with(var, "http://example.test:1/")).unwrap().central_url.is_empty(), false);
    }
}

#[test]
fn the_shipped_example_overrides_give_usable_timings() {
    // the example uses gather_window_min_minutes = 0.5: fractions must work
    let config = load_config(&config_dir(), Mode::Testbench, Some(&config_dir().join("testbench.overrides.example.toml"))).unwrap();
    let p = RuntimeParams::from_config(&config).unwrap();
    assert_eq!(p.pool.gather_min_ms, 30_000);
    assert_eq!(p.pool.probe_ms, 10_000);
    assert_eq!(p.pool.ballot_ms, 5_000);
    let base = RuntimeParams::from_config(&load_config(&config_dir(), Mode::Testbench, None).unwrap()).unwrap();
    assert_eq!(base.pool.gather_min_ms, 5 * 60_000);
}

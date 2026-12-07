//! Configuration loading (master blueprint section 9). Same behaviour as
//! `contracts/python/bitmesh_contracts/config.py`.
//! Merge order: baseline.toml -> working.toml (may not repeat a baseline key) -> overrides (testbench only).
use std::collections::BTreeMap;
use std::path::Path;

use crate::mode::Mode;

#[derive(Debug, thiserror::Error)]
pub enum ConfigError {
    #[error("BITMESH_MODE must be exactly 'production' or 'testbench', got {0:?}")]
    BadMode(String),
    #[error("configuration file not found or unreadable: {0}")]
    Unreadable(String),
    #[error("configuration file {0} is not valid TOML: {1}")]
    BadToml(String, String),
    #[error("working.toml repeats baseline key: {0}")]
    RepeatedKey(String),
    #[error("overrides file sets unknown key: {0}")]
    UnknownOverride(String),
    #[error("missing configuration key: {0}")]
    Missing(String),
    #[error("configuration key {0} has the wrong type (wanted {1})")]
    WrongType(String, &'static str),
}

#[derive(Debug, Clone)]
pub struct Config {
    pub mode: Mode,
    pub values: BTreeMap<String, toml::Value>,
    pub overrides_applied: BTreeMap<String, toml::Value>,
    pub warnings: Vec<String>,
}

fn flatten(prefix: &str, table: &toml::Table, out: &mut BTreeMap<String, toml::Value>) {
    for (key, value) in table {
        let dotted = format!("{prefix}{key}");
        match value {
            toml::Value::Table(inner) => flatten(&format!("{dotted}."), inner, out),
            other => {
                out.insert(dotted, other.clone());
            }
        }
    }
}

fn parse_toml(shown: &str, text: &str) -> Result<BTreeMap<String, toml::Value>, ConfigError> {
    let table: toml::Table = text.parse().map_err(|e: toml::de::Error| ConfigError::BadToml(shown.to_string(), e.to_string()))?;
    let mut flat = BTreeMap::new();
    flatten("", &table, &mut flat);
    Ok(flat)
}

fn read_toml(path: &Path) -> Result<BTreeMap<String, toml::Value>, ConfigError> {
    let shown = path.display().to_string();
    let text = std::fs::read_to_string(path).map_err(|_| ConfigError::Unreadable(shown.clone()))?;
    parse_toml(&shown, &text)
}

/// Merge order of master section 9: baseline, then working (no repeated key), then the overrides (testbench only;
/// production ignores them with a warning and never reads them).
fn assemble(
    mode: Mode,
    baseline: BTreeMap<String, toml::Value>,
    working: BTreeMap<String, toml::Value>,
    overrides: Option<(String, &dyn Fn() -> Result<BTreeMap<String, toml::Value>, ConfigError>)>,
) -> Result<Config, ConfigError> {
    let mut values = baseline;
    for (key, value) in working {
        if values.contains_key(&key) {
            return Err(ConfigError::RepeatedKey(key));
        }
        values.insert(key, value);
    }
    let mut config = Config { mode, values, overrides_applied: BTreeMap::new(), warnings: Vec::new() };
    if let Some((shown, read)) = overrides {
        match mode {
            Mode::Production => config.warnings.push(format!("BITMESH_OVERRIDES ({shown}) ignored in production mode")),
            Mode::Testbench => {
                for (key, value) in read()? {
                    if !config.values.contains_key(&key) {
                        return Err(ConfigError::UnknownOverride(key));
                    }
                    config.values.insert(key.clone(), value.clone());
                    config.overrides_applied.insert(key, value);
                }
            }
        }
    }
    Ok(config)
}

pub fn load_config(dir: &Path, mode: Mode, overrides: Option<&Path>) -> Result<Config, ConfigError> {
    let baseline = read_toml(&dir.join("baseline.toml"))?;
    let working = read_toml(&dir.join("working.toml"))?;
    let read_overrides = |path: &Path| {
        let path = path.to_path_buf();
        move || read_toml(&path)
    };
    match overrides {
        Some(path) => {
            let f = read_overrides(path);
            assemble(mode, baseline, working, Some((path.display().to_string(), &f)))
        }
        None => assemble(mode, baseline, working, None),
    }
}

/// The same merge from file contents handed over by name (Android reads the folder out of the app's assets). The
/// names are `baseline.toml` and `working.toml` (both required) and `overrides.toml` (optional, testbench only).
pub fn load_config_from_contents(files: &[(String, String)], mode: Mode) -> Result<Config, ConfigError> {
    let find = |name: &str| files.iter().find(|(n, _)| n == name).map(|(_, t)| t.as_str());
    let parse = |name: &str| -> Result<BTreeMap<String, toml::Value>, ConfigError> {
        parse_toml(name, find(name).ok_or_else(|| ConfigError::Unreadable(name.to_string()))?)
    };
    let baseline = parse("baseline.toml")?;
    let working = parse("working.toml")?;
    match find("overrides.toml") {
        Some(text) => {
            let f = || parse_toml("overrides.toml", text);
            assemble(mode, baseline, working, Some(("overrides.toml".to_string(), &f)))
        }
        None => assemble(mode, baseline, working, None),
    }
}

impl Config {
    fn raw(&self, key: &str) -> Result<&toml::Value, ConfigError> {
        // Testbench replaces pool.min_members by testbench.min_members unless overridden (master 9.2).
        let key = if key == "pool.min_members"
            && self.mode == Mode::Testbench
            && !self.overrides_applied.contains_key("pool.min_members")
        {
            "testbench.min_members"
        } else {
            key
        };
        self.values.get(key).ok_or_else(|| ConfigError::Missing(key.to_string()))
    }

    pub fn get_u64(&self, key: &str) -> Result<u64, ConfigError> {
        match self.raw(key)? {
            toml::Value::Integer(i) if *i >= 0 => Ok(*i as u64),
            _ => Err(ConfigError::WrongType(key.to_string(), "non-negative integer")),
        }
    }

    pub fn get_f64(&self, key: &str) -> Result<f64, ConfigError> {
        match self.raw(key)? {
            toml::Value::Float(f) => Ok(*f),
            toml::Value::Integer(i) => Ok(*i as f64),
            _ => Err(ConfigError::WrongType(key.to_string(), "number")),
        }
    }

    pub fn get_bool(&self, key: &str) -> Result<bool, ConfigError> {
        match self.raw(key)? {
            toml::Value::Boolean(b) => Ok(*b),
            _ => Err(ConfigError::WrongType(key.to_string(), "boolean")),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    fn fix() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../tests/fixtures/config")
    }
    fn real() -> PathBuf {
        Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../config")
    }

    #[test]
    fn working_adds_keys_to_baseline() {
        let c = load_config(&fix().join("ok"), Mode::Production, None).unwrap();
        assert_eq!(c.get_u64("roles.validator_percent").unwrap(), 30);
        assert_eq!(c.get_u64("pool.probe_seconds").unwrap(), 60);
        assert_eq!(c.get_f64("election.weight_reliability").unwrap(), 0.30);
        assert!(c.get_bool("ledger.enabled").unwrap());
    }

    #[test]
    fn working_repeating_baseline_key_is_an_error() {
        let err = load_config(&fix().join("dup"), Mode::Production, None).unwrap_err();
        assert!(err.to_string().contains("roles.validator_percent"), "{err}");
    }

    #[test]
    fn production_ignores_overrides_and_warns() {
        let c = load_config(&fix().join("ok"), Mode::Production, Some(&fix().join("overrides.toml"))).unwrap();
        assert_eq!(c.get_u64("pool.probe_seconds").unwrap(), 60);
        assert!(c.overrides_applied.is_empty());
        assert!(c.warnings.iter().any(|w| w.contains("ignored")));
    }

    #[test]
    fn testbench_overrides_win_and_are_listed() {
        let c = load_config(&fix().join("ok"), Mode::Testbench, Some(&fix().join("overrides.toml"))).unwrap();
        assert_eq!(c.get_u64("pool.probe_seconds").unwrap(), 10);
        assert!(c.overrides_applied.contains_key("pool.probe_seconds"));
    }

    #[test]
    fn testbench_min_members_comes_from_testbench_section() {
        let c = load_config(&fix().join("ok"), Mode::Testbench, None).unwrap();
        assert_eq!(c.get_u64("pool.min_members").unwrap(), 3);
        let p = load_config(&fix().join("ok"), Mode::Production, None).unwrap();
        assert_eq!(p.get_u64("pool.min_members").unwrap(), 10);
    }

    #[test]
    fn testbench_override_of_min_members_wins() {
        let c = load_config(&fix().join("ok"), Mode::Testbench, Some(&fix().join("overrides_min_members.toml"))).unwrap();
        assert_eq!(c.get_u64("pool.min_members").unwrap(), 4);
    }

    #[test]
    fn missing_key_names_the_key() {
        let c = load_config(&fix().join("ok"), Mode::Production, None).unwrap();
        let err = c.get_u64("pool.does_not_exist").unwrap_err();
        assert!(err.to_string().contains("pool.does_not_exist"));
    }

    #[test]
    fn unknown_override_key_is_an_error() {
        let err = load_config(&fix().join("ok"), Mode::Testbench, Some(&fix().join("overrides_unknown.toml"))).unwrap_err();
        assert!(err.to_string().contains("pool.no_such_key"));
    }

    #[test]
    fn real_config_has_every_master_9_2_key() {
        let c = load_config(&real(), Mode::Production, None).unwrap();
        for key in [
            "central.check_interval_seconds", "central.failed_checks", "pool.probe_seconds", "pool.start_reports",
            "pool.min_members", "pool.gather_extend_seconds", "pool.member_settle_seconds", "roles.min_validators",
            "roles.backup_percent", "roles.min_battery_pct_stand", "roles.min_battery_pct_role",
            "election.weight_reliability", "election.weight_processing", "election.weight_battery",
            "election.weight_security", "election.security_score_tee", "election.security_score_strongbox",
            "election.agreement_percent", "election.ballot_seconds", "consensus.vote_deadline_ms",
            "consensus.validator_failure_seconds", "whiteboard.heartbeat_ms", "whiteboard.failover_missed",
            "clock.beacon_interval_ms", "clock.max_offset_ms", "auth.epoch_tolerance", "channel.rekey_messages",
            "channel.rekey_seconds", "block.interval_ms", "block.max_decisions", "ledger.offline_cap",
            "certs.balance_refresh_seconds", "certs.device_valid_days", "certs.issuer_valid_days",
            "sync.stable_checks", "sync.stable_window_seconds", "sync.stable_rtt_ms", "sync.batch_decisions",
            "testbench.sim_nodes_default", "testbench.min_members", "testbench.initial_balance",
        ] {
            assert!(c.values.contains_key(key), "missing {key}");
        }
        assert_eq!(c.get_u64("roles.validator_percent").unwrap(), 30);
    }

    #[test]
    fn example_overrides_file_loads_in_testbench() {
        let c = load_config(&real(), Mode::Testbench, Some(&real().join("testbench.overrides.example.toml"))).unwrap();
        assert_eq!(c.get_f64("pool.gather_window_min_minutes").unwrap(), 0.5);
        assert_eq!(c.get_u64("pool.probe_seconds").unwrap(), 10);
        assert_eq!(c.get_u64("pool.member_settle_seconds").unwrap(), 5);
        assert_eq!(c.get_u64("election.ballot_seconds").unwrap(), 5);
        assert_eq!(c.get_u64("sync.stable_window_seconds").unwrap(), 10);
    }
}

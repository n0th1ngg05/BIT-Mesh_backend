//! Run folder of the launcher (master 12: `BITMESH_RUN_DIR/<UTC timestamp>/`). The launcher writes `launcher.json`
//! (node indexes, addresses, ports); events and metrics are written by the dashboard in phase 6 [OPEN-061].
use std::path::{Path, PathBuf};

use bitmesh_contracts::Address;
use serde_json::json;

/// `20261207T101500Z` for the given time (UTC, no external date crate).
pub fn utc_stamp(time_ms: u64) -> String {
    let secs = time_ms / 1000;
    let (days, rem) = (secs / 86_400, secs % 86_400);
    // civil-from-days (Howard Hinnant)
    let z = days as i64 + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}{m:02}{d:02}T{:02}{:02}{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}

pub struct NodeEntry {
    pub index: usize,
    pub address: Address,
    pub port: u16,
}

/// Creates `<run_dir>/<UTC timestamp>/` (a number is added when it exists) and writes `launcher.json` into it.
pub fn write_launcher_json(run_dir: &Path, time_ms: u64, control_port: u16, nodes: &[NodeEntry]) -> std::io::Result<PathBuf> {
    let base = utc_stamp(time_ms);
    let mut folder = run_dir.join(&base);
    let mut n = 1;
    while folder.exists() {
        folder = run_dir.join(format!("{base}-{n}"));
        n += 1;
    }
    std::fs::create_dir_all(&folder)?;
    let doc = json!({
        "started_ms": time_ms,
        "control_port": control_port,
        "nodes": nodes.iter().map(|n| json!({"index": n.index, "address": n.address.to_hex(), "port": n.port})).collect::<Vec<_>>(),
    });
    std::fs::write(folder.join("launcher.json"), serde_json::to_vec_pretty(&doc).expect("json"))?;
    Ok(folder)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn utc_stamp_known_instants() {
        assert_eq!(utc_stamp(0), "19700101T000000Z");
        assert_eq!(utc_stamp(1_000_000_000_000), "20010909T014640Z");
        assert_eq!(utc_stamp(1_709_164_800_000), "20240229T000000Z"); // leap day
        assert_eq!(utc_stamp(1_796_638_500_000), "20261207T101500Z");
    }

    #[test]
    fn writes_launcher_json_and_never_reuses_a_folder() {
        let dir = tempfile::tempdir().unwrap();
        let nodes = [NodeEntry { index: 0, address: Address([1; 20]), port: 9000 }, NodeEntry { index: 1, address: Address([2; 20]), port: 9001 }];
        let a = write_launcher_json(dir.path(), 1_000_000_000_000, 8300, &nodes).unwrap();
        let b = write_launcher_json(dir.path(), 1_000_000_000_000, 8300, &nodes).unwrap();
        assert_ne!(a, b);
        let v: serde_json::Value = serde_json::from_slice(&std::fs::read(a.join("launcher.json")).unwrap()).unwrap();
        assert_eq!(v["nodes"][1]["port"], 9001);
        assert_eq!(v["nodes"][0]["index"], 0);
        assert_eq!(v["control_port"], 8300);
        assert!(v["nodes"][0]["address"].as_str().unwrap().starts_with("0x"));
    }
}

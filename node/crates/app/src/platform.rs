//! Platform-neutral runtime API (phase 8, task 1): what a phone app (through the FFI crate) or any other host calls
//! to run one node. The host hands over the configuration files, a data folder, the central and dashboard addresses
//! and its platform parts (keys, battery, telemetry); this module builds the rest and returns a blocking handle.
//! The simulation launcher keeps using `runtime::start_node` directly (it wires many nodes into one process).
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

pub use bitmesh_audit::{EventBody, NodeMode, RoleName, TelemetryEvent, TelemetrySink};
use bitmesh_auth::certs::TrustAnchor;
use bitmesh_auth::KeyStore;
use bitmesh_contracts::{Address, CentralLink, Clock, PublicKeyBytes, SystemClock};
use bitmesh_network::relay::RelayTransport;
use bitmesh_network::{Libp2pNetwork, NetConfig};
pub use bitmesh_storage::{MyTx, TxDirection};
use bitmesh_storage::{NodeStore, SqliteStore};
use bitmesh_sync::{ChallengeSource, WsCentralLink};
use tokio_util::sync::CancellationToken;

use crate::config::{load_config_from_contents, ConfigError};
use crate::mode::Mode;
use crate::params::RuntimeParams;
use crate::runtime::{ensure_enrolled, NodeDeps, NodeStatus, RuntimeError, TxOutcome};

/// The phone's battery level, 0 to 100. Read whenever the node makes a report.
pub trait BatteryInfo: Send + Sync {
    fn percent(&self) -> u8;
}

/// The parts only the platform can provide.
pub struct PlatformDeps {
    pub keys: Arc<dyn KeyStore>,
    pub battery: Arc<dyn BatteryInfo>,
    pub telemetry: Arc<dyn TelemetrySink>,
    /// The LoRa relay link, when the host has one (a serial port or the phone's Bluetooth link). Peers with a registered
    /// relay id that cannot be reached over IP are reached through it (phase 10).
    pub relay: Option<Arc<RelayTransport>>,
}

/// Everything the host knows at start. `config_dir_contents` holds `(file name, text)` for `baseline.toml`,
/// `working.toml` and, in testbench only, `overrides.toml`. `root_pub` is the 33-byte central root key the app ships
/// with; testbench may leave it out and the node asks central for it.
#[derive(Debug, Clone)]
pub struct NodeConfigInput {
    pub mode: Mode,
    pub config_dir_contents: Vec<(String, String)>,
    pub data_dir: PathBuf,
    pub central_url: String,
    pub dashboard_url: String,
    pub root_pub: Option<Vec<u8>>,
    pub listen_port: u16,
}

#[derive(Debug, thiserror::Error)]
pub enum PlatformError {
    #[error("{0}")]
    Input(String),
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("storage: {0}")]
    Storage(String),
    #[error("network: {0}")]
    Network(String),
    #[error(transparent)]
    Runtime(#[from] RuntimeError),
}

/// Asks central for an enrolment challenge (`GET /enrol/challenge`). A phone with hardware keys calls this before it
/// makes its keys, because the key attestation must carry the challenge (phase 9). Blocking: call from a worker thread.
pub fn fetch_enrol_challenge(central_url: &str) -> Result<[u8; 32], PlatformError> {
    let base = central_url.trim().trim_end_matches('/');
    if !(base.starts_with("http://") || base.starts_with("https://")) {
        return Err(PlatformError::Input(format!("central_url must start with http:// or https://, got {central_url:?}")));
    }
    let rt = tokio::runtime::Builder::new_current_thread().enable_all().build().map_err(|e| PlatformError::Network(format!("async runtime: {e}")))?;
    rt.block_on(async {
        let client = reqwest::Client::builder().timeout(Duration::from_secs(10)).build().map_err(|e| PlatformError::Network(e.to_string()))?;
        let resp = client.get(format!("{base}/enrol/challenge")).send().await.map_err(|e| PlatformError::Network(e.to_string()))?;
        if !resp.status().is_success() {
            return Err(PlatformError::Network(format!("central answered {} to /enrol/challenge", resp.status())));
        }
        let v: serde_json::Value = resp.json().await.map_err(|e| PlatformError::Network(format!("challenge: {e}")))?;
        let hex = v["challenge"].as_str().unwrap_or_default().trim_start_matches("0x").to_string();
        let bytes: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()).collect();
        bytes.try_into().map_err(|_| PlatformError::Network(format!("central sent a challenge that is not 32 bytes: {hex:?}")))
    })
}

/// A battery reading as the runtime wants it: never above 100.
pub fn battery_fn(info: Arc<dyn BatteryInfo>) -> Arc<dyn Fn() -> u8 + Send + Sync> {
    Arc::new(move || info.percent().min(100))
}

fn db_path(data_dir: &Path) -> PathBuf {
    data_dir.join("node.db")
}

/// The node's own transactions, newest first. No database yet means none, not an error.
pub fn recent_txs_in(data_dir: &Path) -> Result<Vec<MyTx>, PlatformError> {
    let path = db_path(data_dir);
    if !path.exists() {
        return Ok(Vec::new());
    }
    let store = SqliteStore::open(&path).map_err(|e| PlatformError::Storage(e.to_string()))?;
    let mut rows = store.my_txs().map_err(|e| PlatformError::Storage(e.to_string()))?;
    rows.reverse();
    Ok(rows)
}

fn check_url(field: &str, v: &str) -> Result<String, PlatformError> {
    if (v.starts_with("http://") || v.starts_with("https://")) && v.len() > 8 && !v.contains(char::is_whitespace) {
        Ok(v.trim_end_matches('/').to_string())
    } else {
        Err(PlatformError::Input(format!("{field} must be an http:// or https:// address, got {v:?}")))
    }
}

/// Asks central for its root key (the testbench path; production ships the key with the app).
pub(crate) async fn fetch_root_key(client: &reqwest::Client, central: &str) -> Result<TrustAnchor, String> {
    let mut last = String::new();
    for _ in 0..20 {
        match client.get(format!("{central}/root-key")).send().await {
            Ok(r) if r.status().is_success() => {
                let v: serde_json::Value = r.json().await.map_err(|e| format!("root key: {e}"))?;
                let hex = v["root_key"].as_str().unwrap_or_default().trim_start_matches("0x").to_string();
                let bytes: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()).collect();
                let arr: [u8; 33] = bytes.try_into().map_err(|_| format!("central sent a root key that is not 33 bytes: {hex:?}"))?;
                return Ok(TrustAnchor { root_key: PublicKeyBytes(arr) });
            }
            Ok(r) => last = format!("central answered {} to /root-key", r.status()),
            Err(e) => last = e.to_string(),
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Err(format!("central at {central} gave no root key: {last}"))
}

/// One running node. Calls block the calling thread (the host calls from its own worker thread, never from the UI
/// thread). Dropping the handle stops the node.
pub struct NodeHandle {
    rt: Option<tokio::runtime::Runtime>,
    inner: crate::runtime::NodeHandle,
    stop: CancellationToken,
    data_dir: PathBuf,
    clock: Arc<dyn Clock>,
    connectivity: crate::connectivity::ConnectivityCell,
    // keeps the network's event channel open for the node's lifetime
    _events: tokio::sync::mpsc::Receiver<bitmesh_network::NetEvent>,
}

impl NodeHandle {
    fn rt(&self) -> &tokio::runtime::Runtime {
        self.rt.as_ref().expect("runtime present until drop")
    }

    pub fn address(&self) -> Address {
        self.inner.address()
    }

    pub fn submit_tx(&self, receiver: Address, amount: u64) -> Result<TxOutcome, PlatformError> {
        Ok(self.rt().block_on(self.inner.submit_tx(receiver, amount))?)
    }

    pub fn status(&self) -> Result<NodeStatus, PlatformError> {
        Ok(self.rt().block_on(self.inner.status())?)
    }

    pub fn recent_txs(&self) -> Result<Vec<MyTx>, PlatformError> {
        recent_txs_in(&self.data_dir)
    }

    /// The host tells the node which network it is on now (phase 11). Only recorded; the node behaves the same on every network.
    pub fn report_connectivity(&self, kind: &str, ssid_hash: &[u8]) -> Result<(), PlatformError> {
        let c = crate::connectivity::parse_report(kind, ssid_hash).map_err(PlatformError::Input)?;
        self.connectivity.set(c, self.clock.now_ms());
        Ok(())
    }

    /// The latest reported network and when it last changed, if the host reported one.
    pub fn connectivity(&self) -> Option<(crate::connectivity::Connectivity, u64)> {
        self.connectivity.get()
    }

    /// Stops the node. Safe to call twice.
    pub fn stop(&self) {
        self.inner.stop();
        self.stop.cancel();
    }

    pub fn stopped(&self) -> bool {
        self.inner.stopped()
    }
}

impl Drop for NodeHandle {
    fn drop(&mut self) {
        self.stop();
        if let Some(rt) = self.rt.take() {
            rt.shutdown_background();
        }
    }
}

/// Validates the input, opens the node's database, enrols if needed, joins the network and starts the node.
/// Nothing is left running when it returns an error.
pub fn start_node(input: NodeConfigInput, deps: PlatformDeps) -> Result<NodeHandle, PlatformError> {
    let central_url = check_url("central_url", &input.central_url)?;
    check_url("dashboard_url", &input.dashboard_url)?;
    let anchor = match (&input.root_pub, input.mode) {
        (Some(b), _) => {
            let arr: [u8; 33] = b.as_slice().try_into().map_err(|_| PlatformError::Input(format!("root_pub must be 33 bytes, got {}", b.len())))?;
            Some(TrustAnchor { root_key: PublicKeyBytes(arr) })
        }
        (None, Mode::Production) => return Err(PlatformError::Input("root_pub is required in production mode".into())),
        (None, Mode::Testbench) => None,
    };
    let config = load_config_from_contents(&input.config_dir_contents, input.mode)?;
    let params = RuntimeParams::from_config(&config)?;
    let (rekey_messages, rekey_seconds) = (config.get_u64("channel.rekey_messages")?, config.get_u64("channel.rekey_seconds")?);
    std::fs::create_dir_all(&input.data_dir).map_err(|e| PlatformError::Storage(format!("data folder {}: {e}", input.data_dir.display())))?;
    let store = SqliteStore::open(&db_path(&input.data_dir)).map_err(|e| PlatformError::Storage(e.to_string()))?;

    let rt = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .map_err(|e| PlatformError::Network(format!("async runtime: {e}")))?;
    let stop = CancellationToken::new();
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);
    let built = rt.block_on(async {
        let anchor = match anchor {
            Some(a) => a,
            None => fetch_root_key(&reqwest::Client::new(), &central_url).await.map_err(PlatformError::Network)?,
        };
        let link = Arc::new(WsCentralLink::new(&central_url, deps.keys.clone()));
        let central: Arc<dyn CentralLink> = link.clone();
        let challenge: Arc<dyn ChallengeSource> = link;
        let (device_cert, issuer_cert, _balance) =
            ensure_enrolled(&central, &challenge, deps.keys.as_ref(), clock.as_ref(), &anchor, &store).await?;
        let mut nc = NetConfig::new(anchor.clone(), clock.clone(), params.max_offset_ms, device_cert, issuer_cert, rekey_messages, rekey_seconds);
        nc.listen_port = input.listen_port;
        let (net, events) = Libp2pNetwork::start(nc, deps.keys.clone()).await.map_err(|e| PlatformError::Network(e.to_string()))?;
        let net = Arc::new(net);
        if let Some(relay) = deps.relay.clone() {
            net.attach_relay(relay);
        }
        let node_deps = NodeDeps {
            clock: clock.clone(),
            keys: deps.keys.clone(),
            network: net.clone(),
            topics: net,
            central,
            challenge,
            store: Box::new(store),
            telemetry: deps.telemetry.clone(),
            config,
            params,
            mode: input.mode,
            index: None,
            anchor,
            battery: battery_fn(deps.battery.clone()),
        };
        let inner = crate::runtime::start_node(node_deps, stop.child_token()).await?;
        Ok::<_, PlatformError>((inner, events))
    });
    match built {
        Ok((inner, events)) => Ok(NodeHandle { rt: Some(rt), inner, stop, data_dir: input.data_dir, clock, connectivity: Default::default(), _events: events }),
        Err(e) => {
            stop.cancel();
            rt.shutdown_background();
            Err(e)
        }
    }
}

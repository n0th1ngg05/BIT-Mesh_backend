//! Testbench launcher (plan task 10): reads the environment (master 9.3), starts `BITMESH_SIM_NODES` nodes in one
//! process, each with its own software key, data folder, libp2p port, condition layer and HTTP telemetry, enrols them
//! with central (attestation 0) and credits `testbench.initial_balance` through central's admin route.
use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use bitmesh_audit::HttpTelemetrySink;
use bitmesh_auth::certs::TrustAnchor;
use bitmesh_auth::KeyStore;
use bitmesh_auth::standins::SoftwareKeyStore;
use bitmesh_contracts::{Address, CentralLink, Clock, PublicKeyBytes, SystemClock};
use bitmesh_network::conditions::{ConditionedCentral, ConditionedNetwork, ConditionsHandle};
use bitmesh_network::{Libp2pNetwork, NetConfig};
use bitmesh_storage::SqliteStore;
use bitmesh_sync::{ChallengeSource, WsCentralLink};
use rand::SeedableRng;
use tokio_util::sync::CancellationToken;

use crate::config::{load_config, Config, ConfigError};
use crate::control_api::{SimNodeInfo, SimState};
use crate::mode::{read_mode, Mode};
use crate::params::RuntimeParams;
use crate::run_recorder::{write_launcher_json, NodeEntry};
use crate::runtime::{ensure_enrolled, start_node, NodeDeps};

pub const PRODUCTION_NOT_BUILT: &str = "not built: production nodes run on Android (phase 8)";
const MAX_SIM_NODES: usize = 1000;

#[derive(Debug, thiserror::Error)]
pub enum LauncherError {
    #[error("{PRODUCTION_NOT_BUILT}")]
    NotBuilt,
    #[error("{var}: {problem}")]
    Env { var: &'static str, problem: String },
    #[error(transparent)]
    Config(#[from] ConfigError),
    #[error("startup failed: {0}")]
    Start(String),
}

fn env_err(var: &'static str, problem: impl Into<String>) -> LauncherError {
    LauncherError::Env { var, problem: problem.into() }
}

/// Everything read from the environment (master 9.3). `sim_nodes` is None when unset: the configuration decides.
#[derive(Debug, Clone)]
pub struct LauncherEnv {
    pub sim_nodes: Option<usize>,
    pub listen_port: u16,
    pub control_port: u16,
    pub data_dir: PathBuf,
    pub run_dir: PathBuf,
    pub config_dir: PathBuf,
    pub overrides: Option<PathBuf>,
    pub central_url: String,
    pub dashboard_url: String,
    pub node_token: String,
    pub operator_token: String,
    pub admin_token: String,
}

fn parse_port(var: &'static str, value: Option<String>, default: u16) -> Result<u16, LauncherError> {
    match value {
        None => Ok(default),
        Some(v) => match v.trim().parse::<u32>() {
            Ok(p) if p >= 1 && p <= 65_535 && v.trim() == v => Ok(p as u16),
            _ => Err(env_err(var, format!("must be a port number from 1 to 65535, got {v:?}"))),
        },
    }
}

fn parse_url(var: &'static str, value: Option<String>, default: &str) -> Result<String, LauncherError> {
    let v = value.unwrap_or_else(|| default.to_string());
    if (v.starts_with("http://") || v.starts_with("https://")) && v.len() > 8 && !v.contains(char::is_whitespace) {
        Ok(v.trim_end_matches('/').to_string())
    } else {
        Err(env_err(var, format!("must be an http:// or https:// address, got {v:?}")))
    }
}

fn required(var: &'static str, value: Option<String>) -> Result<String, LauncherError> {
    match value {
        Some(v) if !v.trim().is_empty() => Ok(v),
        _ => Err(env_err(var, "required and not set")),
    }
}

impl LauncherEnv {
    /// Production stops here with `NotBuilt` (laptops cannot pass production enrolment); a bad mode value stops too.
    pub fn read(get: &dyn Fn(&str) -> Option<String>) -> Result<LauncherEnv, LauncherError> {
        match read_mode(get("BITMESH_MODE").as_deref())? {
            Mode::Production => return Err(LauncherError::NotBuilt),
            Mode::Testbench => {}
        }
        let sim_nodes = match get("BITMESH_SIM_NODES") {
            None => None,
            Some(v) => match v.parse::<usize>() {
                Ok(n) if (1..=MAX_SIM_NODES).contains(&n) => Some(n),
                _ => return Err(env_err("BITMESH_SIM_NODES", format!("must be a whole number from 1 to {MAX_SIM_NODES}, got {v:?}"))),
            },
        };
        let listen_port = parse_port("BITMESH_LISTEN_PORT", get("BITMESH_LISTEN_PORT"), 9000)?;
        let control_port = parse_port("BITMESH_CONTROL_PORT", get("BITMESH_CONTROL_PORT"), 8300)?;
        let path = |var: &str, default: &str| PathBuf::from(get(var).filter(|v| !v.is_empty()).unwrap_or_else(|| default.to_string()));
        let env = LauncherEnv {
            sim_nodes,
            listen_port,
            control_port,
            data_dir: path("BITMESH_DATA_DIR", "./data"),
            run_dir: path("BITMESH_RUN_DIR", "backend/runs"),
            config_dir: path("BITMESH_CONFIG_DIR", "backend/config"),
            overrides: get("BITMESH_OVERRIDES").filter(|v| !v.is_empty()).map(PathBuf::from),
            central_url: parse_url("BITMESH_CENTRAL_URL", get("BITMESH_CENTRAL_URL"), "http://127.0.0.1:8100")?,
            dashboard_url: parse_url("BITMESH_DASHBOARD_URL", get("BITMESH_DASHBOARD_URL"), "http://127.0.0.1:8200")?,
            node_token: required("BITMESH_NODE_TOKEN", get("BITMESH_NODE_TOKEN"))?,
            operator_token: required("BITMESH_OPERATOR_TOKEN", get("BITMESH_OPERATOR_TOKEN"))?,
            admin_token: required("BITMESH_CENTRAL_ADMIN_TOKEN", get("BITMESH_CENTRAL_ADMIN_TOKEN"))?,
        };
        if let Some(n) = env.sim_nodes {
            check_ports(env.listen_port, n, env.control_port)?;
        }
        Ok(env)
    }

    /// The node count once the configuration is known.
    pub fn nodes(&self, config: &Config) -> Result<usize, LauncherError> {
        let n = match self.sim_nodes {
            Some(n) => n,
            None => config.get_u64("testbench.sim_nodes_default")? as usize,
        };
        if !(1..=MAX_SIM_NODES).contains(&n) {
            return Err(env_err("BITMESH_SIM_NODES", format!("{n} is outside 1 to {MAX_SIM_NODES}")));
        }
        check_ports(self.listen_port, n, self.control_port)?;
        Ok(n)
    }
}

/// Node i uses `listen_port + i`; the range must fit and must not hold the control port.
fn check_ports(listen: u16, nodes: usize, control: u16) -> Result<(), LauncherError> {
    let last = listen as usize + nodes - 1;
    if last > 65_535 {
        return Err(env_err("BITMESH_LISTEN_PORT", format!("{nodes} nodes starting at port {listen} run past port 65535")));
    }
    if (listen as usize..=last).contains(&(control as usize)) {
        return Err(env_err("BITMESH_CONTROL_PORT", format!("port {control} is inside the node ports {listen}..={last}")));
    }
    Ok(())
}

/// A running simulation.
pub struct Launched {
    pub sim: Arc<SimState>,
    /// Receivers handed out by the networks at start; kept so the networks never see a closed channel.
    pub _event_rxs: Vec<tokio::sync::mpsc::Receiver<bitmesh_network::NetEvent>>,
    pub cond: ConditionsHandle,
    pub run_folder: Option<PathBuf>,
}

async fn fetch_root_key(client: &reqwest::Client, central: &str) -> Result<TrustAnchor, LauncherError> {
    let mut last = String::new();
    for _ in 0..20 {
        match client.get(format!("{central}/root-key")).send().await {
            Ok(r) if r.status().is_success() => {
                let v: serde_json::Value = r.json().await.map_err(|e| LauncherError::Start(format!("root key: {e}")))?;
                let hex = v["root_key"].as_str().unwrap_or_default().trim_start_matches("0x").to_string();
                let bytes: Vec<u8> = (0..hex.len() / 2).filter_map(|i| u8::from_str_radix(&hex[2 * i..2 * i + 2], 16).ok()).collect();
                let arr: [u8; 33] = bytes.try_into().map_err(|_| LauncherError::Start(format!("central sent a root key that is not 33 bytes: {hex:?}")))?;
                return Ok(TrustAnchor { root_key: PublicKeyBytes(arr) });
            }
            Ok(r) => last = format!("central answered {} to /root-key", r.status()),
            Err(e) => last = e.to_string(),
        }
        tokio::time::sleep(Duration::from_millis(500)).await;
    }
    Err(LauncherError::Start(format!("central at {central} gave no root key: {last}")))
}

async fn credit(client: &reqwest::Client, env: &LauncherEnv, address: &Address, amount: u64) -> Result<(), LauncherError> {
    let r = client
        .post(format!("{}/admin/credit", env.central_url))
        .bearer_auth(&env.admin_token)
        .json(&serde_json::json!({ "address": address.to_hex(), "amount": amount }))
        .send()
        .await
        .map_err(|e| LauncherError::Start(format!("credit: {e}")))?;
    if r.status().is_success() {
        Ok(())
    } else {
        Err(LauncherError::Start(format!("central refused the credit for {}: {}", address.to_hex(), r.status())))
    }
}

/// Starts every node and the condition poller, credits the accounts and writes `launcher.json`.
pub async fn launch(env: &LauncherEnv, shutdown: CancellationToken) -> Result<Launched, LauncherError> {
    let config = load_config(&env.config_dir, Mode::Testbench, env.overrides.as_deref())?;
    let n = env.nodes(&config)?;
    let initial_balance = config.get_u64("testbench.initial_balance")?;
    let params = RuntimeParams::from_config(&config)?;
    let (rekey_messages, rekey_seconds) = (config.get_u64("channel.rekey_messages")?, config.get_u64("channel.rekey_seconds")?);
    let client = reqwest::Client::new();
    let anchor = fetch_root_key(&client, &env.central_url).await?;
    let clock: Arc<dyn Clock> = Arc::new(SystemClock);

    let cond = ConditionsHandle::default();
    crate::conditions_poll::spawn_poller(env.dashboard_url.clone(), env.operator_token.clone(), cond.clone(), Duration::from_secs(1));
    let sink = Arc::new(HttpTelemetrySink::new(&env.dashboard_url, &env.node_token));
    sink.spawn_flusher();

    let mut seed = rand::rngs::StdRng::seed_from_u64(rand::Rng::next_u64(&mut rand::rng()));
    let mut nets: Vec<Arc<ConditionedNetwork<Libp2pNetwork>>> = vec![];
    let mut raw: Vec<Arc<Libp2pNetwork>> = vec![];
    let mut infos = vec![];
    let mut handles = vec![];
    let mut event_rxs = vec![];
    let mut keysets = vec![];
    for i in 0..n {
        let ks = Arc::new(SoftwareKeyStore::generate(&mut seed));
        let dir = env.data_dir.join(format!("node-{i}"));
        std::fs::create_dir_all(&dir).map_err(|e| LauncherError::Start(format!("data folder {}: {e}", dir.display())))?;
        let store = SqliteStore::open(&dir.join("node.db")).map_err(|e| LauncherError::Start(format!("node database: {e}")))?;
        let link = Arc::new(WsCentralLink::new(&env.central_url, ks.clone()));
        let central: Arc<dyn CentralLink> =
            Arc::new(ConditionedCentral::new(true, link.clone(), i, cond.clone()).map_err(|e| LauncherError::Start(e.to_string()))?);
        let challenge: Arc<dyn ChallengeSource> = link;
        // the network needs the node's certificates, so enrolment comes first
        let (device_cert, issuer_cert, _balance) =
            ensure_enrolled(&central, &challenge, ks.as_ref(), clock.as_ref(), &anchor, &store).await.map_err(|e| LauncherError::Start(format!("node {i}: {e}")))?;
        let mut nc = NetConfig::new(anchor.clone(), clock.clone(), params.max_offset_ms, device_cert, issuer_cert, rekey_messages, rekey_seconds);
        nc.listen_port = env.listen_port + i as u16;
        nc.enable_mdns = false; // all nodes live in this process: they are introduced to each other below
        nc.enable_quic = false;
        let (net, events) = Libp2pNetwork::start(nc, ks.clone()).await.map_err(|e| LauncherError::Start(format!("node {i} network: {e}")))?;
        let net = Arc::new(net);
        event_rxs.push(events);
        raw.push(net.clone());
        let cn = Arc::new(ConditionedNetwork::new(true, net, i, cond.clone(), 1000 + i as u64).map_err(|e| LauncherError::Start(e.to_string()))?);
        nets.push(cn);
        infos.push((i, ks.address(), nc_port(env, i)));
        keysets.push((ks, store, central, challenge));
    }
    // introduce every node to every other (address → peer id and listen address), and every condition layer to all indexes
    for (i, net) in raw.iter().enumerate() {
        for (j, (_, address, port)) in infos.iter().enumerate() {
            if i != j {
                let addr: bitmesh_network::Multiaddr = format!("/ip4/127.0.0.1/tcp/{port}").parse().expect("multiaddr");
                net.register_peer(*address, raw[j].local_peer_id(), vec![addr.clone()]);
                if j > i {
                    net.dial(addr); // gossip travels over open connections: connect every pair now
                }
            }
        }
        for (j, (_, address, _)) in infos.iter().enumerate() {
            nets[i].register_node(*address, j);
        }
    }
    // Gossip from an unknown sender is dropped (master 6.1) and only reports and hellos carry certificates, so every pair
    // runs the secure-channel handshake now; the keys it teaches are what admits loss reports and ballots later [OPEN-061].
    for i in 0..n {
        for j in (i + 1)..n {
            let mut last = None;
            for _ in 0..20 {
                match raw[i].establish(&infos[j].1).await {
                    Ok(()) => {
                        last = None;
                        break;
                    }
                    Err(e) => {
                        last = Some(e);
                        tokio::time::sleep(Duration::from_millis(250)).await;
                    }
                }
            }
            if let Some(e) = last {
                return Err(LauncherError::Start(format!("secure channel between node {i} and node {j}: {e}")));
            }
        }
    }
    for (i, (ks, store, central, challenge)) in keysets.into_iter().enumerate() {
        let cond_b = cond.clone();
        let level = 40 + (rand::Rng::next_u32(&mut rand::rng()) % 61) as u8; // 40..=100 unless conditions say otherwise
        let deps = NodeDeps {
            clock: clock.clone(),
            keys: ks.clone(),
            network: nets[i].clone(),
            topics: nets[i].clone(),
            central,
            challenge,
            store: Box::new(store),
            telemetry: sink.clone(),
            config: config.clone(),
            params: params.clone(),
            mode: Mode::Testbench,
            index: Some(i),
            anchor: anchor.clone(),
            battery: Arc::new(move || cond_b.get().battery_of(i).unwrap_or(level)),
        };
        let handle = start_node(deps, shutdown.child_token()).await.map_err(|e| LauncherError::Start(format!("node {i}: {e}")))?;
        credit(&client, env, &ks.address(), initial_balance).await?;
        handles.push(handle);
    }
    let entries: Vec<NodeEntry> = infos.iter().map(|(i, a, p)| NodeEntry { index: *i, address: *a, port: *p }).collect();
    let run_folder = write_launcher_json(&env.run_dir, clock.now_ms(), env.control_port, &entries).ok();
    let nodes = infos.iter().zip(handles).map(|((i, a, p), h)| SimNodeInfo { index: *i, address: *a, port: *p, handle: h }).collect();
    Ok(Launched { _event_rxs: event_rxs, sim: SimState::new(nodes, params.rotation_s, params.epoch_tolerance), cond, run_folder })
}

fn nc_port(env: &LauncherEnv, i: usize) -> u16 {
    env.listen_port + i as u16
}

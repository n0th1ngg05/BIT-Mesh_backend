//! Testbench control API (master 11.5): `POST /sim/tx`, `POST /sim/load`, `POST /sim/attack`, `GET /sim/nodes`, plus
//! `GET /sim/load` for the progress of the last load run [OPEN-061]. In production there is no such API: every path
//! answers 404 (master 12).
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::StatusCode;
use axum::routing::{get, post};
use axum::{Json, Router};
use bitmesh_contracts::Address;
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use crate::mode::Mode;
use crate::runtime::{NodeHandle, TxOutcome};

pub struct SimNodeInfo {
    pub index: usize,
    pub address: Address,
    pub port: u16,
    pub handle: NodeHandle,
}

#[derive(Debug, Default, Clone, Serialize)]
pub struct LoadStats {
    pub running: bool,
    pub planned: u64,
    pub sent: u64,
    pub approved: u64,
    pub rejected: u64,
    pub failed: u64,
}

pub struct SimState {
    pub nodes: Vec<SimNodeInfo>,
    /// `auth.rotation_seconds` and `auth.epoch_tolerance`: the wrong-epoch attack moves a transaction past both.
    pub rotation_s: u64,
    pub epoch_tolerance: u64,
    load: Mutex<LoadStats>,
}

impl SimState {
    pub fn new(nodes: Vec<SimNodeInfo>, rotation_s: u64, epoch_tolerance: u64) -> Arc<SimState> {
        Arc::new(SimState { nodes, rotation_s, epoch_tolerance, load: Mutex::new(LoadStats::default()) })
    }

    fn node(&self, i: usize) -> Result<&SimNodeInfo, ApiError> {
        self.nodes.get(i).ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, format!("no node with index {i}")))
    }
}

type ApiError = (StatusCode, Json<Value>);
trait MakeError {
    fn new(code: StatusCode, detail: String) -> ApiError;
}
impl MakeError for ApiError {
    fn new(code: StatusCode, detail: String) -> ApiError {
        (code, Json(json!({ "error": detail })))
    }
}

/// Production (or testbench without nodes): everything is 404.
pub fn router(mode: Mode, sim: Option<Arc<SimState>>) -> Router {
    match (mode, sim) {
        (Mode::Testbench, Some(sim)) => Router::new()
            .route("/sim/nodes", get(nodes))
            .route("/sim/tx", post(tx))
            .route("/sim/load", post(load_start).get(load_stats))
            .route("/sim/attack", post(attack))
            .with_state(sim),
        _ => Router::new().fallback(|| async { StatusCode::NOT_FOUND }),
    }
}

fn outcome_json(o: &TxOutcome) -> Value {
    json!({ "tx_id": o.tx_id.to_hex(), "approved": o.approved, "reason": o.reason, "seq": o.seq, "detail": o.detail })
}

async fn nodes(State(sim): State<Arc<SimState>>) -> Json<Value> {
    let mut out = vec![];
    for n in &sim.nodes {
        let base = json!({ "index": n.index, "address": n.address.to_hex(), "port": n.port });
        let mut v = base;
        match n.handle.status().await {
            Ok(s) => {
                v["mode"] = json!(s.mode);
                v["pool_locked"] = json!(s.pool_locked);
                v["pool_id"] = json!(s.pool_id.map(|p| p.to_hex()));
                v["roles"] = json!(s.roles.iter().map(|r| format!("{r:?}").to_lowercase()).collect::<Vec<_>>());
                v["balance"] = json!(s.balance);
                v["next_seq"] = json!(s.next_seq);
            }
            Err(_) => v["mode"] = json!("stopped"),
        }
        out.push(v);
    }
    Json(json!({ "nodes": out }))
}

#[derive(Deserialize)]
struct TxBody {
    from: usize,
    to: usize,
    amount: u64,
}

async fn tx(State(sim): State<Arc<SimState>>, Json(b): Json<TxBody>) -> Result<Json<Value>, ApiError> {
    let (from, to) = (sim.node(b.from)?, sim.node(b.to)?);
    let out = from.handle.submit_tx(to.address, b.amount).await.map_err(|e| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, e.to_string()))?;
    Ok(Json(outcome_json(&out)))
}

#[derive(Deserialize)]
struct LoadBody {
    tps: f64,
    seconds: u64,
}

async fn load_start(State(sim): State<Arc<SimState>>, Json(b): Json<LoadBody>) -> Result<(StatusCode, Json<Value>), ApiError> {
    if !(b.tps > 0.0 && b.tps <= 1000.0) || b.seconds == 0 || b.seconds > 3600 || sim.nodes.len() < 2 {
        return Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, "tps must be in (0, 1000], seconds in 1..=3600, and two nodes are needed".into()));
    }
    let planned = (b.tps * b.seconds as f64).floor().max(1.0) as u64;
    {
        let mut l = sim.load.lock().expect("load lock");
        if l.running {
            return Err(ApiError::new(StatusCode::CONFLICT, "a load run is already going".into()));
        }
        *l = LoadStats { running: true, planned, ..Default::default() };
    }
    let (state, gap) = (sim.clone(), Duration::from_secs_f64(1.0 / b.tps));
    tokio::spawn(async move {
        let n = state.nodes.len();
        let mut tick = tokio::time::interval(gap);
        for _ in 0..planned {
            tick.tick().await;
            let (a, b) = {
                let mut rng = rand::rng();
                (rand::Rng::next_u32(&mut rng) as usize, rand::Rng::next_u32(&mut rng) as usize)
            };
            let from = a % n;
            let to = (from + 1 + b % (n - 1)) % n;
            let (handle, receiver) = (state.nodes[from].handle.clone(), state.nodes[to].address);
            let st = state.clone();
            // each transaction runs on its own so a slow decision does not slow the rate
            tokio::spawn(async move {
                let r = handle.submit_tx(receiver, 1).await;
                let mut l = st.load.lock().expect("load lock");
                l.sent += 1;
                match r {
                    Ok(o) if o.approved => l.approved += 1,
                    Ok(o) if o.detail.is_none() => l.rejected += 1,
                    _ => l.failed += 1,
                }
                if l.sent >= l.planned {
                    l.running = false;
                }
            });
        }
    });
    Ok((StatusCode::ACCEPTED, Json(json!({ "accepted": true, "planned": planned }))))
}

async fn load_stats(State(sim): State<Arc<SimState>>) -> Json<LoadStats> {
    Json(sim.load.lock().expect("load lock").clone())
}

#[derive(Deserialize)]
struct AttackBody {
    kind: String,
    from: usize,
    to: usize,
}

async fn attack(State(sim): State<Arc<SimState>>, Json(b): Json<AttackBody>) -> Result<Json<Value>, ApiError> {
    let (from, to) = (sim.node(b.from)?, sim.node(b.to)?);
    let unavailable = |e: crate::runtime::RuntimeError| ApiError::new(StatusCode::SERVICE_UNAVAILABLE, e.to_string());
    let no_key = || ApiError::new(StatusCode::CONFLICT, "the node is not in a pool with its key yet".into());
    let amount = 1;
    match b.kind.as_str() {
        "replay" => {
            let tx = from.handle.build_pool_tx(to.address, amount, None).await.map_err(unavailable)?.ok_or_else(no_key)?;
            let first = from.handle.submit_signed(tx.clone()).await.map_err(unavailable)?;
            let again = from.handle.submit_signed(tx).await.map_err(unavailable)?;
            Ok(Json(json!({ "kind": "replay", "first": outcome_json(&first), "replayed": outcome_json(&again) })))
        }
        "tamper_h2" | "forge_h3" | "wrong_epoch" => {
            let offset = if b.kind == "wrong_epoch" { (sim.rotation_s * 1000 * (sim.epoch_tolerance + 2)) as i64 } else { 0 };
            let mut tx = from.handle.build_pool_tx_at(to.address, amount, None, offset).await.map_err(unavailable)?.ok_or_else(no_key)?;
            match b.kind.as_str() {
                "tamper_h2" => tx.h2.0[0] ^= 1,
                "forge_h3" => tx.h3.0[0] ^= 1,
                _ => {}
            }
            let out = from.handle.submit_signed(tx).await.map_err(unavailable)?;
            Ok(Json(json!({ "kind": b.kind, "result": outcome_json(&out) })))
        }
        other => Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, format!("unknown attack kind {other:?}; use replay, tamper_h2, forge_h3 or wrong_epoch"))),
    }
}

//! Telemetry events (master 11.3, `contracts/schema/telemetry.schema.json`).
use serde::{Deserialize, Deserializer, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "SCREAMING_SNAKE_CASE")]
pub enum NodeMode {
    Central,
    Probing,
    Gathering,
    Freezing,
    Electing,
    Pooled,
    Reintegrating,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RoleName {
    Ordinary,
    Validator,
    Relayer,
    Primary,
    Backup,
}

fn percent<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let v = u8::deserialize(d)?;
    if v > 100 { Err(serde::de::Error::custom("battery_pct above 100")) } else { Ok(v) }
}

fn reason<'de, D: Deserializer<'de>>(d: D) -> Result<u8, D::Error> {
    let v = u8::deserialize(d)?;
    if v > 12 { Err(serde::de::Error::custom("reason above 12")) } else { Ok(v) }
}

/// What happened. The kinds and the fixed fields of `tx_decided` follow master 11.3; other kinds may carry
/// extra fields, which are optional here.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "snake_case")]
pub enum EventBody {
    Heartbeat,
    ModeChanged { from: String, to: String },
    RoleAssigned { role: String },
    ElectionResult { validators: u32, relayers: u32 },
    TxDecided {
        tx_id: String,
        approved: bool,
        #[serde(deserialize_with = "reason")]
        reason: u8,
        latency_ms: f64,
        yes: u32,
        no: u32,
    },
    VoteCast { tx_id: String, approve: bool },
    BlockCreated { height: u64, decisions: u32 },
    SyncProgress { acked_height: u64 },
    NetworkInterruption,
    NetworkRestored,
    Suspicious { detail: String },
    WhiteboardChange {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    NodeJoined {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
    NodeLeft {
        #[serde(default, skip_serializing_if = "Option::is_none")]
        detail: Option<String>,
    },
}

/// One element of the array posted to `/api/telemetry`. Byte counters are cumulative per node and transport.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct TelemetryEvent {
    pub node: String,
    pub time_ms: u64,
    pub mode: NodeMode,
    pub roles: Vec<RoleName>,
    pub pool_id: Option<String>,
    pub central_reachable: bool,
    pub peers: u32,
    #[serde(deserialize_with = "percent")]
    pub battery_pct: u8,
    pub bytes_sent: u64,
    pub bytes_received: u64,
    pub event: EventBody,
}

//! Phase 4, task 8: audit records and telemetry (master 6.4, 11.3).
use std::sync::{Arc, Mutex};

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::post;
use axum::Router;
use bitmesh_audit::{audit_kind_for, AuditLog, EventBody, HttpTelemetrySink, NullSink, TelemetryEvent, TelemetrySink};
use bitmesh_contracts::samples::{addr, h32};
use bitmesh_contracts::{AuditKind, Clock};

struct Fixed(u64);
impl Clock for Fixed {
    fn now_ms(&self) -> u64 {
        self.0
    }
}

fn samples() -> serde_json::Value {
    let p = concat!(env!("CARGO_MANIFEST_DIR"), "/../../../contracts/test-vectors/telemetry-samples.json");
    serde_json::from_str(&std::fs::read_to_string(p).unwrap()).unwrap()
}

#[test]
fn every_valid_sample_round_trips_with_the_same_field_names() {
    let s = samples();
    let valid = s["valid"].as_array().unwrap();
    assert_eq!(valid.len(), 14, "one sample per kind");
    for v in valid {
        let name = v["name"].as_str().unwrap();
        let ev: TelemetryEvent = serde_json::from_value(v["event"].clone()).unwrap_or_else(|e| panic!("{name}: {e}"));
        assert_eq!(serde_json::to_value(&ev).unwrap(), v["event"], "{name}");
    }
}

#[test]
fn every_invalid_sample_is_refused() {
    let s = samples();
    let invalid = s["invalid"].as_array().unwrap();
    assert_eq!(invalid.len(), 3);
    for v in invalid {
        assert!(serde_json::from_value::<TelemetryEvent>(v["event"].clone()).is_err(), "{}", v["name"]);
    }
}

#[test]
fn network_interruptions_are_telemetry_only_and_other_kinds_map_to_audit_kinds() {
    let none = |j: &str| {
        let b: EventBody = serde_json::from_str(j).unwrap();
        audit_kind_for(&b)
    };
    // [P-41]
    assert_eq!(none(r#"{"kind":"network_interruption"}"#), None);
    assert_eq!(none(r#"{"kind":"network_restored"}"#), None);
    assert_eq!(none(r#"{"kind":"heartbeat"}"#), None);
    assert_eq!(none(r#"{"kind":"mode_changed","from":"CENTRAL","to":"PROBING"}"#), None);
    assert_eq!(none(r#"{"kind":"suspicious","detail":"x"}"#), Some(AuditKind::Suspicious));
    assert_eq!(none(r#"{"kind":"node_joined"}"#), Some(AuditKind::NodeJoined));
    assert_eq!(none(r#"{"kind":"whiteboard_change"}"#), Some(AuditKind::WhiteboardChange));
    let id = format!("0x{}", "11".repeat(32));
    let ok = format!(r#"{{"kind":"tx_decided","tx_id":"{id}","approved":true,"reason":0,"latency_ms":1.5,"yes":3,"no":0}}"#);
    let bad = ok.replace("true", "false");
    assert_eq!(none(&ok), Some(AuditKind::TxApproved));
    assert_eq!(none(&bad), Some(AuditKind::TxRejected));
}

#[test]
fn the_audit_log_stamps_records_with_the_clock_and_cuts_long_detail() {
    let log = AuditLog::new(Arc::new(Fixed(1234)));
    let r = log.record(AuditKind::Suspicious, h32(1), addr(2), "vote mismatch");
    assert_eq!((r.kind, r.time_ms, r.pool_id, r.subject), (8, 1234, h32(1), addr(2)));
    assert_eq!(r.detail.as_slice(), b"vote mismatch");
    let long = "é".repeat(300);
    let r = log.record(AuditKind::Suspicious, h32(1), addr(2), &long);
    assert!(r.detail.len() <= 256);
    assert!(std::str::from_utf8(r.detail.as_slice()).is_ok(), "cut on a character boundary");
}

#[derive(Default)]
struct Dash {
    bodies: Mutex<Vec<serde_json::Value>>,
    auth: Mutex<Vec<String>>,
}

async fn handler(State(d): State<Arc<Dash>>, headers: HeaderMap, body: String) -> StatusCode {
    d.bodies.lock().unwrap().push(serde_json::from_str(&body).unwrap());
    d.auth.lock().unwrap().push(headers.get("authorization").and_then(|v| v.to_str().ok()).unwrap_or("").to_string());
    StatusCode::OK
}

async fn serve() -> (String, Arc<Dash>) {
    let dash = Arc::new(Dash::default());
    let app = Router::new().route("/api/telemetry", post(handler)).with_state(dash.clone());
    let l = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", l.local_addr().unwrap());
    tokio::spawn(async move { axum::serve(l, app).await.unwrap() });
    (url, dash)
}

fn event(i: u64) -> TelemetryEvent {
    static TEMPLATE: std::sync::OnceLock<TelemetryEvent> = std::sync::OnceLock::new();
    let mut e = TEMPLATE.get_or_init(|| serde_json::from_value(samples()["valid"][0]["event"].clone()).unwrap()).clone();
    e.time_ms = i;
    e
}

#[tokio::test]
async fn the_http_sink_posts_a_batch_with_the_bearer_token() {
    let (url, dash) = serve().await;
    let sink = HttpTelemetrySink::new(&url, "tok");
    for i in 0..3 {
        sink.emit(event(i)).await;
    }
    assert_eq!(sink.queued(), 3);
    assert_eq!(sink.flush_once().await.unwrap(), 3);
    assert_eq!(sink.queued(), 0);
    let bodies = dash.bodies.lock().unwrap();
    assert_eq!(bodies.len(), 1);
    let arr = bodies[0].as_array().unwrap();
    assert_eq!(arr.iter().map(|e| e["time_ms"].as_u64().unwrap()).collect::<Vec<_>>(), vec![0, 1, 2]);
    assert_eq!(dash.auth.lock().unwrap()[0], "Bearer tok");
    drop(bodies);
    assert_eq!(sink.flush_once().await.unwrap(), 0, "nothing queued, nothing sent");
    assert_eq!(dash.bodies.lock().unwrap().len(), 1);
}

#[tokio::test]
async fn the_queue_is_bounded_and_drops_the_oldest() {
    let (url, dash) = serve().await;
    let sink = HttpTelemetrySink::new(&url, "tok");
    for i in 0..10_005 {
        sink.emit(event(i)).await;
    }
    assert_eq!(sink.queued(), 10_000);
    assert_eq!(sink.dropped(), 5);
    assert_eq!(sink.flush_once().await.unwrap(), 10_000);
    let bodies = dash.bodies.lock().unwrap();
    assert_eq!(bodies.len(), 20, "sent in requests of 500");
    let first = bodies[0].as_array().unwrap()[0]["time_ms"].as_u64().unwrap();
    assert_eq!(first, 5, "the five oldest are gone");
}

#[tokio::test]
async fn a_failed_post_keeps_the_events_for_the_next_try() {
    // nothing listens on this port
    let sink = HttpTelemetrySink::new("http://127.0.0.1:9", "tok");
    sink.emit(event(1)).await;
    sink.emit(event(2)).await;
    assert!(sink.flush_once().await.is_err());
    assert_eq!(sink.queued(), 2);
}

#[tokio::test]
async fn the_background_flusher_sends_every_interval_and_the_null_sink_drops_everything() {
    let (url, dash) = serve().await;
    let sink = Arc::new(HttpTelemetrySink::with_interval(&url, "tok", std::time::Duration::from_millis(50)));
    let h = sink.spawn_flusher();
    sink.emit(event(7)).await;
    tokio::time::sleep(std::time::Duration::from_millis(300)).await;
    h.abort();
    assert_eq!(dash.bodies.lock().unwrap().len(), 1);
    NullSink.emit(event(1)).await;
}

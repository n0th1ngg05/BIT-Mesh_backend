//! Phase 4, task 5: polling the dashboard for testbench conditions (master 11.5).
use std::sync::atomic::{AtomicU16, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use axum::extract::State;
use axum::http::{HeaderMap, StatusCode};
use axum::routing::get;
use axum::Router;
use bitmesh_app::conditions_poll::{fetch_conditions, poll_conditions, spawn_poller};
use bitmesh_network::conditions::{Conditions, ConditionsHandle};

struct Dash {
    body: Mutex<String>,
    status: AtomicU16,
    last_auth: Mutex<Option<String>>,
}

async fn serve(body: &str) -> (String, Arc<Dash>, tokio::task::JoinHandle<()>) {
    let dash = Arc::new(Dash { body: Mutex::new(body.to_string()), status: AtomicU16::new(200), last_auth: Mutex::new(None) });
    let app = Router::new().route("/api/testbench/conditions", get(handler)).with_state(dash.clone());
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let handle = tokio::spawn(async move {
        axum::serve(listener, app).await.unwrap();
    });
    (url, dash, handle)
}

async fn handler(State(d): State<Arc<Dash>>, headers: HeaderMap) -> (StatusCode, String) {
    *d.last_auth.lock().unwrap() = headers.get("authorization").and_then(|v| v.to_str().ok()).map(String::from);
    (StatusCode::from_u16(d.status.load(Ordering::SeqCst)).unwrap(), d.body.lock().unwrap().clone())
}

fn client() -> reqwest::Client {
    reqwest::Client::new()
}

#[tokio::test]
async fn the_conditions_are_fetched_with_the_bearer_token() {
    let (url, dash, _h) = serve(r#"{"delay_ms":40,"offline_nodes":[2],"central_reachable":{"*":false}}"#).await;
    let c = fetch_conditions(&client(), &url, "secret-token").await.unwrap();
    assert_eq!(c.delay_ms, 40);
    assert!(c.offline(2) && !c.central_ok(0));
    assert_eq!(dash.last_auth.lock().unwrap().as_deref(), Some("Bearer secret-token"));
}

#[tokio::test]
async fn a_missing_dashboard_keeps_the_last_value() {
    let last: Conditions = serde_json::from_str(r#"{"loss_pct":30}"#).unwrap();
    let got = poll_conditions(&client(), "http://127.0.0.1:1", "t", &last).await;
    assert_eq!(got, last);
}

#[tokio::test]
async fn a_refusal_or_garbage_keeps_the_last_value() {
    let last: Conditions = serde_json::from_str(r#"{"loss_pct":30}"#).unwrap();
    let (url, dash, _h) = serve("{}").await;
    dash.status.store(403, Ordering::SeqCst);
    assert_eq!(poll_conditions(&client(), &url, "t", &last).await, last, "403 not_testbench");
    dash.status.store(200, Ordering::SeqCst);
    *dash.body.lock().unwrap() = "not json".into();
    assert_eq!(poll_conditions(&client(), &url, "t", &last).await, last, "bad json");
    *dash.body.lock().unwrap() = r#"{"loss_pct":5}"#.into();
    assert_eq!(poll_conditions(&client(), &url, "t", &last).await.loss_pct, 5, "a good answer replaces it");
}

#[tokio::test]
async fn the_poller_updates_the_shared_handle_and_survives_the_dashboard_going_away() {
    let (url, dash, server) = serve(r#"{"delay_ms":10}"#).await;
    let handle = ConditionsHandle::default();
    let poller = spawn_poller(url, "t".into(), handle.clone(), Duration::from_millis(100));
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(handle.get().delay_ms, 10);
    *dash.body.lock().unwrap() = r#"{"delay_ms":99}"#.into();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(handle.get().delay_ms, 99);
    server.abort();
    tokio::time::sleep(Duration::from_millis(500)).await;
    assert_eq!(handle.get().delay_ms, 99, "the last value stays when the dashboard is gone");
    poller.abort();
}

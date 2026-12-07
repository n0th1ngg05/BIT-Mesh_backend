//! Polls the dashboard for the testbench conditions (master 11.5: "nodes poll every second") and shares them with the
//! condition layer. A missing or refusing dashboard leaves the last value in place.
use std::time::Duration;

use bitmesh_network::conditions::{Conditions, ConditionsHandle};

#[derive(Debug, thiserror::Error)]
pub enum PollError {
    #[error("dashboard unreachable: {0}")]
    Unreachable(String),
    #[error("dashboard answered {0}")]
    Status(u16),
    #[error("dashboard sent conditions that do not parse: {0}")]
    BadBody(String),
}

/// `GET <base_url>/api/testbench/conditions` with the operator bearer token.
pub async fn fetch_conditions(client: &reqwest::Client, base_url: &str, token: &str) -> Result<Conditions, PollError> {
    let url = format!("{}/api/testbench/conditions", base_url.trim_end_matches('/'));
    let resp = client
        .get(url)
        .bearer_auth(token)
        .timeout(Duration::from_secs(2))
        .send()
        .await
        .map_err(|e| PollError::Unreachable(e.to_string()))?;
    if !resp.status().is_success() {
        return Err(PollError::Status(resp.status().as_u16()));
    }
    resp.json::<Conditions>().await.map_err(|e| PollError::BadBody(e.to_string()))
}

/// The fresh conditions, or `last` when the dashboard cannot be read. (Plan signature had a `node_index`; the indexes
/// are inside the JSON, so the fetch does not need it. Recorded in OPEN-056.)
pub async fn poll_conditions(client: &reqwest::Client, base_url: &str, token: &str, last: &Conditions) -> Conditions {
    match fetch_conditions(client, base_url, token).await {
        Ok(c) => c,
        Err(_) => last.clone(),
    }
}

/// Polls forever at `interval` (master 11.5 says every second; the caller passes it) and stores each result in `handle`.
pub fn spawn_poller(base_url: String, token: String, handle: ConditionsHandle, interval: Duration) -> tokio::task::JoinHandle<()> {
    tokio::spawn(async move {
        let client = reqwest::Client::new();
        loop {
            let next = poll_conditions(&client, &base_url, &token, &handle.get()).await;
            handle.set(next);
            tokio::time::sleep(interval).await;
        }
    })
}

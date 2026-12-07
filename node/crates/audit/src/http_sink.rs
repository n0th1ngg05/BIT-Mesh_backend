//! Telemetry sinks. The HTTP sink batches (default every second) into one `POST /api/telemetry` with the node
//! bearer token; its queue is bounded and drops the oldest events beyond 10,000 so a dead dashboard cannot grow
//! memory. `NullSink` is used where there is no observer (production until observers exist).
use std::collections::VecDeque;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use async_trait::async_trait;

use crate::TelemetryEvent;

const MAX_QUEUE: usize = 10_000;
const MAX_BATCH: usize = 500;

#[async_trait]
pub trait TelemetrySink: Send + Sync {
    async fn emit(&self, event: TelemetryEvent);
}

pub struct NullSink;

#[async_trait]
impl TelemetrySink for NullSink {
    async fn emit(&self, _event: TelemetryEvent) {}
}

#[derive(Debug, thiserror::Error)]
pub enum SinkError {
    #[error("telemetry post failed: {0}")]
    Http(String),
    #[error("dashboard answered {0}")]
    Status(u16),
}

pub struct HttpTelemetrySink {
    url: String,
    token: String,
    interval: Duration,
    client: reqwest::Client,
    queue: Mutex<VecDeque<TelemetryEvent>>,
    dropped: AtomicU64,
}

impl HttpTelemetrySink {
    /// `base_url` is the dashboard's address; events go to `<base_url>/api/telemetry`. Flushes every second.
    pub fn new(base_url: &str, token: &str) -> Self {
        Self::with_interval(base_url, token, Duration::from_secs(1))
    }

    pub fn with_interval(base_url: &str, token: &str, interval: Duration) -> Self {
        HttpTelemetrySink {
            url: format!("{}/api/telemetry", base_url.trim_end_matches('/')),
            token: token.to_string(),
            interval,
            client: reqwest::Client::builder().timeout(Duration::from_secs(5)).build().expect("client"),
            queue: Mutex::new(VecDeque::new()),
            dropped: AtomicU64::new(0),
        }
    }

    pub fn queued(&self) -> usize {
        self.queue.lock().unwrap().len()
    }

    /// Events dropped because the queue was full.
    pub fn dropped(&self) -> u64 {
        self.dropped.load(Ordering::SeqCst)
    }

    fn push_back_bounded(&self, q: &mut VecDeque<TelemetryEvent>, e: TelemetryEvent) {
        if q.len() >= MAX_QUEUE {
            q.pop_front();
            self.dropped.fetch_add(1, Ordering::SeqCst);
        }
        q.push_back(e);
    }

    /// Send everything queued, in requests of at most `MAX_BATCH` events (a full queue in one body could be
    /// refused as too large). On failure the unsent events go back to the front of the queue (still bounded;
    /// the oldest are dropped first). Returns how many events were sent.
    pub async fn flush_once(&self) -> Result<usize, SinkError> {
        let mut all: VecDeque<TelemetryEvent> = std::mem::take(&mut *self.queue.lock().unwrap());
        let mut sent = 0;
        while !all.is_empty() {
            let take = all.len().min(MAX_BATCH);
            let batch: Vec<TelemetryEvent> = all.iter().take(take).cloned().collect();
            let result = self.client.post(&self.url).bearer_auth(&self.token).json(&batch).send().await;
            let err = match result {
                Ok(r) if r.status().is_success() => {
                    all.drain(..take);
                    sent += take;
                    continue;
                }
                Ok(r) => SinkError::Status(r.status().as_u16()),
                Err(e) => SinkError::Http(e.to_string()),
            };
            let mut q = self.queue.lock().unwrap();
            let newer: Vec<TelemetryEvent> = q.drain(..).collect();
            for e in all.into_iter().chain(newer) {
                self.push_back_bounded(&mut q, e);
            }
            return Err(err);
        }
        Ok(sent)
    }

    /// Flush on every interval until the task is aborted. Failures are retried at the next interval.
    pub fn spawn_flusher(self: &Arc<Self>) -> tokio::task::JoinHandle<()> {
        let me = self.clone();
        tokio::spawn(async move {
            let mut t = tokio::time::interval(me.interval);
            loop {
                t.tick().await;
                let _ = me.flush_once().await;
            }
        })
    }
}

#[async_trait]
impl TelemetrySink for HttpTelemetrySink {
    async fn emit(&self, event: TelemetryEvent) {
        let mut q = self.queue.lock().unwrap();
        self.push_back_bounded(&mut q, event);
    }
}

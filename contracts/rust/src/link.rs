//! Small interfaces shared by several crates (master 11.1): the clock, the network error and the central link.
//! They live here because `network` (condition layer), `sync` (WebSocket client) and `app` all need them and the
//! dependency table (master 4) lets those crates share only `contracts` and `auth` (decision in the phase 4 build log).
use std::sync::atomic::{AtomicU64, Ordering};

use async_trait::async_trait;

use crate::envelope::Envelope;

pub trait Clock: Send + Sync {
    fn now_ms(&self) -> u64;
}

/// Wall-clock time (milliseconds since the Unix epoch).
#[derive(Debug, Default, Clone, Copy)]
pub struct SystemClock;

impl Clock for SystemClock {
    fn now_ms(&self) -> u64 {
        std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
    }
}

/// A clock tests move by hand.
#[derive(Debug, Default)]
pub struct ManualClock(AtomicU64);

impl ManualClock {
    pub fn new(start_ms: u64) -> Self {
        ManualClock(AtomicU64::new(start_ms))
    }
    pub fn set(&self, ms: u64) {
        self.0.store(ms, Ordering::SeqCst);
    }
    pub fn advance(&self, ms: u64) {
        self.0.fetch_add(ms, Ordering::SeqCst);
    }
}

impl Clock for ManualClock {
    fn now_ms(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum NetError {
    #[error("timed out")]
    Timeout,
    #[error("unreachable: {0}")]
    Unreachable(String),
    /// The other side answered with an error or an unexpected message.
    #[error("refused: {0}")]
    Refused(String),
    #[error("bad frame: {0}")]
    BadFrame(String),
    #[error("connection closed")]
    Closed,
    #[error("{0}")]
    Other(String),
}

/// The link to the central server (master 11.1, 11.2).
#[async_trait]
pub trait CentralLink: Send + Sync {
    /// Round-trip time of `GET /health` in milliseconds.
    async fn health(&self) -> Result<u32, NetError>;
    /// Sends one frame over the WebSocket and returns the reply frame.
    async fn call(&self, env: Envelope) -> Result<Envelope, NetError>;
}

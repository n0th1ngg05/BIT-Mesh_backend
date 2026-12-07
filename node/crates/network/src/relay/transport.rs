//! `RelayTransport`: request/reply messages between nodes over a LoRa relay (phase 10, blueprint `10-relay.md`, task 4).
//!
//! The transport talks to one relay through the host link (SLIP-framed `HostFrame`s). What it carries is a *relay message*:
//! `kind u8 (0 request, 1 reply) ‖ correlation u32 (big-endian) ‖ body`, where `body` is exactly what the libp2p
//! request-response protocol would carry (a plain hello or a sealed channel frame, master 7.2), so the secure channel runs
//! over the relay unchanged. The relay never sees inside it.
//!
//! The owner of the link feeds inbound bytes with [`RelayTransport::feed`] (the serial reader thread, or the Android BLE
//! callback through the FFI) and supplies a send function for outbound bytes (`external`) or a serial port (`serial`).
use std::collections::HashMap;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bitmesh_contracts::{MsgType, NetError};
use tokio::sync::{mpsc, oneshot};

use super::frame::MAX_PAYLOAD;
use super::slip::{slip_encode, HostFrame, HostKind, SlipDecoder};

/// Largest relay message the firmware reassembles (`RF_MAX_MESSAGE`, `relayframe.h`).
pub const MAX_MESSAGE: usize = 2048;
const HEADER: usize = 5;
const KIND_REQUEST: u8 = 0;
const KIND_REPLY: u8 = 1;

/// Message types the relay carries (blueprint 10, global constraints). Everything else is refused before it reaches the relay.
pub const CARRIED_TYPES: [MsgType; 8] = [
    MsgType::TxRequest,
    MsgType::ConsensusRequest,
    MsgType::Decision,
    MsgType::SignedVote,
    MsgType::Heartbeat,
    MsgType::DirectoryLookup,
    MsgType::DirectoryResult,
    MsgType::SessionHello,
];

pub fn carried(t: MsgType) -> bool {
    CARRIED_TYPES.contains(&t)
}

/// Per-transport counters (they feed telemetry). All values are bytes of relay messages or counts of events.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RelayStats {
    pub bytes_sent: u64,
    pub bytes_received: u64,
    pub messages_sent: u64,
    pub messages_received: u64,
    /// host frames the relay reported as failed after its retry (status type 4)
    pub send_failures: u64,
    /// host frames the relay acknowledged as delivered (status type 3)
    pub acks: u64,
    pub bad_host_frames: u64,
}

/// A request that arrived over the relay and waits for an answer.
#[derive(Debug)]
pub struct RelayRequest {
    pub from_relay: u16,
    pub corr: u32,
    pub body: Vec<u8>,
}

type SendFn = Arc<dyn Fn(Vec<u8>) -> Result<(), String> + Send + Sync>;

pub struct RelayTransport {
    send: SendFn,
    decoder: Mutex<SlipDecoder>,
    pending: Mutex<HashMap<(u16, u32), oneshot::Sender<Vec<u8>>>>,
    inbound_tx: mpsc::UnboundedSender<RelayRequest>,
    inbound_rx: Mutex<Option<mpsc::UnboundedReceiver<RelayRequest>>>,
    next_corr: AtomicU32,
    closed: AtomicBool,
    bytes_sent: AtomicU64,
    bytes_received: AtomicU64,
    messages_sent: AtomicU64,
    messages_received: AtomicU64,
    send_failures: AtomicU64,
    acks: AtomicU64,
    bad: AtomicU64,
}

impl RelayTransport {
    /// A transport whose outbound SLIP bytes go to `send` (a BLE write on Android, a test pipe, ...). Inbound bytes are
    /// handed to [`feed`](Self::feed).
    pub fn external(send: impl Fn(Vec<u8>) -> Result<(), String> + Send + Sync + 'static) -> Arc<RelayTransport> {
        let (inbound_tx, inbound_rx) = mpsc::unbounded_channel();
        Arc::new(RelayTransport {
            send: Arc::new(send),
            decoder: Mutex::new(SlipDecoder::new(3 + MAX_MESSAGE + HEADER + 16)),
            pending: Mutex::new(HashMap::new()),
            inbound_tx,
            inbound_rx: Mutex::new(Some(inbound_rx)),
            next_corr: AtomicU32::new(1),
            closed: AtomicBool::new(false),
            bytes_sent: AtomicU64::new(0),
            bytes_received: AtomicU64::new(0),
            messages_sent: AtomicU64::new(0),
            messages_received: AtomicU64::new(0),
            send_failures: AtomicU64::new(0),
            acks: AtomicU64::new(0),
            bad: AtomicU64::new(0),
        })
    }

    /// Opens a serial port to the relay (`path` like `/dev/ttyUSB0` or `COM3`) at `baud`.
    pub fn serial(path: &str, baud: u32) -> Result<Arc<RelayTransport>, NetError> {
        super::serial::open(path, baud)
    }

    pub fn close(&self) {
        self.closed.store(true, Ordering::SeqCst);
        self.pending.lock().expect("pending lock").clear(); // dropping the senders fails the waiting requests
    }

    pub fn is_closed(&self) -> bool {
        self.closed.load(Ordering::SeqCst)
    }

    pub fn stats(&self) -> RelayStats {
        RelayStats {
            bytes_sent: self.bytes_sent.load(Ordering::Relaxed),
            bytes_received: self.bytes_received.load(Ordering::Relaxed),
            messages_sent: self.messages_sent.load(Ordering::Relaxed),
            messages_received: self.messages_received.load(Ordering::Relaxed),
            send_failures: self.send_failures.load(Ordering::Relaxed),
            acks: self.acks.load(Ordering::Relaxed),
            bad_host_frames: self.bad.load(Ordering::Relaxed),
        }
    }

    /// The receiver of requests that arrive over the relay. There is one; the second call returns `None`.
    pub fn take_incoming(&self) -> Option<mpsc::UnboundedReceiver<RelayRequest>> {
        self.inbound_rx.lock().expect("inbound lock").take()
    }

    /// Hands bytes read from the host link to the transport. Complete host frames are interpreted at once.
    pub fn feed(&self, bytes: &[u8]) {
        let frames = self.decoder.lock().expect("decoder lock").push(bytes);
        for raw in frames {
            match HostFrame::decode(&raw) {
                Ok(f) => self.on_host_frame(f),
                Err(_) => {
                    self.bad.fetch_add(1, Ordering::Relaxed);
                }
            }
        }
    }

    fn on_host_frame(&self, f: HostFrame) {
        match f.kind {
            HostKind::Deliver => self.on_message(f.dst_relay, f.data),
            HostKind::Status => match f.data.first() {
                Some(3) => {
                    self.acks.fetch_add(1, Ordering::Relaxed);
                }
                Some(4) => {
                    self.send_failures.fetch_add(1, Ordering::Relaxed);
                }
                _ => {}
            },
            HostKind::Send => {
                self.bad.fetch_add(1, Ordering::Relaxed); // a relay never sends this kind to the host
            }
        }
    }

    /// `from` is the relay that sent the message (the `dst_relay` field of a Deliver frame carries the sender, OPEN-108).
    fn on_message(&self, from: u16, data: Vec<u8>) {
        if data.len() < HEADER {
            self.bad.fetch_add(1, Ordering::Relaxed);
            return;
        }
        self.bytes_received.fetch_add(data.len() as u64, Ordering::Relaxed);
        self.messages_received.fetch_add(1, Ordering::Relaxed);
        let corr = u32::from_be_bytes([data[1], data[2], data[3], data[4]]);
        let body = data[HEADER..].to_vec();
        match data[0] {
            KIND_REQUEST => {
                let _ = self.inbound_tx.send(RelayRequest { from_relay: from, corr, body });
            }
            KIND_REPLY => {
                if let Some(tx) = self.pending.lock().expect("pending lock").remove(&(from, corr)) {
                    let _ = tx.send(body);
                }
            }
            _ => {
                self.bad.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    fn transmit(&self, dst_relay: u16, kind: u8, corr: u32, body: &[u8]) -> Result<(), NetError> {
        if self.is_closed() {
            return Err(NetError::Closed);
        }
        let mut data = Vec::with_capacity(HEADER + body.len());
        data.push(kind);
        data.extend(corr.to_be_bytes());
        data.extend(body);
        if data.len() > MAX_MESSAGE || data.len().div_ceil(MAX_PAYLOAD) > 255 {
            return Err(NetError::BadFrame(format!("{} bytes do not fit one relay message (limit {MAX_MESSAGE})", data.len())));
        }
        let n = data.len() as u64;
        let host = HostFrame { kind: HostKind::Send, dst_relay, data }.encode();
        (self.send)(slip_encode(&host)).map_err(|e| NetError::Unreachable(format!("relay link: {e}")))?;
        self.bytes_sent.fetch_add(n, Ordering::Relaxed);
        self.messages_sent.fetch_add(1, Ordering::Relaxed);
        Ok(())
    }

    /// Sends `body` to the relay `dst_relay` and waits up to `timeout` for the reply body.
    pub async fn request(&self, dst_relay: u16, body: &[u8], timeout: Duration) -> Result<Vec<u8>, NetError> {
        let corr = self.next_corr.fetch_add(1, Ordering::Relaxed);
        let (tx, rx) = oneshot::channel();
        self.pending.lock().expect("pending lock").insert((dst_relay, corr), tx);
        if let Err(e) = self.transmit(dst_relay, KIND_REQUEST, corr, body) {
            self.pending.lock().expect("pending lock").remove(&(dst_relay, corr));
            return Err(e);
        }
        match tokio::time::timeout(timeout, rx).await {
            Ok(Ok(reply)) => Ok(reply),
            Ok(Err(_)) => Err(NetError::Closed),
            Err(_) => {
                self.pending.lock().expect("pending lock").remove(&(dst_relay, corr));
                Err(NetError::Timeout)
            }
        }
    }

    /// Answers a request that arrived over the relay.
    pub fn respond(&self, to_relay: u16, corr: u32, body: &[u8]) -> Result<(), NetError> {
        self.transmit(to_relay, KIND_REPLY, corr, body)
    }
}

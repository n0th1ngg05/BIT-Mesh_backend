//! Public types of the network layer: topics, events and configuration.
use std::sync::{Arc, Mutex};
use std::time::Duration;

use bitmesh_auth::certs::TrustAnchor;
use bitmesh_contracts::{Address, Clock, DeviceCertificate, Envelope, Hash32, IssuerCertificate};
use libp2p::{Multiaddr, PeerId};
use tokio::sync::{mpsc, oneshot};

/// Gossip topics (master 6.5). Transaction contents are never gossiped.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub enum Topic {
    /// `bitmesh/discovery`: LossReport, CapabilityReport before a pool exists.
    Discovery,
    /// `bitmesh/<pool_id_hex>/control`: RoleBallot, TimeBeacon, Heartbeat, RoleChange, MemberSetAnnounce.
    Control(Hash32),
}

impl Topic {
    pub fn name(&self) -> String {
        match self {
            Topic::Discovery => "bitmesh/discovery".to_string(),
            Topic::Control(pool) => format!("bitmesh/{}/control", pool.to_hex().trim_start_matches("0x")),
        }
    }
}

#[derive(Debug, Clone)]
pub enum NetEvent {
    /// A peer was found (mDNS, identify, or a dial). `addrs` are the addresses it can be reached at.
    PeerDiscovered { peer_id: PeerId, addrs: Vec<Multiaddr> },
    /// A verified envelope arrived on a gossip topic this node joined.
    Gossip { topic: Topic, env: Envelope },
    /// A verified request. Answer it with `reply.reply(..)`; unanswered requests time out at the sender.
    Request { from: Address, env: Envelope, reply: ReplyHandle },
    /// The last connection to the peer closed.
    PeerLost { peer_id: PeerId },
}

/// Lets the application answer one inbound request. Cloneable so events can be cloned; only the first reply counts.
#[derive(Clone)]
pub struct ReplyHandle {
    pub(crate) tx: Arc<Mutex<Option<oneshot::Sender<Vec<Envelope>>>>>,
}

impl ReplyHandle {
    pub(crate) fn new() -> (ReplyHandle, oneshot::Receiver<Vec<Envelope>>) {
        let (tx, rx) = oneshot::channel();
        (ReplyHandle { tx: Arc::new(Mutex::new(Some(tx))) }, rx)
    }

    /// Sends the answer (zero or more envelopes). Returns false if it was already answered or the sender gave up.
    pub fn reply(&self, envs: Vec<Envelope>) -> bool {
        match self.tx.lock().expect("reply lock").take() {
            Some(tx) => tx.send(envs).is_ok(),
            None => false,
        }
    }
}

impl std::fmt::Debug for ReplyHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("ReplyHandle")
    }
}

/// Everything `Libp2pNetwork::start` needs.
#[derive(Clone)]
pub struct NetConfig {
    /// TCP port (and UDP port for QUIC); 0 picks a free one.
    pub listen_port: u16,
    pub enable_quic: bool,
    /// mDNS discovery on the local network (unreliable on loopback and in sandboxes: use `bootstrap` there).
    pub enable_mdns: bool,
    /// Peers to dial at start, as multiaddr text like `/ip4/127.0.0.1/tcp/9001`.
    pub bootstrap: Vec<String>,
    /// Root key every certificate must chain to.
    pub anchor: TrustAnchor,
    pub clock: Arc<dyn Clock>,
    /// `clock.max_offset_ms`: envelopes sent further from local time than this are dropped.
    pub max_offset_ms: u64,
    /// How long `request` waits for the answer.
    pub request_timeout: Duration,
    /// This node's own certificates, sent in `SessionHello`.
    pub device_cert: DeviceCertificate,
    pub issuer_cert: IssuerCertificate,
    /// `channel.rekey_messages` and `channel.rekey_seconds`.
    pub rekey_messages: u64,
    pub rekey_seconds: u64,
}

impl NetConfig {
    #[allow(clippy::too_many_arguments)]
    pub fn new(
        anchor: TrustAnchor,
        clock: Arc<dyn Clock>,
        max_offset_ms: u64,
        device_cert: DeviceCertificate,
        issuer_cert: IssuerCertificate,
        rekey_messages: u64,
        rekey_seconds: u64,
    ) -> Self {
        NetConfig {
            listen_port: 0,
            enable_quic: true,
            enable_mdns: true,
            bootstrap: Vec::new(),
            anchor,
            clock,
            max_offset_ms,
            request_timeout: Duration::from_secs(5),
            device_cert,
            issuer_cert,
            rekey_messages,
            rekey_seconds,
        }
    }
}

/// Cumulative envelope bytes this node moved (for telemetry).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct NetStats {
    pub bytes_sent: u64,
    pub bytes_received: u64,
    pub envelopes_dropped: u64,
}

pub(crate) type Subscribers = Arc<Mutex<Vec<mpsc::Sender<NetEvent>>>>;

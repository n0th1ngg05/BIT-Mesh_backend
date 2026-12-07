//! bitmesh-network: the `Network` trait and its libp2p implementation (master 3.2, 6.5, 7.2, 11.1).
//!
//! `Libp2pNetwork` speaks libp2p over TCP (Noise + Yamux) with a QUIC listener, discovers peers with mDNS and identify, and
//! carries two kinds of traffic: request-response `/bitmesh/rr/1` and gossip topics. Every received envelope is checked
//! against the keys of peers this node has verified (`PeerKeys`) before it reaches the application.
mod codec;
mod events;
mod swarm;
pub mod topics;
mod validate;

use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, RwLock};

use async_trait::async_trait;
use bitmesh_auth::KeyStore;
use bitmesh_contracts::{encode_frame, Address, DeviceCertificate, Envelope, ErrorMsg, IssuerCertificate, MsgType, NetError};
use libp2p::{Multiaddr, PeerId};
use ssz::Decode;
use tokio::sync::mpsc;

pub use codec::{decode_envelopes, encode_envelopes};
pub use events::{NetConfig, NetEvent, NetStats, ReplyHandle, Topic};
pub use validate::{DropReason, PeerKeys};

use swarm::{Command, Shared};

#[async_trait]
pub trait Network: Send + Sync {
    async fn request(&self, to: &Address, env: Envelope) -> Result<Vec<Envelope>, NetError>;
    async fn send(&self, to: &Address, env: Envelope) -> Result<(), NetError>;
    fn publish(&self, topic: Topic, env: Envelope) -> Result<(), NetError>;
    fn session_mac_key(&self, peer: &Address) -> Option<[u8; 32]>;
    fn subscribe(&self) -> mpsc::Receiver<NetEvent>;
}

/// Joining and leaving gossip topics. The locked `Network` trait (master 11.1) has no such method, so it is a separate
/// trait that `Libp2pNetwork` and the testbench wrapper implement (OPEN-054).
pub trait TopicControl: Send + Sync {
    fn join_topic(&self, topic: Topic);
    fn leave_topic(&self, topic: Topic);
}

pub struct Libp2pNetwork {
    shared: Arc<Shared>,
    cmd: mpsc::UnboundedSender<Command>,
    local_peer_id: PeerId,
    task: tokio::task::JoinHandle<()>,
}

impl Drop for Libp2pNetwork {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Libp2pNetwork {
    /// Starts listening (TCP, and QUIC when enabled), dials the bootstrap peers and joins the discovery topic.
    /// The returned receiver gets every event from now on; more receivers come from `subscribe()`.
    pub async fn start(cfg: NetConfig, ks: Arc<dyn KeyStore>) -> Result<(Self, mpsc::Receiver<NetEvent>), NetError> {
        let (event_tx, event_rx) = mpsc::channel(4096);
        let shared = Arc::new(Shared {
            clock: cfg.clock.clone(),
            ks,
            keys: PeerKeys::new(cfg.anchor.clone()),
            max_offset_ms: cfg.max_offset_ms,
            request_timeout: cfg.request_timeout,
            subscribers: Arc::new(Mutex::new(vec![event_tx])),
            listen: Mutex::new(Vec::new()),
            peers: RwLock::new(Default::default()),
            sent: Default::default(),
            received: Default::default(),
            dropped: Default::default(),
        });
        let mut sw = swarm::build(&cfg)?;
        let local_peer_id = *sw.local_peer_id();
        let tcp: Multiaddr = format!("/ip4/0.0.0.0/tcp/{}", cfg.listen_port).parse().map_err(|e: libp2p::multiaddr::Error| NetError::Other(e.to_string()))?;
        sw.listen_on(tcp).map_err(|e| NetError::Unreachable(e.to_string()))?;
        if cfg.enable_quic {
            let quic: Multiaddr = format!("/ip4/0.0.0.0/udp/{}/quic-v1", cfg.listen_port).parse().map_err(|e: libp2p::multiaddr::Error| NetError::Other(e.to_string()))?;
            sw.listen_on(quic).map_err(|e| NetError::Unreachable(e.to_string()))?;
        }
        let (cmd, cmd_rx) = mpsc::unbounded_channel();
        for peer in &cfg.bootstrap {
            let addr: Multiaddr = peer.parse().map_err(|e: libp2p::multiaddr::Error| NetError::Other(format!("bad bootstrap address {peer}: {e}")))?;
            let _ = cmd.send(Command::Dial(addr));
        }
        let _ = cmd.send(Command::Join(Topic::Discovery));
        let task = tokio::spawn(swarm::run(sw, cmd_rx, cmd.clone(), shared.clone()));
        Ok((Libp2pNetwork { shared, cmd, local_peer_id, task }, event_rx))
    }

    pub fn local_peer_id(&self) -> PeerId {
        self.local_peer_id
    }

    /// Addresses the node is listening on (filled in shortly after `start`).
    pub fn listen_addrs(&self) -> Vec<Multiaddr> {
        self.shared.listen.lock().expect("listen lock").clone()
    }

    pub fn dial(&self, addr: Multiaddr) {
        let _ = self.cmd.send(Command::Dial(addr));
    }

    /// Remembers where `address` can be reached (from a verified `CapabilityReport` or `DirectoryResult`).
    pub fn register_peer(&self, address: Address, peer_id: PeerId, addrs: Vec<Multiaddr>) {
        self.shared.peers.write().expect("peers lock").insert(address, peer_id);
        for addr in addrs {
            let _ = self.cmd.send(Command::AddAddress(peer_id, addr));
        }
    }

    /// Verifies a peer's certificates and remembers its signing key, so its envelopes are admitted.
    pub fn learn_peer(&self, device: &DeviceCertificate, issuer: &IssuerCertificate, revoked: &HashSet<Address>) -> Result<(), DropReason> {
        self.shared.keys.learn(device, issuer, revoked, self.shared.clock.now_ms())
    }

    pub fn peer_keys(&self) -> &PeerKeys {
        &self.shared.keys
    }

    pub fn stats(&self) -> NetStats {
        NetStats {
            bytes_sent: self.shared.sent.load(Ordering::Relaxed),
            bytes_received: self.shared.received.load(Ordering::Relaxed),
            envelopes_dropped: self.shared.dropped.load(Ordering::Relaxed),
        }
    }

    fn peer_of(&self, to: &Address) -> Result<PeerId, NetError> {
        self.shared.peers.read().expect("peers lock").get(to).copied().ok_or_else(|| NetError::Unreachable(format!("no known peer for {to:?}")))
    }

    async fn round_trip(&self, to: &Address, env: Envelope) -> Result<Vec<Envelope>, NetError> {
        let peer = self.peer_of(to)?;
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.cmd.send(Command::Request { peer, bytes: encode_frame(&env), tx }).map_err(|_| NetError::Closed)?;
        let bytes = match tokio::time::timeout(self.shared.request_timeout, rx).await {
            Err(_) => return Err(NetError::Timeout),
            Ok(Err(_)) => return Err(NetError::Closed),
            Ok(Ok(result)) => result?,
        };
        swarm::admit_responses(&self.shared, &bytes)
    }
}

#[async_trait]
impl Network for Libp2pNetwork {
    async fn request(&self, to: &Address, env: Envelope) -> Result<Vec<Envelope>, NetError> {
        self.round_trip(to, env).await
    }

    async fn send(&self, to: &Address, env: Envelope) -> Result<(), NetError> {
        for reply in self.round_trip(to, env).await? {
            if reply.msg_type().ok() == Some(MsgType::ErrorMsg) {
                let err = ErrorMsg::from_ssz_bytes(reply.payload.as_slice()).map_err(|e| NetError::BadFrame(format!("{e:?}")))?;
                if err.code != 0 {
                    return Err(NetError::Refused(format!("peer error {}: {}", err.code, String::from_utf8_lossy(err.detail.as_slice()))));
                }
            }
        }
        Ok(())
    }

    fn publish(&self, topic: Topic, env: Envelope) -> Result<(), NetError> {
        self.cmd.send(Command::Publish(topic, encode_frame(&env))).map_err(|_| NetError::Closed)
    }

    fn session_mac_key(&self, _peer: &Address) -> Option<[u8; 32]> {
        None // sessions arrive with the secure channel (task 4)
    }

    fn subscribe(&self) -> mpsc::Receiver<NetEvent> {
        let (tx, rx) = mpsc::channel(4096);
        self.shared.subscribers.lock().expect("subscribers lock").push(tx);
        rx
    }
}

impl TopicControl for Libp2pNetwork {
    fn join_topic(&self, topic: Topic) {
        let _ = self.cmd.send(Command::Join(topic));
    }
    fn leave_topic(&self, topic: Topic) {
        let _ = self.cmd.send(Command::Leave(topic));
    }
}

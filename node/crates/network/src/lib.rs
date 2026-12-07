//! bitmesh-network: the `Network` trait and its libp2p implementation (master 3.2, 6.5, 7.2, 11.1).
//!
//! `Libp2pNetwork` speaks libp2p over TCP (Noise + Yamux) with a QUIC listener, discovers peers with mDNS and identify, and
//! carries two kinds of traffic: request-response `/bitmesh/rr/1` and gossip topics. Every received envelope is checked
//! against the keys of peers this node has verified (`PeerKeys`) before it reaches the application.
pub mod channel;
pub mod conditions;
pub mod mem;
pub mod relay;
mod codec;
mod events;
mod route;
mod swarm;
pub mod topics;
mod validate;

use std::collections::HashSet;
use std::sync::atomic::Ordering;
use std::sync::{Arc, Mutex, RwLock};

use async_trait::async_trait;
use bitmesh_auth::KeyStore;
use bitmesh_contracts::{encode_frame, Address, DeviceCertificate, Envelope, ErrorMsg, Hash32, IssuerCertificate, MsgType, NetError, SessionHello, SignatureBytes};
pub use libp2p::{Multiaddr, PeerId};
use ssz::{Decode, Encode};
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
    serial: Mutex<std::collections::HashMap<Address, Arc<tokio::sync::Mutex<()>>>>,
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
            sessions: Default::default(),
            device_cert: cfg.device_cert.clone(),
            issuer_cert: cfg.issuer_cert.clone(),
            rekey_messages: cfg.rekey_messages,
            rekey_seconds: cfg.rekey_seconds,
            subscribers: Arc::new(Mutex::new(vec![event_tx])),
            listen: Mutex::new(Vec::new()),
            peers: RwLock::new(Default::default()),
            relay_routes: Default::default(),
            via_relay: Default::default(),
            relay: RwLock::new(None),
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
        Ok((Libp2pNetwork { shared, cmd, local_peer_id, serial: Mutex::new(Default::default()), task }, event_rx))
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
        self.shared.via_relay.write().expect("relay lock").remove(&address); // fresh IP information: try the IP route again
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

    /// Attaches the relay link: peers with a registered relay id that cannot be reached over IP are reached through it.
    /// Requests that arrive over the relay are answered by the same code as requests over libp2p.
    pub fn attach_relay(&self, transport: Arc<relay::RelayTransport>) {
        route::attach(&self.shared, transport);
    }

    /// Remembers the relay that reaches `address` (the `/bitmesh-relay/<id>` entry of a directory result).
    pub fn register_relay(&self, address: Address, relay_id: u16) {
        self.shared.relay_routes.write().expect("relay lock").insert(address, relay_id);
    }

    /// Splits a directory entry list into libp2p addresses and relay ids, registering both for `address`.
    pub fn register_directory_entries(&self, address: Address, peer_id: PeerId, entries: &[String]) {
        let mut addrs = Vec::new();
        for e in entries {
            match route::parse_relay_entry(e) {
                Some(id) => self.register_relay(address, id),
                None => {
                    if let Ok(a) = e.parse::<Multiaddr>() {
                        addrs.push(a);
                    }
                }
            }
        }
        self.register_peer(address, peer_id, addrs);
    }

    /// True while requests to `address` go through the relay.
    pub fn uses_relay(&self, address: &Address) -> bool {
        route::peer_for(&self.shared, address).is_some_and(|p| route::relay_id_of(&p).is_some())
    }

    pub fn relay_stats(&self) -> Option<relay::RelayStats> {
        self.shared.relay.read().expect("relay lock").as_ref().map(|t| t.stats())
    }

    pub fn stats(&self) -> NetStats {
        NetStats {
            bytes_sent: self.shared.sent.load(Ordering::Relaxed),
            bytes_received: self.shared.received.load(Ordering::Relaxed),
            envelopes_dropped: self.shared.dropped.load(Ordering::Relaxed),
        }
    }

    fn peer_of(&self, to: &Address) -> Result<PeerId, NetError> {
        route::peer_for(&self.shared, to).ok_or_else(|| NetError::Unreachable(format!("no known peer for {to:?}")))
    }

    /// Sends one raw request-response body and returns the raw reply body.
    async fn exchange(&self, peer: PeerId, bytes: Vec<u8>) -> Result<Vec<u8>, NetError> {
        if let Some(relay_id) = route::relay_id_of(&peer) {
            return route::exchange_relay(&self.shared, relay_id, &bytes).await;
        }
        let (tx, rx) = tokio::sync::oneshot::channel();
        self.cmd.send(Command::Request { peer, bytes, tx }).map_err(|_| NetError::Closed)?;
        match tokio::time::timeout(self.shared.request_timeout, rx).await {
            Err(_) => Err(NetError::Timeout),
            Ok(Err(_)) => Err(NetError::Closed),
            Ok(Ok(result)) => result,
        }
    }

    /// Test hook: sends `body` exactly as given (no session, no sealing) and returns the raw reply.
    #[doc(hidden)]
    pub async fn exchange_raw_for_test(&self, to: &Address, body: Vec<u8>) -> Result<Vec<u8>, NetError> {
        let peer = self.peer_of(to)?;
        self.exchange(peer, body).await
    }

    fn serial_lock(&self, to: &Address) -> Arc<tokio::sync::Mutex<()>> {
        self.serial.lock().expect("serial lock").entry(*to).or_default().clone()
    }

    pub fn session_count(&self) -> usize {
        self.shared.sessions.count()
    }

    /// Runs the secure-channel handshake with `to` (master 7.2) unless a session exists. Requests do this by themselves
    /// on first contact; call it directly to prepare control gossip.
    pub async fn establish(&self, to: &Address) -> Result<(), NetError> {
        let lock = self.serial_lock(to);
        let _guard = lock.lock().await;
        self.establish_locked(to).await
    }

    async fn establish_locked(&self, to: &Address) -> Result<(), NetError> {
        if self.shared.sessions.get(to).is_some() {
            return Ok(());
        }
        let peer = self.peer_of(to)?;
        let sh = &self.shared;
        let me = sh.ks.address();
        let eph = bitmesh_auth::channel::Ephemeral::new(&mut rand::rng());
        let hello = |sig| SessionHello {
            ephemeral_x25519: Hash32(eph.public()),
            device_cert: sh.device_cert.clone(),
            issuer_cert: sh.issuer_cert.clone(),
            transcript_signature: sig,
        };
        let send_hello = |h: SessionHello| swarm::plain_body_single(&bitmesh_auth::seal_envelope(sh.ks.as_ref(), MsgType::SessionHello, sh.clock.now_ms(), h.as_ssz_bytes()));
        let refused = |what: &str| NetError::Refused(format!("secure channel with {to:?}: {what}"));

        // hello 1 → hello 2
        let reply = self.exchange(peer, send_hello(hello(SignatureBytes([0; 64])))).await?;
        let envs = self.open_plain(&reply)?;
        let their = envs.iter().find(|e| e.msg_type().ok() == Some(MsgType::SessionHello) && e.sender == *to).ok_or_else(|| self.refusal_in(&envs, "no hello in reply"))?;
        let theirs = SessionHello::from_ssz_bytes(their.payload.as_slice()).map_err(|_| refused("bad hello"))?;
        let transcript = bitmesh_auth::channel::hello_transcript(&eph.public(), &theirs.ephemeral_x25519.0, &me, to);
        if !bitmesh_auth::verify(&theirs.device_cert.signing_key, "hello", &transcript, &theirs.transcript_signature) {
            return Err(refused("bad transcript signature"));
        }
        let secret = eph.agree(&theirs.ephemeral_x25519.0).map_err(|_| refused("bad ephemeral key"))?;
        let keys = bitmesh_auth::channel::derive_channel_keys(secret, &transcript, true);

        // hello 3 → ack
        let ack = self.exchange(peer, send_hello(hello(sh.ks.sign("hello", &transcript)))).await?;
        let envs = self.open_plain(&ack)?;
        if let Some(err) = envs.iter().find(|e| e.msg_type().ok() == Some(MsgType::ErrorMsg)) {
            return Err(Self::error_to_refusal(err));
        }
        sh.sessions.install(channel::Session::from_keys(*to, peer, keys, sh.rekey_messages, sh.rekey_seconds, sh.clock.now_ms()));
        Ok(())
    }

    /// Splits off the kind byte of a plain reply and returns the envelopes that pass admission.
    fn open_plain(&self, body: &[u8]) -> Result<Vec<Envelope>, NetError> {
        match body.split_first() {
            Some((&channel::KIND_PLAIN, rest)) => swarm::admit_responses(&self.shared, rest),
            _ => Err(NetError::BadFrame("unexpected sealed reply".into())),
        }
    }

    fn error_to_refusal(err: &Envelope) -> NetError {
        match ErrorMsg::from_ssz_bytes(err.payload.as_slice()) {
            Ok(m) => NetError::Refused(format!("peer error {}: {}", m.code, String::from_utf8_lossy(m.detail.as_slice()))),
            Err(e) => NetError::BadFrame(format!("{e:?}")),
        }
    }

    fn refusal_in(&self, envs: &[Envelope], fallback: &str) -> NetError {
        match envs.iter().find(|e| e.msg_type().ok() == Some(MsgType::ErrorMsg)) {
            Some(e) => Self::error_to_refusal(e),
            None => NetError::Refused(format!("secure channel: {fallback}")),
        }
    }

    async fn round_trip(&self, to: &Address, env: Envelope) -> Result<Vec<Envelope>, NetError> {
        let first = self.round_trip_once(to, env.clone()).await;
        match first {
            // No IP path worked: switch this peer to the relay (if one is registered and the message type is carried) and start a fresh channel there.
            Err(NetError::Unreachable(_) | NetError::Timeout | NetError::Closed) if route::can_fall_back(&self.shared, to, &env) => {
                route::switch_to_relay(&self.shared, to);
                self.round_trip_once(to, env).await
            }
            other => other,
        }
    }

    async fn round_trip_once(&self, to: &Address, env: Envelope) -> Result<Vec<Envelope>, NetError> {
        if let Some(peer) = route::peer_for(&self.shared, to).filter(|p| route::relay_id_of(p).is_some()) {
            let _ = peer;
            match env.msg_type() {
                Ok(t) if relay::carried(t) => {}
                _ => return Err(NetError::Refused("this message type is not carried over the relay".into())),
            }
        }
        let lock = self.serial_lock(to); // one request at a time per peer: the cipher counters count frames in order
        let _guard = lock.lock().await;
        let sh = &self.shared;
        for attempt in 0..2 {
            self.establish_locked(to).await?;
            let session = sh.sessions.get(to).ok_or(NetError::Closed)?;
            let body = session.seal_request(sh.clock.now_ms(), &encode_frame(&env));
            let reply = match self.exchange(session.peer_id, body).await {
                Ok(r) => r,
                Err(e) => {
                    sh.sessions.close(to); // a lost frame leaves the counters apart
                    return Err(e);
                }
            };
            match reply.first() {
                Some(&channel::KIND_PLAIN) => {
                    // The peer has no session with us (it restarted or dropped it): start over once.
                    sh.sessions.close(to);
                    if attempt == 0 {
                        continue;
                    }
                    return self.open_plain(&reply);
                }
                Some(_) => {
                    return match session.open_reply(sh.clock.now_ms(), &reply) {
                        Ok(plain) => swarm::admit_responses(sh, &plain),
                        Err(_) => {
                            sh.sessions.close(to);
                            Err(NetError::BadFrame("reply failed authentication; channel closed".into()))
                        }
                    };
                }
                None => return Err(NetError::BadFrame("empty reply".into())),
            }
        }
        Err(NetError::Closed)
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

    fn session_mac_key(&self, peer: &Address) -> Option<[u8; 32]> {
        self.shared.sessions.get(peer).map(|s| s.mac_key())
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

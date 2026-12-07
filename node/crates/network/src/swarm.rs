//! The libp2p swarm and the task that drives it.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use bitmesh_auth::{seal_envelope, KeyStore};
use bitmesh_contracts::{decode_frame, Address, Clock, ErrorCode, ErrorMsg, MsgType, NetError};
use futures::StreamExt;
use libp2p::swarm::behaviour::toggle::Toggle;
use libp2p::swarm::{NetworkBehaviour, SwarmEvent};
use libp2p::{gossipsub, identify, mdns, noise, request_response, tcp, yamux, Multiaddr, PeerId, StreamProtocol, Swarm, SwarmBuilder};
use ssz::Encode;
use tokio::sync::{mpsc, oneshot};

use crate::codec::{decode_envelopes, encode_envelopes, BytesCodec, MAX_WIRE_BYTES};
use crate::events::{NetConfig, NetEvent, ReplyHandle, Subscribers, Topic};
use crate::validate::PeerKeys;

pub const RR_PROTOCOL: &str = "/bitmesh/rr/1";

#[derive(NetworkBehaviour)]
pub(crate) struct Behaviour {
    pub gossipsub: gossipsub::Behaviour,
    pub rr: request_response::Behaviour<BytesCodec>,
    pub identify: identify::Behaviour,
    pub mdns: Toggle<mdns::tokio::Behaviour>,
}

pub(crate) enum Command {
    Dial(Multiaddr),
    AddAddress(PeerId, Multiaddr),
    Join(Topic),
    Leave(Topic),
    Publish(Topic, Vec<u8>),
    Request { peer: PeerId, bytes: Vec<u8>, tx: oneshot::Sender<Result<Vec<u8>, NetError>> },
    Respond { id: u64, bytes: Vec<u8> },
}

/// State shared between the public handle and the swarm task.
pub(crate) struct Shared {
    pub clock: Arc<dyn Clock>,
    pub ks: Arc<dyn KeyStore>,
    pub keys: PeerKeys,
    pub max_offset_ms: u64,
    pub request_timeout: Duration,
    pub subscribers: Subscribers,
    pub listen: Mutex<Vec<Multiaddr>>,
    pub peers: RwLock<HashMap<Address, PeerId>>,
    pub sent: AtomicU64,
    pub received: AtomicU64,
    pub dropped: AtomicU64,
}

impl Shared {
    pub fn emit(&self, event: NetEvent) {
        let mut subs = self.subscribers.lock().expect("subscribers lock");
        subs.retain(|tx| match tx.try_send(event.clone()) {
            Ok(()) => true,
            Err(mpsc::error::TrySendError::Full(_)) => true, // a slow consumer loses events, it is not removed
            Err(mpsc::error::TrySendError::Closed(_)) => false,
        });
    }

    fn error_reply(&self, code: ErrorCode, detail: &str) -> Vec<u8> {
        let msg = ErrorMsg { code: code.code(), detail: bitmesh_contracts::ByteList::new(detail.as_bytes().to_vec()).unwrap_or_else(|_| bitmesh_contracts::ByteList::empty()) };
        encode_envelopes(&[seal_envelope(self.ks.as_ref(), MsgType::ErrorMsg, self.clock.now_ms(), msg.as_ssz_bytes())])
    }
}

pub(crate) fn build(cfg: &NetConfig) -> Result<Swarm<Behaviour>, NetError> {
    let enable_mdns = cfg.enable_mdns;
    let request_timeout = cfg.request_timeout;
    let swarm = SwarmBuilder::with_new_identity()
        .with_tokio()
        .with_tcp(tcp::Config::default(), noise::Config::new, yamux::Config::default)
        .map_err(|e| NetError::Other(e.to_string()))?
        .with_quic()
        .with_behaviour(|key| {
            let peer_id = key.public().to_peer_id();
            let gossip_cfg = gossipsub::ConfigBuilder::default()
                .heartbeat_interval(Duration::from_millis(700))
                .validation_mode(gossipsub::ValidationMode::Strict)
                .max_transmit_size(MAX_WIRE_BYTES)
                .build()
                .map_err(|e| e.to_string())?;
            let gossipsub = gossipsub::Behaviour::new(gossipsub::MessageAuthenticity::Signed(key.clone()), gossip_cfg).map_err(|e| e.to_string())?;
            let rr = request_response::Behaviour::with_codec(
                BytesCodec,
                [(StreamProtocol::new(RR_PROTOCOL), request_response::ProtocolSupport::Full)],
                request_response::Config::default().with_request_timeout(request_timeout),
            );
            let identify = identify::Behaviour::new(identify::Config::new("/bitmesh/id/1".to_string(), key.public()));
            let mdns = if enable_mdns { Toggle::from(Some(mdns::tokio::Behaviour::new(mdns::Config::default(), peer_id)?)) } else { Toggle::from(None) };
            Ok::<_, Box<dyn std::error::Error + Send + Sync>>(Behaviour { gossipsub, rr, identify, mdns })
        })
        .map_err(|e| NetError::Other(e.to_string()))?
        .with_swarm_config(|c| c.with_idle_connection_timeout(Duration::from_secs(120)))
        .build();
    Ok(swarm)
}

fn is_tcp(addr: &Multiaddr) -> bool {
    addr.iter().any(|p| matches!(p, libp2p::multiaddr::Protocol::Tcp(_)))
}

pub(crate) async fn run(mut swarm: Swarm<Behaviour>, mut cmds: mpsc::UnboundedReceiver<Command>, cmd_tx: mpsc::UnboundedSender<Command>, shared: Arc<Shared>) {
    let mut topics: HashMap<gossipsub::TopicHash, Topic> = HashMap::new();
    let mut pending: HashMap<request_response::OutboundRequestId, oneshot::Sender<Result<Vec<u8>, NetError>>> = HashMap::new();
    let mut channels: HashMap<u64, request_response::ResponseChannel<Vec<u8>>> = HashMap::new();
    let mut next_id: u64 = 0;

    loop {
        tokio::select! {
            cmd = cmds.recv() => {
                let Some(cmd) = cmd else { return };
                match cmd {
                    Command::Dial(addr) => { let _ = swarm.dial(addr); }
                    Command::AddAddress(peer, addr) => { swarm.add_peer_address(peer, addr); }
                    Command::Join(topic) => {
                        let t = gossipsub::IdentTopic::new(topic.name());
                        topics.insert(t.hash(), topic);
                        let _ = swarm.behaviour_mut().gossipsub.subscribe(&t);
                    }
                    Command::Leave(topic) => {
                        let t = gossipsub::IdentTopic::new(topic.name());
                        topics.remove(&t.hash());
                        let _ = swarm.behaviour_mut().gossipsub.unsubscribe(&t);
                    }
                    Command::Publish(topic, bytes) => {
                        let n = bytes.len() as u64;
                        match swarm.behaviour_mut().gossipsub.publish(gossipsub::IdentTopic::new(topic.name()), bytes) {
                            Ok(_) => { shared.sent.fetch_add(n, Ordering::Relaxed); }
                            Err(e) => tracing::debug!("gossip publish failed: {e}"),
                        }
                    }
                    Command::Request { peer, bytes, tx } => {
                        shared.sent.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                        let id = swarm.behaviour_mut().rr.send_request(&peer, bytes);
                        pending.insert(id, tx);
                    }
                    Command::Respond { id, bytes } => {
                        if let Some(channel) = channels.remove(&id) {
                            shared.sent.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                            let _ = swarm.behaviour_mut().rr.send_response(channel, bytes);
                        }
                    }
                }
            }
            event = swarm.select_next_some() => match event {
                SwarmEvent::NewListenAddr { address, .. } => shared.listen.lock().expect("listen lock").push(address),
                SwarmEvent::ConnectionClosed { peer_id, num_established: 0, .. } => shared.emit(NetEvent::PeerLost { peer_id }),
                SwarmEvent::Behaviour(BehaviourEvent::Identify(identify::Event::Received { peer_id, info, .. })) => {
                    shared.emit(NetEvent::PeerDiscovered { peer_id, addrs: info.listen_addrs });
                }
                SwarmEvent::Behaviour(BehaviourEvent::Mdns(mdns::Event::Discovered(found))) => {
                    for (peer_id, addr) in found {
                        shared.emit(NetEvent::PeerDiscovered { peer_id, addrs: vec![addr.clone()] });
                        if is_tcp(&addr) { let _ = swarm.dial(addr); }
                    }
                }
                SwarmEvent::Behaviour(BehaviourEvent::Gossipsub(gossipsub::Event::Message { message, .. })) => {
                    shared.received.fetch_add(message.data.len() as u64, Ordering::Relaxed);
                    let Some(topic) = topics.get(&message.topic).cloned() else { continue };
                    match decode_frame(&message.data) {
                        Err(_) => { shared.dropped.fetch_add(1, Ordering::Relaxed); }
                        Ok(env) => match shared.keys.admit(&env, shared.clock.now_ms(), shared.max_offset_ms) {
                            Ok(()) => shared.emit(NetEvent::Gossip { topic, env }),
                            Err(reason) => { tracing::debug!("gossip envelope dropped: {reason:?}"); shared.dropped.fetch_add(1, Ordering::Relaxed); }
                        },
                    }
                }
                SwarmEvent::Behaviour(BehaviourEvent::Rr(request_response::Event::Message { message, .. })) => match message {
                    request_response::Message::Request { request, channel, .. } => {
                        shared.received.fetch_add(request.len() as u64, Ordering::Relaxed);
                        let admitted = decode_frame(&request)
                            .map_err(|_| (ErrorCode::Malformed, "bad frame"))
                            .and_then(|env| shared.keys.admit(&env, shared.clock.now_ms(), shared.max_offset_ms)
                                .map(|()| env)
                                .map_err(|r| match r {
                                    crate::validate::DropReason::Malformed | crate::validate::DropReason::StaleTime => (ErrorCode::Malformed, "rejected"),
                                    _ => (ErrorCode::Unauthorised, "rejected"),
                                }));
                        match admitted {
                            Err((code, detail)) => {
                                shared.dropped.fetch_add(1, Ordering::Relaxed);
                                let bytes = shared.error_reply(code, detail);
                                shared.sent.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                                let _ = swarm.behaviour_mut().rr.send_response(channel, bytes);
                            }
                            Ok(env) => {
                                let id = next_id;
                                next_id += 1;
                                channels.insert(id, channel);
                                let (reply, rx) = ReplyHandle::new();
                                let (from, timeout, tx) = (env.sender, shared.request_timeout, cmd_tx.clone());
                                tokio::spawn(async move {
                                    let envs = tokio::time::timeout(timeout, rx).await.ok().and_then(|r| r.ok()).unwrap_or_default();
                                    let _ = tx.send(Command::Respond { id, bytes: encode_envelopes(&envs) });
                                });
                                shared.emit(NetEvent::Request { from, env, reply });
                            }
                        }
                    }
                    request_response::Message::Response { request_id, response } => {
                        shared.received.fetch_add(response.len() as u64, Ordering::Relaxed);
                        if let Some(tx) = pending.remove(&request_id) { let _ = tx.send(Ok(response)); }
                    }
                },
                SwarmEvent::Behaviour(BehaviourEvent::Rr(request_response::Event::OutboundFailure { request_id, error, .. })) => {
                    if let Some(tx) = pending.remove(&request_id) {
                        let _ = tx.send(Err(match error {
                            request_response::OutboundFailure::Timeout => NetError::Timeout,
                            request_response::OutboundFailure::DialFailure => NetError::Unreachable("dial failed".into()),
                            request_response::OutboundFailure::ConnectionClosed => NetError::Closed,
                            other => NetError::Other(other.to_string()),
                        }));
                    }
                }
                _ => {}
            }
        }
    }
}

/// Decodes a response body into envelopes, keeping only those that pass admission.
pub(crate) fn admit_responses(shared: &Shared, bytes: &[u8]) -> Result<Vec<bitmesh_contracts::Envelope>, NetError> {
    let envs = decode_envelopes(bytes).map_err(NetError::BadFrame)?;
    let now = shared.clock.now_ms();
    Ok(envs
        .into_iter()
        .filter(|e| match shared.keys.admit(e, now, shared.max_offset_ms) {
            Ok(()) => true,
            Err(_) => {
                shared.dropped.fetch_add(1, Ordering::Relaxed);
                false
            }
        })
        .collect())
}

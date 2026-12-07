//! The libp2p swarm and the task that drives it.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex, RwLock};
use std::time::Duration;

use bitmesh_auth::channel::{derive_channel_keys, hello_transcript, Ephemeral};
use bitmesh_auth::{seal_envelope, verify, KeyStore};
use bitmesh_contracts::{decode_frame, Address, Clock, DeviceCertificate, Envelope, ErrorCode, ErrorMsg, Hash32, IssuerCertificate, MsgType, NetError, SessionHello};
use futures::StreamExt;
use libp2p::swarm::behaviour::toggle::Toggle;
use libp2p::swarm::{NetworkBehaviour, SwarmEvent};
use libp2p::{gossipsub, identify, mdns, noise, request_response, tcp, yamux, Multiaddr, PeerId, StreamProtocol, Swarm, SwarmBuilder};
use ssz::{Decode, Encode};
use tokio::sync::{mpsc, oneshot};

use crate::channel::{PendingResponder, Session, Sessions, KIND_PLAIN, KIND_SEALED, KIND_SEALED_REKEY};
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
    pub sessions: Sessions,
    pub device_cert: DeviceCertificate,
    pub issuer_cert: IssuerCertificate,
    pub rekey_messages: u64,
    pub rekey_seconds: u64,
    pub subscribers: Subscribers,
    pub listen: Mutex<Vec<Multiaddr>>,
    pub peers: RwLock<HashMap<Address, PeerId>>,
    /// Relay ids registered for peers (from directory entries `/bitmesh-relay/<id>`), and the peers currently reached through the relay.
    pub relay_routes: RwLock<HashMap<Address, u16>>,
    pub via_relay: RwLock<std::collections::HashSet<Address>>,
    pub relay: RwLock<Option<Arc<crate::relay::RelayTransport>>>,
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

    pub(crate) fn error_envelope(&self, code: ErrorCode, detail: &str) -> Envelope {
        let msg = ErrorMsg { code: code.code(), detail: bitmesh_contracts::ByteList::new(detail.as_bytes().to_vec()).unwrap_or_else(|_| bitmesh_contracts::ByteList::empty()) };
        seal_envelope(self.ks.as_ref(), MsgType::ErrorMsg, self.clock.now_ms(), msg.as_ssz_bytes())
    }

    /// A refusal sent without a session: kind byte 0 and a counted list holding one `ErrorMsg`.
    fn plain_error(&self, code: ErrorCode, detail: &str) -> Vec<u8> {
        plain_body(&[self.error_envelope(code, detail)])
    }
}

/// `0 ‖ counted envelope list`.
pub(crate) fn plain_body(envs: &[Envelope]) -> Vec<u8> {
    let mut out = vec![KIND_PLAIN];
    out.extend_from_slice(&encode_envelopes(envs));
    out
}

/// `0 ‖ one frame` (a plain request).
pub(crate) fn plain_body_single(env: &Envelope) -> Vec<u8> {
    let mut out = vec![KIND_PLAIN];
    out.extend_from_slice(&bitmesh_contracts::encode_frame(env));
    out
}

/// What the swarm task does with one inbound request.
pub(crate) enum Inbound {
    Reply(Vec<u8>),
    Deliver { from: Address, env: Envelope, session: Arc<Session> },
}

fn drop_with(shared: &Shared, reply: Vec<u8>) -> Inbound {
    shared.dropped.fetch_add(1, Ordering::Relaxed);
    Inbound::Reply(reply)
}

pub(crate) fn handle_request(shared: &Shared, peer: PeerId, body: &[u8]) -> Inbound {
    let now = shared.clock.now_ms();
    let Some((&kind, rest)) = body.split_first() else { return drop_with(shared, shared.plain_error(ErrorCode::Malformed, "empty")) };
    match kind {
        KIND_PLAIN => {
            let env = match decode_frame(rest).ok().filter(|e| e.msg_type().ok() == Some(MsgType::SessionHello)) {
                Some(env) => env,
                None => return drop_with(shared, shared.plain_error(ErrorCode::Unauthorised, "no channel")),
            };
            match shared.keys.admit(&env, now, shared.max_offset_ms) {
                Ok(()) => Inbound::Reply(handle_hello(shared, peer, &env)),
                Err(_) => drop_with(shared, shared.plain_error(ErrorCode::Unauthorised, "rejected")),
            }
        }
        KIND_SEALED | KIND_SEALED_REKEY => {
            let Some(session) = shared.sessions.for_peer_id(&peer) else { return drop_with(shared, shared.plain_error(ErrorCode::Unauthorised, "no channel")) };
            let plain = match session.open_request(now, body) {
                Ok(p) => p,
                Err(_) => {
                    // Tampered, replayed or out of order: the counters can no longer be trusted, so the session ends.
                    shared.sessions.close(&session.peer);
                    return drop_with(shared, shared.plain_error(ErrorCode::Unauthorised, "channel closed"));
                }
            };
            let sealed_error = |code, detail: &str| Inbound::Reply(session.seal_reply(now, &encode_envelopes(&[shared.error_envelope(code, detail)])));
            let Ok(env) = decode_frame(&plain) else {
                shared.dropped.fetch_add(1, Ordering::Relaxed);
                return sealed_error(ErrorCode::Malformed, "bad frame");
            };
            if env.sender != session.peer {
                shared.dropped.fetch_add(1, Ordering::Relaxed);
                return sealed_error(ErrorCode::Unauthorised, "sender is not the session peer");
            }
            match shared.keys.admit(&env, now, shared.max_offset_ms) {
                Ok(()) => Inbound::Deliver { from: env.sender, env, session },
                Err(r) => {
                    shared.dropped.fetch_add(1, Ordering::Relaxed);
                    let code = match r {
                        crate::validate::DropReason::Malformed | crate::validate::DropReason::StaleTime => ErrorCode::Malformed,
                        _ => ErrorCode::Unauthorised,
                    };
                    sealed_error(code, "rejected")
                }
            }
        }
        _ => drop_with(shared, shared.plain_error(ErrorCode::Malformed, "unknown kind")),
    }
}

/// Responder side of the three-message handshake (master 7.2). Hello 1 gets the responder's hello (with its signature);
/// hello 3 carries the initiator's signature and completes the session. Always answers plain.
fn handle_hello(shared: &Shared, peer: PeerId, env: &Envelope) -> Vec<u8> {
    let now = shared.clock.now_ms();
    let refuse = |detail: &str| shared.plain_error(ErrorCode::Unauthorised, detail);
    let Ok(hello) = SessionHello::from_ssz_bytes(env.payload.as_slice()) else { return refuse("bad hello") };
    let (initiator, me) = (env.sender, shared.ks.address());
    if let Some(p) = shared.sessions.take_pending(&initiator) {
        if p.initiator_eph == hello.ephemeral_x25519.0 {
            let transcript = hello_transcript(&p.initiator_eph, &p.responder_eph, &initiator, &me);
            if !verify(&hello.device_cert.signing_key, "hello", &transcript, &hello.transcript_signature) {
                return refuse("bad transcript signature");
            }
            let Ok(secret) = p.eph.agree(&p.initiator_eph) else { return refuse("bad key") };
            let keys = derive_channel_keys(secret, &transcript, false);
            shared.sessions.install(Session::from_keys(initiator, peer, keys, shared.rekey_messages, shared.rekey_seconds, now));
            if crate::route::relay_id_of(&peer).is_none() {
                shared.peers.write().expect("peers lock").insert(initiator, peer); // a relay peer has no libp2p address to dial
            }
            return plain_body(&[]);
        }
    }
    let eph = Ephemeral::new(&mut rand::rng());
    let mine = eph.public();
    let transcript = hello_transcript(&hello.ephemeral_x25519.0, &mine, &initiator, &me);
    let reply = SessionHello {
        ephemeral_x25519: Hash32(mine),
        device_cert: shared.device_cert.clone(),
        issuer_cert: shared.issuer_cert.clone(),
        transcript_signature: shared.ks.sign("hello", &transcript),
    };
    shared.sessions.set_pending(initiator, PendingResponder { initiator_eph: hello.ephemeral_x25519.0, eph, responder_eph: mine });
    plain_body(&[seal_envelope(shared.ks.as_ref(), MsgType::SessionHello, now, reply.as_ssz_bytes())])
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
                SwarmEvent::ConnectionClosed { peer_id, num_established: 0, .. } => {
                    shared.sessions.close_peer_id(&peer_id);
                    shared.emit(NetEvent::PeerLost { peer_id });
                }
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
                            // [P-16] a connection without a completed channel carries only discovery gossip
                            Ok(()) if matches!(topic, Topic::Control(_)) && shared.sessions.get(&env.sender).is_none() => {
                                shared.dropped.fetch_add(1, Ordering::Relaxed);
                            }
                            Ok(()) => shared.emit(NetEvent::Gossip { topic, env }),
                            Err(reason) => { tracing::debug!("gossip envelope dropped: {reason:?}"); shared.dropped.fetch_add(1, Ordering::Relaxed); }
                        },
                    }
                }
                SwarmEvent::Behaviour(BehaviourEvent::Rr(request_response::Event::Message { peer, message, .. })) => match message {
                    request_response::Message::Request { request, channel, .. } => {
                        shared.received.fetch_add(request.len() as u64, Ordering::Relaxed);
                        match handle_request(&shared, peer, &request) {
                            Inbound::Reply(bytes) => {
                                shared.sent.fetch_add(bytes.len() as u64, Ordering::Relaxed);
                                let _ = swarm.behaviour_mut().rr.send_response(channel, bytes);
                            }
                            Inbound::Deliver { from, env, session } => {
                                let id = next_id;
                                next_id += 1;
                                channels.insert(id, channel);
                                let (reply, rx) = ReplyHandle::new();
                                let (timeout, tx, sh) = (shared.request_timeout, cmd_tx.clone(), shared.clone());
                                tokio::spawn(async move {
                                    let envs = tokio::time::timeout(timeout, rx).await.ok().and_then(|r| r.ok()).unwrap_or_default();
                                    // Replies have their own counter stream (decision 0005) and one request per peer is outstanding, so they are sealed in order.
                                    let _ = tx.send(Command::Respond { id, bytes: session.seal_reply(sh.clock.now_ms(), &encode_envelopes(&envs)) });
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

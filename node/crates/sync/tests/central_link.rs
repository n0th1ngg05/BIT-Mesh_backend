//! Phase 4, task 2: central link and enrolment client, tested against an in-process stub of the central server.
use std::net::SocketAddr;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::ws::{Message, WebSocket, WebSocketUpgrade};
use axum::extract::State;
use axum::routing::get;
use axum::{Json, Router};
use bitmesh_auth::certs::TrustAnchor;
use bitmesh_auth::standins::{SoftwareKeyStore, TestIssuer};
use bitmesh_auth::{seal_envelope, KeyStore};
use bitmesh_contracts::{
    address_from_key, decode_frame, encode_frame, Attestation, BalanceCertRequest, BalanceCertResponse, ByteList, CentralLink,
    DeviceCertificate, EnrolRequest, EnrolResponse, ErrorMsg, Hash32, ManualClock, MsgType, NetError,
};
use bitmesh_sync::{enrol, refresh_balance, ChallengeSource, WsCentralLink};
use rand::rngs::StdRng;
use rand::SeedableRng;
use ssz::{Decode, Encode};

const NOW: u64 = 1_800_000_000_000;

struct StubState {
    issuer: TestIssuer,
    server_keys: SoftwareKeyStore,
    health_delay_ms: AtomicU64,
    health_ok: AtomicBool,
    refuse_enrol: AtomicBool,
    challenges: AtomicU64,
    last_enrol: std::sync::Mutex<Option<EnrolRequest>>,
    kill: tokio::sync::Notify,
}

struct Stub {
    addr: SocketAddr,
    state: Arc<StubState>,
    handle: tokio::task::JoinHandle<()>,
}

impl Stub {
    async fn start() -> Stub {
        Self::start_on("127.0.0.1:0".parse().unwrap(), None).await
    }

    async fn start_on(addr: SocketAddr, state: Option<Arc<StubState>>) -> Stub {
        let state = state.unwrap_or_else(|| {
            Arc::new(StubState {
                issuer: TestIssuer::from_secrets([7; 32], [8; 32]),
                server_keys: SoftwareKeyStore::from_secrets([9; 32], [10; 32]),
                health_delay_ms: AtomicU64::new(0),
                health_ok: AtomicBool::new(true),
                refuse_enrol: AtomicBool::new(false),
                challenges: AtomicU64::new(0),
                last_enrol: std::sync::Mutex::new(None),
                kill: tokio::sync::Notify::new(),
            })
        });
        let app = Router::new()
            .route("/health", get(health))
            .route("/enrol/challenge", get(challenge))
            .route("/ws", get(ws))
            .with_state(state.clone());
        let listener = tokio::net::TcpListener::bind(addr).await.unwrap();
        let addr = listener.local_addr().unwrap();
        let handle = tokio::spawn(async move {
            axum::serve(listener, app).await.unwrap();
        });
        Stub { addr, state, handle }
    }

    fn url(&self) -> String {
        format!("http://{}", self.addr)
    }

    fn anchor(&self) -> TrustAnchor {
        TrustAnchor { root_key: self.state.issuer.root_key() }
    }

    /// Stops the server and drops every open connection.
    async fn stop(self) -> (SocketAddr, Arc<StubState>) {
        self.handle.abort();
        let _ = self.handle.await;
        self.state.kill.notify_waiters();
        tokio::time::sleep(Duration::from_millis(100)).await;
        (self.addr, self.state)
    }
}

async fn health(State(s): State<Arc<StubState>>) -> Json<serde_json::Value> {
    tokio::time::sleep(Duration::from_millis(s.health_delay_ms.load(Ordering::SeqCst))).await;
    Json(serde_json::json!({"ok": s.health_ok.load(Ordering::SeqCst), "time_ms": NOW}))
}

async fn challenge(State(s): State<Arc<StubState>>) -> Json<serde_json::Value> {
    let n = s.challenges.fetch_add(1, Ordering::SeqCst) as u8 + 1;
    Json(serde_json::json!({"challenge": Hash32([n; 32]).to_hex(), "expires_ms": NOW + 300_000}))
}

async fn ws(ws: WebSocketUpgrade, State(s): State<Arc<StubState>>) -> axum::response::Response {
    ws.on_upgrade(move |socket| serve(socket, s))
}

fn reply(s: &StubState, msg_type: MsgType, payload: Vec<u8>) -> Message {
    Message::Binary(encode_frame(&seal_envelope(&s.server_keys, msg_type, NOW, payload)).into())
}

async fn serve(mut socket: WebSocket, s: Arc<StubState>) {
    loop {
        let msg = tokio::select! {
            m = socket.recv() => match m { Some(Ok(m)) => m, _ => return },
            _ = s.kill.notified() => return,
        };
        let Message::Binary(bytes) = msg else { continue };
        let out = match decode_frame(&bytes) {
            Err(_) => reply(&s, MsgType::ErrorMsg, ErrorMsg { code: 1, detail: ByteList::new(b"bad frame".to_vec()).unwrap() }.as_ssz_bytes()),
            Ok(env) => match env.msg_type().unwrap() {
                MsgType::EnrolRequest if !s.refuse_enrol.load(Ordering::SeqCst) => {
                    let req = EnrolRequest::from_ssz_bytes(env.payload.as_slice()).unwrap();
                    *s.last_enrol.lock().unwrap() = Some(req.clone());
                    reply(&s, MsgType::EnrolResponse, enrol_response(&s, &req).as_ssz_bytes())
                }
                MsgType::EnrolRequest => reply(&s, MsgType::ErrorMsg, ErrorMsg { code: 3, detail: ByteList::new(b"not_built".to_vec()).unwrap() }.as_ssz_bytes()),
                MsgType::BalanceCertRequest => {
                    let req = BalanceCertRequest::from_ssz_bytes(env.payload.as_slice()).unwrap();
                    let resp = BalanceCertResponse {
                        balance_cert: s.issuer.balance_cert(req.address, 250, 3, NOW, false, vec![]),
                        issuer_cert: s.issuer.issuer_cert(NOW - 1000, NOW + 30 * 86_400_000),
                    };
                    reply(&s, MsgType::BalanceCertResponse, resp.as_ssz_bytes())
                }
                _ => reply(&s, MsgType::ErrorMsg, ErrorMsg { code: 1, detail: ByteList::new(b"unsupported".to_vec()).unwrap() }.as_ssz_bytes()),
            },
        };
        if socket.send(out).await.is_err() {
            return;
        }
    }
}

fn enrol_response(s: &StubState, req: &EnrolRequest) -> EnrolResponse {
    let issuer_cert = s.issuer.issuer_cert(NOW - 1000, NOW + 30 * 86_400_000);
    let device = DeviceCertificate {
        address: address_from_key(&req.signing_key),
        signing_key: req.signing_key,
        encryption_key: req.encryption_key,
        attestation: req.attestation,
        issued_ms: NOW,
        expires_ms: NOW + 365 * 86_400_000,
        issuer_key_id: issuer_cert.key_id,
        signature: bitmesh_contracts::SignatureBytes([0; 64]),
    };
    EnrolResponse {
        device_cert: s.issuer.resign_device(device.clone()),
        issuer_cert,
        balance_cert: s.issuer.balance_cert(device.address, 0, 0, NOW, false, vec![]),
    }
}

fn node_keys(seed: u64) -> Arc<SoftwareKeyStore> {
    Arc::new(SoftwareKeyStore::generate(&mut StdRng::seed_from_u64(seed)))
}

#[tokio::test]
async fn health_reports_a_round_trip_time_and_fails_on_not_ok() {
    let stub = Stub::start().await;
    let link = WsCentralLink::new(&stub.url(), node_keys(1));
    let rtt = link.health().await.unwrap();
    assert!(rtt < 1000);
    stub.state.health_ok.store(false, Ordering::SeqCst);
    assert!(matches!(link.health().await, Err(NetError::Refused(_))));
}

#[tokio::test]
async fn health_times_out_after_two_seconds() {
    let stub = Stub::start().await;
    stub.state.health_delay_ms.store(5_000, Ordering::SeqCst);
    let link = WsCentralLink::new(&stub.url(), node_keys(1));
    let started = Instant::now();
    assert_eq!(link.health().await, Err(NetError::Timeout));
    let took = started.elapsed();
    assert!(took >= Duration::from_millis(1_900) && took < Duration::from_millis(3_500), "took {took:?}");
}

#[tokio::test]
async fn health_of_a_server_that_is_not_there_is_unreachable() {
    let stub = Stub::start().await;
    let url = stub.url();
    stub.stop().await;
    let link = WsCentralLink::new(&url, node_keys(1));
    assert!(matches!(link.health().await, Err(NetError::Unreachable(_))));
}

#[tokio::test]
async fn call_round_trips_one_frame_and_reuses_the_connection() {
    let stub = Stub::start().await;
    let ks = node_keys(2);
    let link = WsCentralLink::new(&stub.url(), ks.clone());
    for _ in 0..3 {
        let req = BalanceCertRequest { address: ks.address() };
        let env = seal_envelope(ks.as_ref(), MsgType::BalanceCertRequest, NOW, req.as_ssz_bytes());
        let reply = link.call(env).await.unwrap();
        assert_eq!(reply.msg_type().unwrap(), MsgType::BalanceCertResponse);
        let resp = BalanceCertResponse::from_ssz_bytes(reply.payload.as_slice()).unwrap();
        assert_eq!((resp.balance_cert.address, resp.balance_cert.balance), (ks.address(), 250));
    }
}

#[tokio::test]
async fn an_unsupported_message_comes_back_as_an_error_frame_not_an_error_value() {
    let stub = Stub::start().await;
    let ks = node_keys(2);
    let link = WsCentralLink::new(&stub.url(), ks.clone());
    let env = seal_envelope(ks.as_ref(), MsgType::Heartbeat, NOW, vec![0; 40]);
    let reply = link.call(env).await.unwrap();
    assert_eq!(reply.msg_type().unwrap(), MsgType::ErrorMsg);
}

#[tokio::test]
async fn calls_reconnect_after_the_server_restarts() {
    let stub = Stub::start().await;
    let ks = node_keys(3);
    let link = WsCentralLink::new(&stub.url(), ks.clone());
    let make = || seal_envelope(ks.as_ref(), MsgType::BalanceCertRequest, NOW, BalanceCertRequest { address: ks.address() }.as_ssz_bytes());
    link.call(make()).await.unwrap();
    let (addr, state) = stub.stop().await;
    assert!(link.call(make()).await.is_err(), "nothing is listening");
    let _again = Stub::start_on(addr, Some(state)).await;
    // the dead connection may cost one failed call; the next one must work
    let mut ok = link.call(make()).await.is_ok();
    if !ok {
        ok = link.call(make()).await.is_ok();
    }
    assert!(ok, "the link must reconnect by itself");
}

#[tokio::test]
async fn enrol_fetches_a_challenge_sends_the_request_and_verifies_the_certificates() {
    let stub = Stub::start().await;
    let ks = node_keys(4);
    let link = WsCentralLink::new(&stub.url(), ks.clone());
    let clock = ManualClock::new(NOW);
    let resp = enrol(&link, ks.as_ref(), &clock, Attestation::Simulated, vec![], &stub.anchor()).await.unwrap();
    assert_eq!(resp.device_cert.address, ks.address());
    assert_eq!(resp.device_cert.signing_key, ks.signing_key());
    assert_eq!(resp.balance_cert.balance, 0);
    assert_eq!(stub.state.challenges.load(Ordering::SeqCst), 1);
}

#[tokio::test]
async fn enrol_refuses_certificates_that_do_not_chain_to_the_trusted_root() {
    let stub = Stub::start().await;
    let ks = node_keys(5);
    let link = WsCentralLink::new(&stub.url(), ks.clone());
    let wrong = TrustAnchor { root_key: TestIssuer::from_secrets([1; 32], [2; 32]).root_key() };
    let clock = ManualClock::new(NOW);
    let err = enrol(&link, ks.as_ref(), &clock, Attestation::Simulated, vec![], &wrong).await.unwrap_err();
    assert!(matches!(err, NetError::Refused(_)), "{err:?}");
}

#[tokio::test]
async fn enrol_reports_an_error_message_from_central() {
    let stub = Stub::start().await;
    stub.state.refuse_enrol.store(true, Ordering::SeqCst);
    let ks = node_keys(6);
    let link = WsCentralLink::new(&stub.url(), ks.clone());
    let clock = ManualClock::new(NOW);
    match enrol(&link, ks.as_ref(), &clock, Attestation::Strongbox, vec![1], &stub.anchor()).await {
        Err(NetError::Refused(m)) => assert!(m.contains("not_built"), "{m}"),
        other => panic!("{other:?}"),
    }
}

#[tokio::test]
async fn refresh_balance_returns_a_verified_certificate_for_this_device() {
    let stub = Stub::start().await;
    let ks = node_keys(7);
    let link = WsCentralLink::new(&stub.url(), ks.clone());
    let clock = ManualClock::new(NOW);
    let enrolled = enrol(&link, ks.as_ref(), &clock, Attestation::Simulated, vec![], &stub.anchor()).await.unwrap();
    let resp = refresh_balance(&link, ks.as_ref(), &clock, &stub.anchor(), &enrolled.device_cert).await.unwrap();
    assert_eq!((resp.balance_cert.balance, resp.balance_cert.last_nonce), (250, 3));
}

#[tokio::test]
async fn challenge_source_returns_a_fresh_challenge_each_time() {
    let stub = Stub::start().await;
    let link = WsCentralLink::new(&stub.url(), node_keys(8));
    let a = link.challenge().await.unwrap();
    let b = link.challenge().await.unwrap();
    assert_ne!(a, b);
}

/// A key store whose keys were made for one enrolment: it carries the challenge they were bound to and the evidence.
struct Bound {
    inner: Arc<SoftwareKeyStore>,
    proof: bitmesh_auth::keys::EnrolmentProof,
}

impl KeyStore for Bound {
    fn address(&self) -> bitmesh_contracts::Address {
        self.inner.address()
    }
    fn signing_key(&self) -> bitmesh_contracts::PublicKeyBytes {
        self.inner.signing_key()
    }
    fn encryption_key(&self) -> bitmesh_contracts::PublicKeyBytes {
        self.inner.encryption_key()
    }
    fn attestation(&self) -> Attestation {
        Attestation::Strongbox
    }
    fn sign(&self, domain: &str, ssz: &[u8]) -> bitmesh_contracts::SignatureBytes {
        self.inner.sign(domain, ssz)
    }
    fn agree(&self, peer: &bitmesh_contracts::PublicKeyBytes) -> [u8; 32] {
        self.inner.agree(peer)
    }
    fn enrolment_proof(&self) -> Option<bitmesh_auth::keys::EnrolmentProof> {
        Some(self.proof.clone())
    }
}

#[tokio::test]
async fn enrol_uses_the_challenge_and_evidence_the_keys_were_made_for() {
    let stub = Stub::start().await;
    let inner = node_keys(11);
    let ks = Arc::new(Bound { inner, proof: bitmesh_auth::keys::EnrolmentProof { challenge: Hash32([0x5a; 32]), evidence: vec![9, 8, 7] } });
    let link = WsCentralLink::new(&stub.url(), ks.clone());
    let clock = ManualClock::new(NOW);
    // the stub accepts any request: what matters is what was sent
    enrol(&link, ks.as_ref(), &clock, Attestation::Simulated, vec![], &stub.anchor()).await.unwrap();
    let sent = stub.state.last_enrol.lock().unwrap().clone().unwrap();
    assert_eq!(sent.challenge, Hash32([0x5a; 32]), "the challenge the keys were bound to, not a new one");
    assert_eq!(stub.state.challenges.load(Ordering::SeqCst), 0, "no second challenge is fetched");
    assert_eq!(sent.attestation, Attestation::Strongbox.code(), "the level comes from the key store");
    assert_eq!(sent.evidence.as_slice(), &[9, 8, 7]);
}

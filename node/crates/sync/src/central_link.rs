use std::collections::HashSet;
use std::sync::Arc;
use std::time::{Duration, Instant};

use async_trait::async_trait;
use bitmesh_auth::certs::{verify_balance, verify_device, verify_issuer, TrustAnchor};
use bitmesh_auth::{seal_envelope, KeyStore};
use bitmesh_contracts::{
    decode_frame, encode_frame, Attestation, BalanceCertRequest, BalanceCertResponse, ByteList, CentralLink, Clock, DeviceCertificate,
    EnrolRequest, EnrolResponse, Envelope, ErrorMsg, Hash32, MsgType, NetError,
};
use futures_util::{SinkExt, StreamExt};
use ssz::{Decode, Encode};
use tokio::net::TcpStream;
use tokio_tungstenite::tungstenite::Message;
use tokio_tungstenite::{MaybeTlsStream, WebSocketStream};

type Ws = WebSocketStream<MaybeTlsStream<TcpStream>>;

/// `GET /health` must answer within this time (plan: 2 s).
pub const HEALTH_TIMEOUT: Duration = Duration::from_secs(2);
/// Default time for one WebSocket request or challenge fetch. The master has no setting for it (OPEN-053).
pub const DEFAULT_CALL_TIMEOUT: Duration = Duration::from_secs(10);

/// Where the one-time enrolment challenge comes from (`GET /enrol/challenge`).
#[async_trait]
pub trait ChallengeSource: Send + Sync {
    async fn challenge(&self) -> Result<Hash32, NetError>;
}

/// The real central link: HTTP for health and challenges, one persistent WebSocket for everything else.
/// Calls are sent one at a time. A failed connection is dropped and the next call opens a new one.
pub struct WsCentralLink {
    base_url: String,
    http: reqwest::Client,
    conn: tokio::sync::Mutex<Option<Ws>>,
    health_timeout: Duration,
    call_timeout: Duration,
    _ks: Arc<dyn KeyStore>,
}

impl WsCentralLink {
    pub fn new(base_url: &str, ks: Arc<dyn KeyStore>) -> Self {
        Self::with_timeouts(base_url, ks, HEALTH_TIMEOUT, DEFAULT_CALL_TIMEOUT)
    }

    pub fn with_timeouts(base_url: &str, ks: Arc<dyn KeyStore>, health_timeout: Duration, call_timeout: Duration) -> Self {
        WsCentralLink {
            base_url: base_url.trim_end_matches('/').to_string(),
            http: reqwest::Client::new(),
            conn: tokio::sync::Mutex::new(None),
            health_timeout,
            call_timeout,
            _ks: ks,
        }
    }

    fn ws_url(&self) -> String {
        let rest = self.base_url.strip_prefix("https://").map(|r| format!("wss://{r}")).or_else(|| self.base_url.strip_prefix("http://").map(|r| format!("ws://{r}")));
        format!("{}/ws", rest.unwrap_or_else(|| self.base_url.clone()))
    }

    async fn connect(&self) -> Result<Ws, NetError> {
        match tokio::time::timeout(self.call_timeout, tokio_tungstenite::connect_async(self.ws_url())).await {
            Err(_) => Err(NetError::Timeout),
            Ok(Err(e)) => Err(NetError::Unreachable(e.to_string())),
            Ok(Ok((ws, _))) => Ok(ws),
        }
    }
}

fn http_error(e: reqwest::Error) -> NetError {
    if e.is_timeout() {
        NetError::Timeout
    } else if e.is_connect() {
        NetError::Unreachable(e.to_string())
    } else {
        NetError::Other(e.to_string())
    }
}

async fn read_reply(ws: &mut Ws) -> Result<Envelope, NetError> {
    loop {
        match ws.next().await {
            None => return Err(NetError::Closed),
            Some(Err(e)) => return Err(NetError::Unreachable(e.to_string())),
            Some(Ok(Message::Binary(bytes))) => return decode_frame(&bytes).map_err(|e| NetError::BadFrame(e.to_string())),
            Some(Ok(Message::Close(_))) => return Err(NetError::Closed),
            Some(Ok(Message::Text(_))) => return Err(NetError::BadFrame("text frame from central".into())),
            Some(Ok(_)) => continue, // ping, pong
        }
    }
}

#[async_trait]
impl CentralLink for WsCentralLink {
    async fn health(&self) -> Result<u32, NetError> {
        let started = Instant::now();
        let resp = self.http.get(format!("{}/health", self.base_url)).timeout(self.health_timeout).send().await.map_err(http_error)?;
        if !resp.status().is_success() {
            return Err(NetError::Refused(format!("health answered {}", resp.status())));
        }
        let body: serde_json::Value = resp.json().await.map_err(http_error)?;
        if body.get("ok").and_then(|v| v.as_bool()) != Some(true) {
            return Err(NetError::Refused("central reports it is not ok".into()));
        }
        Ok(started.elapsed().as_millis().min(u32::MAX as u128) as u32)
    }

    async fn call(&self, env: Envelope) -> Result<Envelope, NetError> {
        let frame = encode_frame(&env);
        let mut guard = self.conn.lock().await;
        // A connection that fails while sending is replaced once; after the frame went out it is never resent
        // (central could have acted on it), the caller sees the error and the next call reconnects.
        for attempt in 0..2 {
            if guard.is_none() {
                *guard = Some(self.connect().await?);
            }
            let ws = guard.as_mut().expect("connected above");
            let sent = tokio::time::timeout(self.call_timeout, ws.send(Message::Binary(frame.clone().into()))).await;
            if !matches!(sent, Ok(Ok(()))) {
                *guard = None;
                if attempt == 0 {
                    continue;
                }
                return Err(NetError::Closed);
            }
            return match tokio::time::timeout(self.call_timeout, read_reply(ws)).await {
                Ok(Ok(reply)) => Ok(reply),
                Ok(Err(e)) => {
                    *guard = None;
                    Err(e)
                }
                Err(_) => {
                    *guard = None;
                    Err(NetError::Timeout)
                }
            };
        }
        Err(NetError::Closed)
    }
}

#[async_trait]
impl ChallengeSource for WsCentralLink {
    async fn challenge(&self) -> Result<Hash32, NetError> {
        let resp = self.http.get(format!("{}/enrol/challenge", self.base_url)).timeout(self.call_timeout).send().await.map_err(http_error)?;
        if !resp.status().is_success() {
            return Err(NetError::Refused(format!("challenge answered {}", resp.status())));
        }
        let body: serde_json::Value = resp.json().await.map_err(http_error)?;
        let text = body.get("challenge").and_then(|v| v.as_str()).ok_or_else(|| NetError::BadFrame("no challenge in the answer".into()))?;
        Hash32::from_hex(text).map_err(|e| NetError::BadFrame(e.to_string()))
    }
}

/// The payload of `reply` if it has type `want`; an `ErrorMsg` or any other type becomes `Refused`.
fn expect_payload(reply: &Envelope, want: MsgType) -> Result<Vec<u8>, NetError> {
    let got = reply.msg_type().map_err(|e| NetError::BadFrame(e.to_string()))?;
    if got == MsgType::ErrorMsg {
        let err = ErrorMsg::from_ssz_bytes(reply.payload.as_slice()).map_err(|e| NetError::BadFrame(format!("{e:?}")))?;
        return Err(NetError::Refused(format!("central error {}: {}", err.code, String::from_utf8_lossy(err.detail.as_slice()))));
    }
    if got != want {
        return Err(NetError::Refused(format!("expected {want:?}, central sent {got:?}")));
    }
    Ok(reply.payload.as_slice().to_vec())
}

fn cert_error(e: impl std::fmt::Display) -> NetError {
    NetError::Refused(format!("certificate check failed: {e}"))
}

/// Enrols this device: fetches a challenge, sends the signed `EnrolRequest` and checks everything central returns
/// against the trusted root: the issuer chain, the device certificate (it must be for this device's own keys) and the
/// balance certificate.
pub async fn enrol<L: CentralLink + ChallengeSource + ?Sized>(
    link: &L,
    ks: &dyn KeyStore,
    clock: &dyn Clock,
    attestation: Attestation,
    evidence: Vec<u8>,
    anchor: &TrustAnchor,
) -> Result<EnrolResponse, NetError> {
    // hardware keys were made for one challenge and carry their evidence: use those, never a new challenge
    let (challenge, attestation, evidence) = match ks.enrolment_proof() {
        Some(p) => (p.challenge, ks.attestation(), p.evidence),
        None => (link.challenge().await?, attestation, evidence),
    };
    let request = EnrolRequest {
        challenge,
        signing_key: ks.signing_key(),
        encryption_key: ks.encryption_key(),
        attestation: attestation.code(),
        evidence: ByteList::new(evidence).map_err(|e| NetError::BadFrame(e.to_string()))?,
    };
    let now = clock.now_ms();
    let reply = link.call(seal_envelope(ks, MsgType::EnrolRequest, now, request.as_ssz_bytes())).await?;
    let payload = expect_payload(&reply, MsgType::EnrolResponse)?;
    let resp = EnrolResponse::from_ssz_bytes(&payload).map_err(|e| NetError::BadFrame(format!("{e:?}")))?;
    // the certificates are checked at the time the reply arrived: central stamped them a moment after `now` above [OPEN-061]
    let now = clock.now_ms();

    verify_issuer(anchor, &resp.issuer_cert, now).map_err(cert_error)?;
    let dev = &resp.device_cert;
    if dev.address != ks.address() || dev.signing_key != ks.signing_key() || dev.encryption_key != ks.encryption_key() {
        return Err(NetError::Refused("device certificate is not for this device's keys".into()));
    }
    let revoked: HashSet<_> = resp.balance_cert.revoked.iter().copied().collect();
    verify_device(anchor, &resp.issuer_cert, dev, &revoked, now).map_err(cert_error)?;
    verify_balance(anchor, &resp.issuer_cert, &resp.balance_cert, dev).map_err(cert_error)?;
    Ok(resp)
}

/// Asks central for a fresh balance certificate for this device and verifies it.
pub async fn refresh_balance<L: CentralLink + ?Sized>(
    link: &L,
    ks: &dyn KeyStore,
    clock: &dyn Clock,
    anchor: &TrustAnchor,
    device: &DeviceCertificate,
) -> Result<BalanceCertResponse, NetError> {
    let now = clock.now_ms();
    let request = BalanceCertRequest { address: ks.address() };
    let reply = link.call(seal_envelope(ks, MsgType::BalanceCertRequest, now, request.as_ssz_bytes())).await?;
    let payload = expect_payload(&reply, MsgType::BalanceCertResponse)?;
    let resp = BalanceCertResponse::from_ssz_bytes(&payload).map_err(|e| NetError::BadFrame(format!("{e:?}")))?;
    let now = clock.now_ms(); // [OPEN-061] see `enrol`
    verify_issuer(anchor, &resp.issuer_cert, now).map_err(cert_error)?;
    verify_balance(anchor, &resp.issuer_cert, &resp.balance_cert, device).map_err(cert_error)?;
    Ok(resp)
}

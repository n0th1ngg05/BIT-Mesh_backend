//! bitmesh-ffi: UniFFI bindings for the Android app (phase 8, task 2). The platform provides keys, battery and a
//! telemetry listener as callback interfaces; this crate wraps them as the node's own traits and exposes one
//! `BitmeshNode` object. A callback that fails or panics never unwinds into the node: the failure is recorded as a
//! fault (readable from `status().fault`) and the adapter returns a value that can never pass verification.
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use bitmesh_app::mode::Mode;
use bitmesh_app::RelayTransport;
use bitmesh_app::platform::{self, BatteryInfo, NodeConfigInput, PlatformDeps, PlatformError, TelemetryEvent, TelemetrySink};
use bitmesh_auth::keys::EnrolmentProof;
use bitmesh_auth::KeyStore;
use bitmesh_contracts::{Address, Attestation, Hash32, PublicKeyBytes, SignatureBytes};

uniffi::setup_scaffolding!();

// ---------- errors ----------
#[derive(Debug, thiserror::Error, uniffi::Error)]
pub enum FfiError {
    #[error("{detail}")]
    Input { detail: String },
    #[error("{detail}")]
    Config { detail: String },
    #[error("{detail}")]
    Storage { detail: String },
    #[error("{detail}")]
    Network { detail: String },
    #[error("{detail}")]
    Runtime { detail: String },
    /// A platform callback failed or returned something unusable.
    #[error("{detail}")]
    Callback { detail: String },
}

impl From<uniffi::UnexpectedUniFFICallbackError> for FfiError {
    fn from(e: uniffi::UnexpectedUniFFICallbackError) -> Self {
        FfiError::Callback { detail: format!("unexpected error in a platform callback: {}", e.reason) }
    }
}

impl From<PlatformError> for FfiError {
    fn from(e: PlatformError) -> Self {
        let message = e.to_string();
        match e {
            PlatformError::Input(_) => FfiError::Input { detail: message },
            PlatformError::Config(_) => FfiError::Config { detail: message },
            PlatformError::Storage(_) => FfiError::Storage { detail: message },
            PlatformError::Network(_) => FfiError::Network { detail: message },
            PlatformError::Runtime(_) => FfiError::Runtime { detail: message },
        }
    }
}

fn input(message: impl Into<String>) -> FfiError {
    FfiError::Input { detail: message.into() }
}

// ---------- callback interfaces (implemented in Kotlin) ----------
#[uniffi::export(with_foreign)]
pub trait AndroidKeyStore: Send + Sync {
    /// 20 bytes.
    fn address(&self) -> Result<Vec<u8>, FfiError>;
    /// P-256 signing key, SEC1 compressed, 33 bytes.
    fn signing_key(&self) -> Result<Vec<u8>, FfiError>;
    /// P-256 key-agreement key, SEC1 compressed, 33 bytes.
    fn encryption_key(&self) -> Result<Vec<u8>, FfiError>;
    /// 0 simulated, 1 TEE, 2 StrongBox.
    fn attestation(&self) -> Result<u8, FfiError>;
    /// The 32-byte central challenge these keys were made for (phase 9), or empty when they were not made for an
    /// enrolment (software keys, or keys that are already enrolled).
    fn enrolment_challenge(&self) -> Result<Vec<u8>, FfiError>;
    /// The SSZ `AttestationEvidence` of those keys (see `attestation_evidence`); empty with an empty challenge.
    fn enrolment_evidence(&self) -> Result<Vec<u8>, FfiError>;
    /// ECDSA P-256 over SHA-256 of the signing bytes of `domain` and `ssz`; 64 bytes, low-S.
    fn sign(&self, domain: String, ssz: Vec<u8>) -> Result<Vec<u8>, FfiError>;
    /// ECDH with the encryption key; 32 bytes.
    fn agree(&self, peer: Vec<u8>) -> Result<Vec<u8>, FfiError>;
}

#[uniffi::export(with_foreign)]
pub trait AndroidBattery: Send + Sync {
    fn percent(&self) -> Result<u8, FfiError>;
}

/// Receives every telemetry event as JSON (the element format of master 11.3). Called on a runtime thread: return
/// quickly (queue the event and return).
#[uniffi::export(with_foreign)]
pub trait TelemetryListener: Send + Sync {
    fn on_event(&self, json: String) -> Result<(), FfiError>;
}

/// The phone's link to a LoRa relay (phase 10): writes SLIP bytes to the relay, over Bluetooth LE on Android. Called on a
/// runtime thread: queue the bytes and return. Bytes from the relay go to `RelayBridge::feed`.
#[uniffi::export(with_foreign)]
pub trait RelayLink: Send + Sync {
    fn write(&self, bytes: Vec<u8>) -> Result<(), FfiError>;
}

/// Counters of the relay link (they feed telemetry).
#[derive(Debug, Clone, uniffi::Record)]
pub struct RelayStatsRecord {
    pub bytes_sent: u64,
    pub bytes_received: u64,
    pub messages_sent: u64,
    pub messages_received: u64,
    pub send_failures: u64,
    pub acks: u64,
    pub bad_host_frames: u64,
}

/// The node's end of the relay link. Create it with the Bluetooth link, pass it to `BitmeshNode.start`, and give it every
/// byte the relay sends.
#[derive(uniffi::Object)]
pub struct RelayBridge {
    transport: Arc<RelayTransport>,
    faults: Faults,
}

#[uniffi::export]
impl RelayBridge {
    #[uniffi::constructor]
    pub fn new(link: Arc<dyn RelayLink>) -> Arc<Self> {
        let faults = Faults::default();
        let f = faults.clone();
        let transport = RelayTransport::external(move |bytes| match guarded(|| link.write(bytes)) {
            Ok(()) => Ok(()),
            Err(why) => {
                f.record("relay link", &why);
                Err(why)
            }
        });
        Arc::new(RelayBridge { transport, faults })
    }

    /// Bytes read from the relay (any number, any split).
    pub fn feed(&self, bytes: Vec<u8>) {
        self.transport.feed(&bytes);
    }

    pub fn stats(&self) -> RelayStatsRecord {
        let s = self.transport.stats();
        RelayStatsRecord {
            bytes_sent: s.bytes_sent,
            bytes_received: s.bytes_received,
            messages_sent: s.messages_sent,
            messages_received: s.messages_received,
            send_failures: s.send_failures,
            acks: s.acks,
            bad_host_frames: s.bad_host_frames,
        }
    }

    /// Failures of the Bluetooth write callback not yet taken.
    pub fn take_faults(&self) -> Option<String> {
        self.faults.take()
    }

    /// Ends the link (the Bluetooth connection was lost); requests waiting on it fail. (Not named `close`: that is the
    /// generated `AutoCloseable.close` of the Kotlin object.)
    pub fn end_link(&self) {
        self.transport.close();
    }
}

// ---------- faults ----------
/// Failures of platform callbacks since the last `take`.
#[derive(Clone, Default)]
pub struct Faults(Arc<Mutex<Vec<String>>>);

const MAX_FAULTS: usize = 20;

impl Faults {
    fn record(&self, what: &str, why: impl std::fmt::Display) {
        let mut v = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if v.len() < MAX_FAULTS {
            v.push(format!("{what}: {why}"));
        }
    }
    /// All recorded faults joined, and forgotten.
    pub fn take(&self) -> Option<String> {
        let mut v = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if v.is_empty() {
            None
        } else {
            Some(std::mem::take(&mut *v).join("; "))
        }
    }
    /// The same text without forgetting it.
    pub fn peek(&self) -> Option<String> {
        let v = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if v.is_empty() {
            None
        } else {
            Some(v.join("; "))
        }
    }
}

fn panic_text(p: Box<dyn std::any::Any + Send>) -> String {
    if let Some(s) = p.downcast_ref::<&str>() {
        format!("panicked: {s}")
    } else if let Some(s) = p.downcast_ref::<String>() {
        format!("panicked: {s}")
    } else {
        "panicked".to_string()
    }
}

/// Runs a callback; an error or a panic becomes `Err(text)`.
fn guarded<T>(f: impl FnOnce() -> Result<T, FfiError>) -> Result<T, String> {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(e.to_string()),
        Err(p) => Err(panic_text(p)),
    }
}

fn exact<const N: usize>(what: &str, v: Vec<u8>) -> Result<[u8; N], String> {
    let got = v.len();
    v.try_into().map_err(|_| format!("{what} must be {N} bytes, got {got}"))
}

// ---------- adapters ----------
pub struct KeyStoreAdapter {
    cb: Arc<dyn AndroidKeyStore>,
    faults: Faults,
    address: Address,
    signing: PublicKeyBytes,
    encryption: PublicKeyBytes,
    attestation: Attestation,
    proof: Option<EnrolmentProof>,
}

impl KeyStoreAdapter {
    /// Reads the identity once and checks its sizes; a store that cannot give a valid identity is refused here.
    pub fn new(cb: Arc<dyn AndroidKeyStore>, faults: Faults) -> Result<Self, FfiError> {
        let bad = |m: String| FfiError::Callback { detail: m };
        let address = guarded(|| cb.address()).and_then(|v| exact::<20>("address", v)).map_err(|m| bad(format!("address: {m}")))?;
        let signing = guarded(|| cb.signing_key()).and_then(|v| exact::<33>("signing_key", v)).map_err(|m| bad(format!("signing_key: {m}")))?;
        let encryption =
            guarded(|| cb.encryption_key()).and_then(|v| exact::<33>("encryption_key", v)).map_err(|m| bad(format!("encryption_key: {m}")))?;
        let code = guarded(|| cb.attestation()).map_err(|m| bad(format!("attestation: {m}")))?;
        let attestation = Attestation::try_from(code).map_err(|_| bad(format!("attestation must be 0, 1 or 2, got {code}")))?;
        let challenge = guarded(|| cb.enrolment_challenge()).map_err(|m| bad(format!("enrolment_challenge: {m}")))?;
        let proof = if challenge.is_empty() {
            None
        } else {
            let challenge = exact::<32>("enrolment challenge", challenge).map_err(|m| bad(m))?;
            let evidence = guarded(|| cb.enrolment_evidence()).map_err(|m| bad(format!("enrolment_evidence: {m}")))?;
            Some(EnrolmentProof { challenge: Hash32(challenge), evidence })
        };
        Ok(KeyStoreAdapter { cb, faults, address: Address(address), signing: PublicKeyBytes(signing), encryption: PublicKeyBytes(encryption), attestation, proof })
    }
}

impl KeyStore for KeyStoreAdapter {
    fn address(&self) -> Address {
        self.address
    }
    fn signing_key(&self) -> PublicKeyBytes {
        self.signing
    }
    fn encryption_key(&self) -> PublicKeyBytes {
        self.encryption
    }
    fn attestation(&self) -> Attestation {
        self.attestation
    }
    fn enrolment_proof(&self) -> Option<EnrolmentProof> {
        self.proof.clone()
    }
    fn sign(&self, domain: &str, ssz: &[u8]) -> SignatureBytes {
        match guarded(|| self.cb.sign(domain.to_string(), ssz.to_vec())).and_then(|v| exact::<64>("signature", v)) {
            Ok(sig) => SignatureBytes(sig),
            Err(why) => {
                self.faults.record("sign", why);
                SignatureBytes([0; 64]) // an all-zero signature never verifies
            }
        }
    }
    fn agree(&self, peer: &PublicKeyBytes) -> [u8; 32] {
        match guarded(|| self.cb.agree(peer.0.to_vec())).and_then(|v| exact::<32>("shared secret", v)) {
            Ok(k) => k,
            Err(why) => {
                self.faults.record("agree", why);
                // not a constant: a known secret would let anyone read the channel; random keys make the handshake fail
                let mut out = [0u8; 32];
                let mut rng = rand::rng();
                for chunk in out.chunks_mut(8) {
                    chunk.copy_from_slice(&rand::Rng::next_u64(&mut rng).to_le_bytes());
                }
                out
            }
        }
    }
}

pub struct BatteryAdapter {
    cb: Arc<dyn AndroidBattery>,
    faults: Faults,
}

impl BatteryAdapter {
    pub fn new(cb: Arc<dyn AndroidBattery>, faults: Faults) -> Self {
        BatteryAdapter { cb, faults }
    }
}

impl BatteryInfo for BatteryAdapter {
    fn percent(&self) -> u8 {
        match guarded(|| self.cb.percent()) {
            Ok(p) => p.min(100),
            Err(why) => {
                self.faults.record("battery", why);
                0 // unknown battery: the node is never chosen for a role that needs charge
            }
        }
    }
}

pub struct TelemetryAdapter {
    cb: Arc<dyn TelemetryListener>,
    faults: Faults,
}

impl TelemetryAdapter {
    pub fn new(cb: Arc<dyn TelemetryListener>, faults: Faults) -> Self {
        TelemetryAdapter { cb, faults }
    }
}

#[async_trait]
impl TelemetrySink for TelemetryAdapter {
    async fn emit(&self, event: TelemetryEvent) {
        match serde_json::to_string(&event) {
            Ok(json) => {
                if let Err(why) = guarded(|| self.cb.on_event(json)) {
                    self.faults.record("telemetry", why);
                }
            }
            Err(e) => self.faults.record("telemetry", e),
        }
    }
}

// ---------- records ----------
#[derive(Debug, Clone, uniffi::Record)]
pub struct ConfigFile {
    pub name: String,
    pub text: String,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct NodeConfig {
    /// `production` or `testbench`.
    pub mode: String,
    pub config_files: Vec<ConfigFile>,
    pub data_dir: String,
    pub central_url: String,
    pub dashboard_url: String,
    pub root_pub: Option<Vec<u8>>,
    pub listen_port: u16,
}

impl NodeConfig {
    pub fn into_input(self) -> Result<NodeConfigInput, FfiError> {
        let mode = match self.mode.as_str() {
            "production" => Mode::Production,
            "testbench" => Mode::Testbench,
            other => return Err(input(format!("mode must be exactly 'production' or 'testbench', got {other:?}"))),
        };
        Ok(NodeConfigInput {
            mode,
            config_dir_contents: self.config_files.into_iter().map(|f| (f.name, f.text)).collect(),
            data_dir: self.data_dir.into(),
            central_url: self.central_url,
            dashboard_url: self.dashboard_url,
            root_pub: self.root_pub,
            listen_port: self.listen_port,
        })
    }
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct TxOutcomeRecord {
    pub tx_id_hex: String,
    pub approved: bool,
    /// Reason code 0 to 12 (master 6.4); 0 when approved.
    pub reason: u8,
    pub seq: Option<u64>,
    /// Set when the transaction never reached a decision.
    pub detail: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct NodeStatusRecord {
    pub address_hex: String,
    pub mode: String,
    pub pool_locked: bool,
    pub pool_id_hex: Option<String>,
    pub roles: Vec<String>,
    pub primary_hex: Option<String>,
    pub validators: Vec<String>,
    pub balance: Option<u64>,
    pub next_seq: u64,
    pub pool_key_ready: bool,
    pub members: u64,
    pub reports_known: u64,
    /// The network the host last reported (`none`, `wifi`, `hotspot`, `wifi_direct`, `cellular`, `other`), if any.
    pub connectivity_kind: Option<String>,
    /// First 8 bytes of the SHA-256 of that network's SSID, hex, when the host gave one.
    pub connectivity_ssid_hash_hex: Option<String>,
    /// Failures of platform callbacks not yet taken with `take_faults`.
    pub fault: Option<String>,
}

#[derive(Debug, Clone, uniffi::Record)]
pub struct TxRecord {
    pub tx_id_hex: String,
    /// `sent` or `received`.
    pub direction: String,
    pub status: String,
    pub sender_hex: String,
    pub receiver_hex: String,
    pub amount: u64,
    pub created_ms: u64,
}

/// `0x` is optional.
pub fn parse_address(s: &str) -> Result<Address, FfiError> {
    let t = s.trim();
    let body = t.strip_prefix("0x").unwrap_or(t);
    Address::from_hex(&format!("0x{body}")).map_err(|e| input(format!("receiver must be an address of 20 bytes in hex: {e}")))
}

// ---------- the node object ----------
#[derive(uniffi::Object)]
pub struct BitmeshNode {
    inner: platform::NodeHandle,
    faults: Faults,
}

#[uniffi::export]
impl BitmeshNode {
    /// Blocks until the node is enrolled and running (or fails): call from a worker thread.
    #[uniffi::constructor]
    pub fn start(
        config: NodeConfig,
        keys: Arc<dyn AndroidKeyStore>,
        battery: Arc<dyn AndroidBattery>,
        telemetry: Arc<dyn TelemetryListener>,
        relay: Option<Arc<RelayBridge>>,
    ) -> Result<Arc<Self>, FfiError> {
        let input = config.into_input()?;
        let faults = Faults::default();
        let deps = PlatformDeps {
            keys: Arc::new(KeyStoreAdapter::new(keys, faults.clone())?),
            battery: Arc::new(BatteryAdapter::new(battery, faults.clone())),
            telemetry: Arc::new(TelemetryAdapter::new(telemetry, faults.clone())),
            relay: relay.map(|r| r.transport.clone()),
        };
        let inner = platform::start_node(input, deps)?;
        Ok(Arc::new(BitmeshNode { inner, faults }))
    }

    pub fn stop(&self) {
        self.inner.stop();
    }

    pub fn submit_tx(&self, receiver_hex: String, amount: u64) -> Result<TxOutcomeRecord, FfiError> {
        let receiver = parse_address(&receiver_hex)?;
        let o = self.inner.submit_tx(receiver, amount)?;
        Ok(TxOutcomeRecord { tx_id_hex: o.tx_id.to_hex(), approved: o.approved, reason: o.reason, seq: o.seq, detail: o.detail })
    }

    pub fn status(&self) -> Result<NodeStatusRecord, FfiError> {
        let s = self.inner.status()?;
        Ok(NodeStatusRecord {
            address_hex: s.address.to_hex(),
            mode: s.mode.to_string(),
            pool_locked: s.pool_locked,
            pool_id_hex: s.pool_id.map(|h| h.to_hex()),
            roles: s.roles.iter().map(|r| format!("{r:?}").to_lowercase()).collect(),
            primary_hex: s.primary.map(|a| a.to_hex()),
            validators: s.validators.iter().map(|a| a.to_hex()).collect(),
            balance: s.balance,
            next_seq: s.next_seq,
            pool_key_ready: s.pool_key_ready,
            members: s.members as u64,
            reports_known: s.reports_known as u64,
            connectivity_kind: self.inner.connectivity().map(|(c, _)| c.kind.as_str().to_string()),
            connectivity_ssid_hash_hex: self.inner.connectivity().and_then(|(c, _)| c.ssid_hash_hex()),
            fault: self.faults.peek(),
        })
    }

    /// Tells the node which network the phone is on now: `kind` is `none`, `wifi`, `hotspot`, `wifi_direct`, `cellular` or
    /// `other`; `ssid_hash` is empty or the first 8 bytes of the SHA-256 of the SSID.
    pub fn report_connectivity(&self, kind: String, ssid_hash: Vec<u8>) -> Result<(), FfiError> {
        Ok(self.inner.report_connectivity(&kind, &ssid_hash)?)
    }

    /// The node's own transactions, newest first.
    pub fn recent_txs(&self) -> Result<Vec<TxRecord>, FfiError> {
        Ok(self
            .inner
            .recent_txs()?
            .into_iter()
            .map(|m| TxRecord {
                tx_id_hex: m.tx_id.to_hex(),
                direction: match m.direction {
                    platform::TxDirection::Sent => "sent",
                    platform::TxDirection::Received => "received",
                }
                .to_string(),
                status: m.status,
                sender_hex: m.tx.body.sender.to_hex(),
                receiver_hex: m.tx.body.receiver.to_hex(),
                amount: m.tx.body.amount,
                created_ms: m.created_ms,
            })
            .collect())
    }

    /// Callback failures since the last call, and forgets them.
    pub fn take_faults(&self) -> Option<String> {
        self.faults.take()
    }
}

// ---------- helpers for the platform's own tests ----------
/// True only for a valid low-S signature by `public_key` (33 bytes) over `domain` and `ssz`; anything malformed is false.
#[uniffi::export]
pub fn verify_signature(public_key: Vec<u8>, domain: String, ssz: Vec<u8>, signature: Vec<u8>) -> bool {
    let (Ok(pk), Ok(sig)) = (exact::<33>("public_key", public_key), exact::<64>("signature", signature)) else {
        return false;
    };
    bitmesh_auth::verify(&PublicKeyBytes(pk), &domain, &ssz, &SignatureBytes(sig))
}

/// The address (20 bytes) of a signing key (33 bytes): the first 20 bytes of its SHA-256 [P-29].
#[uniffi::export]
pub fn address_from_signing_key(public_key: Vec<u8>) -> Result<Vec<u8>, FfiError> {
    let pk = exact::<33>("public_key", public_key).map_err(input)?;
    Ok(bitmesh_contracts::address_from_key(&PublicKeyBytes(pk)).0.to_vec())
}

/// The `EnrolRequest.evidence` bytes for attestation 1 or 2: the SSZ `AttestationEvidence` of the two DER chains
/// (signing key, encryption key; leaf first). At most 8 certificates per chain, each at most 4096 bytes.
#[uniffi::export]
pub fn attestation_evidence(sign_chain: Vec<Vec<u8>>, enc_chain: Vec<Vec<u8>>) -> Result<Vec<u8>, FfiError> {
    bitmesh_contracts::encode_attestation_evidence(sign_chain, enc_chain).map_err(input)
}

/// The 32-byte enrolment challenge from central, for hardware keys that must be made with it (phase 9). Blocking.
#[uniffi::export]
pub fn fetch_enrol_challenge(central_url: String) -> Result<Vec<u8>, FfiError> {
    Ok(platform::fetch_enrol_challenge(&central_url)?.to_vec())
}

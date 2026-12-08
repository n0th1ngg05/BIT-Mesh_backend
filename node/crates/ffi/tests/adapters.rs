//! Phase 8, task 2: the callback adapters and the record conversions of `bitmesh-ffi`, tested in Rust with fake
//! callbacks (no JVM): signing and agreement through a callback match the software key store, a failing callback
//! (error or panic) never unwinds into the node and is recorded as a fault, and bad data is refused.
use std::sync::{Arc, Mutex};

use bitmesh_app::platform::{BatteryInfo, EventBody, NodeMode, TelemetryEvent, TelemetrySink};
use bitmesh_auth::standins::SoftwareKeyStore;
use bitmesh_auth::{verify, KeyStore};
use bitmesh_contracts::{Attestation, PublicKeyBytes};
use bitmesh_ffi::*;
use rand::SeedableRng;

/// A fake of the Kotlin key store: wraps a software store and can be told to misbehave.
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    None,
    Panic,
    Error,
    ShortReply,
}

struct Fake {
    inner: SoftwareKeyStore,
    fault: Fault,
    attestation: u8,
    challenge: Vec<u8>,
    evidence: Vec<u8>,
}

impl Fake {
    fn new(fault: Fault) -> Arc<Fake> {
        let mut rng = rand::rngs::StdRng::seed_from_u64(11);
        Arc::new(Fake { inner: SoftwareKeyStore::generate(&mut rng), fault, attestation: 2, challenge: vec![], evidence: vec![] })
    }
    fn misbehave(&self) -> Result<(), FfiError> {
        match self.fault {
            Fault::Panic => panic!("the callback blew up"),
            Fault::Error => Err(FfiError::Callback { detail: "keystore locked".into() }),
            _ => Ok(()),
        }
    }
}

impl AndroidKeyStore for Fake {
    fn address(&self) -> Result<Vec<u8>, FfiError> {
        Ok(self.inner.address().0.to_vec())
    }
    fn signing_key(&self) -> Result<Vec<u8>, FfiError> {
        Ok(self.inner.signing_key().0.to_vec())
    }
    fn encryption_key(&self) -> Result<Vec<u8>, FfiError> {
        Ok(self.inner.encryption_key().0.to_vec())
    }
    fn attestation(&self) -> Result<u8, FfiError> {
        Ok(self.attestation)
    }
    fn enrolment_challenge(&self) -> Result<Vec<u8>, FfiError> {
        Ok(self.challenge.clone())
    }
    fn enrolment_evidence(&self) -> Result<Vec<u8>, FfiError> {
        Ok(self.evidence.clone())
    }
    fn sign(&self, domain: String, ssz: Vec<u8>) -> Result<Vec<u8>, FfiError> {
        self.misbehave()?;
        let sig = self.inner.sign(&domain, &ssz).0.to_vec();
        Ok(if self.fault == Fault::ShortReply { sig[..10].to_vec() } else { sig })
    }
    fn agree(&self, peer: Vec<u8>) -> Result<Vec<u8>, FfiError> {
        self.misbehave()?;
        let peer = PublicKeyBytes(peer.try_into().unwrap());
        Ok(self.inner.agree(&peer).to_vec())
    }
}

fn adapter(f: &Arc<Fake>, faults: &Faults) -> KeyStoreAdapter {
    KeyStoreAdapter::new(f.clone(), faults.clone()).expect("a well-behaved store is accepted")
}

#[test]
fn the_adapter_reports_the_callbacks_identity_and_signs_in_a_way_the_verifier_accepts() {
    let f = Fake::new(Fault::None);
    let faults = Faults::default();
    let a = adapter(&f, &faults);
    assert_eq!(a.address(), f.inner.address());
    assert_eq!(a.signing_key(), f.inner.signing_key());
    assert_eq!(a.encryption_key(), f.inner.encryption_key());
    assert_eq!(a.attestation(), Attestation::Strongbox);
    let sig = a.sign("tx", b"payload");
    assert!(verify(&a.signing_key(), "tx", b"payload", &sig));
    assert!(!verify(&a.signing_key(), "tx", b"other", &sig));
    assert!(faults.take().is_none());
}

#[test]
fn agreement_through_the_callback_equals_the_software_agreement() {
    let f = Fake::new(Fault::None);
    let faults = Faults::default();
    let a = adapter(&f, &faults);
    let mut rng = rand::rngs::StdRng::seed_from_u64(12);
    let peer = SoftwareKeyStore::generate(&mut rng);
    assert_eq!(a.agree(&peer.encryption_key()), f.inner.agree(&peer.encryption_key()));
    assert_eq!(a.agree(&peer.encryption_key()), peer.agree(&f.inner.encryption_key()));
}

#[test]
fn a_panicking_callback_becomes_a_fault_and_an_unusable_signature_not_a_crash() {
    let f = Fake::new(Fault::Panic);
    let faults = Faults::default();
    let a = adapter(&f, &faults);
    let sig = a.sign("tx", b"payload");
    assert!(!verify(&a.signing_key(), "tx", b"payload", &sig), "a failed signature must never verify");
    let fault = faults.take().expect("the panic is recorded");
    assert!(fault.contains("sign") && fault.contains("blew up"), "{fault}");
    // a failed agreement must not give a constant (guessable) secret: it is random, so the handshake just fails
    let peer = f.inner.encryption_key();
    let k1 = a.agree(&peer);
    let k2 = a.agree(&peer);
    assert!(k1 != [0u8; 32] && k1 != f.inner.agree(&peer) && k1 != k2);
    assert!(faults.take().unwrap().contains("agree"));
}

#[test]
fn a_callback_error_and_a_reply_of_the_wrong_length_are_faults_too() {
    for (fault, word) in [(Fault::Error, "keystore locked"), (Fault::ShortReply, "64")] {
        let f = Fake::new(fault);
        let faults = Faults::default();
        let a = adapter(&f, &faults);
        let sig = a.sign("tx", b"x");
        assert!(!verify(&a.signing_key(), "tx", b"x", &sig));
        let text = faults.take().expect("recorded");
        assert!(text.contains(word), "{text}");
    }
}

#[test]
fn identity_of_the_wrong_size_or_an_unknown_attestation_is_refused_at_construction() {
    struct Bad(&'static str);
    impl AndroidKeyStore for Bad {
        fn address(&self) -> Result<Vec<u8>, FfiError> {
            Ok(vec![0; if self.0 == "address" { 19 } else { 20 }])
        }
        fn signing_key(&self) -> Result<Vec<u8>, FfiError> {
            Ok(vec![2; if self.0 == "signing_key" { 32 } else { 33 }])
        }
        fn encryption_key(&self) -> Result<Vec<u8>, FfiError> {
            Ok(vec![2; if self.0 == "encryption_key" { 65 } else { 33 }])
        }
        fn attestation(&self) -> Result<u8, FfiError> {
            Ok(if self.0 == "attestation" { 7 } else { 1 })
        }
        fn enrolment_challenge(&self) -> Result<Vec<u8>, FfiError> {
            Ok(vec![])
        }
        fn enrolment_evidence(&self) -> Result<Vec<u8>, FfiError> {
            Ok(vec![])
        }
        fn sign(&self, _: String, _: Vec<u8>) -> Result<Vec<u8>, FfiError> {
            Ok(vec![0; 64])
        }
        fn agree(&self, _: Vec<u8>) -> Result<Vec<u8>, FfiError> {
            Ok(vec![0; 32])
        }
    }
    for field in ["address", "signing_key", "encryption_key", "attestation"] {
        let err = KeyStoreAdapter::new(Arc::new(Bad(field)), Faults::default()).err().expect("refused");
        assert!(err.to_string().contains(field), "{field}: {err}");
    }
    assert!(KeyStoreAdapter::new(Arc::new(Bad("none")), Faults::default()).is_ok());
}

// ---------- battery ----------
struct Level(u8, bool);
impl AndroidBattery for Level {
    fn percent(&self) -> Result<u8, FfiError> {
        if self.1 {
            panic!("no battery service");
        }
        Ok(self.0)
    }
}

#[test]
fn the_battery_adapter_clamps_and_falls_back_to_zero_with_a_fault() {
    let faults = Faults::default();
    assert_eq!(BatteryAdapter::new(Arc::new(Level(64, false)), faults.clone()).percent(), 64);
    assert_eq!(BatteryAdapter::new(Arc::new(Level(250, false)), faults.clone()).percent(), 100);
    assert!(faults.take().is_none());
    assert_eq!(BatteryAdapter::new(Arc::new(Level(0, true)), faults.clone()).percent(), 0);
    assert!(faults.take().unwrap().contains("battery"));
}

// ---------- telemetry ----------
struct Collect(Mutex<Vec<String>>, bool);
impl TelemetryListener for Collect {
    fn on_event(&self, json: String) -> Result<(), FfiError> {
        if self.1 {
            panic!("listener gone");
        }
        self.0.lock().unwrap().push(json);
        Ok(())
    }
}

fn event() -> TelemetryEvent {
    TelemetryEvent {
        node: "0xab".into(),
        time_ms: 5,
        mode: NodeMode::Central,
        roles: vec![],
        pool_id: None,
        central_reachable: true,
        peers: 0,
        battery_pct: 80,
        bytes_sent: 1,
        bytes_received: 2,
        event: EventBody::Heartbeat,
    }
}

#[tokio::test]
async fn telemetry_reaches_the_listener_as_json_and_a_failing_listener_is_only_a_fault() {
    let ok = Arc::new(Collect(Mutex::new(vec![]), false));
    let faults = Faults::default();
    let sink = TelemetryAdapter::new(ok.clone(), faults.clone());
    sink.emit(event()).await;
    let got = ok.0.lock().unwrap().clone();
    assert_eq!(got.len(), 1);
    let v: serde_json::Value = serde_json::from_str(&got[0]).unwrap();
    assert_eq!(v["node"], "0xab");
    assert_eq!(v["event"]["kind"], "heartbeat");
    let bad = TelemetryAdapter::new(Arc::new(Collect(Mutex::new(vec![]), true)), faults.clone());
    bad.emit(event()).await;
    assert!(faults.take().unwrap().contains("telemetry"));
}

// ---------- records ----------
#[test]
fn the_config_record_converts_and_names_a_bad_mode_or_address() {
    let cfg = NodeConfig {
        mode: "testbench".into(),
        config_files: vec![ConfigFile { name: "baseline.toml".into(), text: "x".into() }],
        data_dir: "/tmp/x".into(),
        central_url: "http://10.0.2.2:8100".into(),
        dashboard_url: "http://10.0.2.2:8200".into(),
        root_pub: None,
        listen_port: 9100,
    };
    let input = cfg.clone().into_input().unwrap();
    assert_eq!(input.listen_port, 9100);
    assert_eq!(input.config_dir_contents, vec![("baseline.toml".to_string(), "x".to_string())]);
    let mut bad = cfg.clone();
    bad.mode = "Production ".into();
    assert!(bad.into_input().unwrap_err().to_string().contains("mode"));
    assert!(parse_address("0x1234").unwrap_err().to_string().contains("receiver"));
    assert!(parse_address(&format!("0x{}", "ab".repeat(20))).is_ok());
    assert!(parse_address(&"ab".repeat(20)).is_ok(), "the 0x prefix is optional");
}

#[test]
fn starting_with_bad_input_or_no_central_is_an_error_not_a_crash() {
    let f = Fake::new(Fault::None);
    let d = tempfile::tempdir().unwrap();
    let files: Vec<ConfigFile> = ["baseline.toml", "working.toml"]
        .iter()
        .map(|n| ConfigFile { name: n.to_string(), text: std::fs::read_to_string(std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../config").join(n)).unwrap() })
        .collect();
    let cfg = |url: &str| NodeConfig {
        mode: "testbench".into(),
        config_files: files.clone(),
        data_dir: d.path().to_string_lossy().into(),
        central_url: url.into(),
        dashboard_url: "http://127.0.0.1:2".into(),
        root_pub: Some(vec![2; 33]),
        listen_port: 0,
    };
    let listener = Arc::new(Collect(Mutex::new(vec![]), false));
    let start = |c: NodeConfig| BitmeshNode::start(c, f.clone(), Arc::new(Level(50, false)), listener.clone(), None);
    assert!(matches!(start(cfg("central")), Err(FfiError::Input { .. })));
    assert!(matches!(start(cfg("http://127.0.0.1:1")), Err(FfiError::Runtime { .. })));
}

// ---------- helpers the Android tests call through the bindings ----------
#[test]
fn the_exported_verifier_accepts_good_signatures_and_refuses_anything_else() {
    let f = Fake::new(Fault::None);
    let sig = f.inner.sign("tx", b"abc").0.to_vec();
    let pk = f.inner.signing_key().0.to_vec();
    assert!(verify_signature(pk.clone(), "tx".into(), b"abc".to_vec(), sig.clone()));
    assert!(!verify_signature(pk.clone(), "tx".into(), b"abd".to_vec(), sig.clone()));
    assert!(!verify_signature(pk.clone(), "tx".into(), b"abc".to_vec(), sig[..63].to_vec()), "wrong length");
    assert!(!verify_signature(pk[..32].to_vec(), "tx".into(), b"abc".to_vec(), sig), "wrong key length");
}

#[test]
fn the_exported_address_derivation_matches_the_key_store() {
    let f = Fake::new(Fault::None);
    let addr = address_from_signing_key(f.inner.signing_key().0.to_vec()).unwrap();
    assert_eq!(addr, f.inner.address().0.to_vec());
    assert!(address_from_signing_key(vec![1; 32]).unwrap_err().to_string().contains("33"));
}


fn bound(challenge: Vec<u8>, evidence: Vec<u8>) -> Arc<Fake> {
    let mut rng = rand::rngs::StdRng::seed_from_u64(12);
    Arc::new(Fake { inner: SoftwareKeyStore::generate(&mut rng), fault: Fault::None, attestation: 2, challenge, evidence })
}

#[test]
fn keys_made_for_an_enrolment_expose_their_challenge_and_evidence() {
    let a = KeyStoreAdapter::new(bound(vec![7; 32], vec![1, 2, 3]), Faults::default()).unwrap();
    let p = a.enrolment_proof().expect("a proof");
    assert_eq!((p.challenge.0, p.evidence), ([7u8; 32], vec![1, 2, 3]));
    let none = KeyStoreAdapter::new(bound(vec![], vec![]), Faults::default()).unwrap();
    assert!(none.enrolment_proof().is_none(), "software or already enrolled keys carry no proof");
}

#[test]
fn a_challenge_that_is_not_32_bytes_is_refused_at_start() {
    assert!(KeyStoreAdapter::new(bound(vec![7; 31], vec![1]), Faults::default()).is_err());
}

#[test]
fn attestation_evidence_is_the_ssz_of_the_two_chains() {
    let bytes = attestation_evidence(vec![vec![1, 2], vec![3]], vec![vec![4, 5, 6]]).unwrap();
    let (sign, enc) = bitmesh_contracts::decode_attestation_evidence(&bytes).unwrap();
    assert_eq!(sign, vec![vec![1, 2], vec![3]]);
    assert_eq!(enc, vec![vec![4, 5, 6]]);
    assert!(attestation_evidence(vec![vec![0; 5000]], vec![]).is_err(), "a certificate over 4096 bytes is refused");
    assert!(attestation_evidence(vec![vec![1]; 9], vec![]).is_err(), "more than 8 certificates is refused");
}

// ---------- phase 10: the relay bridge ----------
struct Pipe(Mutex<Vec<Vec<u8>>>);
impl RelayLink for Pipe {
    fn write(&self, bytes: Vec<u8>) -> Result<(), FfiError> {
        self.0.lock().unwrap().push(bytes);
        Ok(())
    }
}

/// SLIP end byte and a Status host frame (kind 2, relay 0, type byte) the way the relay sends it.
fn status_frame(t: u8) -> Vec<u8> {
    vec![0xC0, 2, 0, 0, t, 0, 0, 0, 1, 0xC0]
}

#[test]
fn the_relay_bridge_counts_what_the_relay_reports_and_ignores_noise() {
    let bridge = RelayBridge::new(Arc::new(Pipe(Mutex::new(vec![]))));
    assert_eq!(bridge.stats().acks, 0);
    bridge.feed(status_frame(3)); // acknowledged
    bridge.feed(status_frame(4)); // failed
    bridge.feed(vec![0xC0, 9, 0xC0]); // a host frame too short to mean anything
    let s = bridge.stats();
    assert_eq!((s.acks, s.send_failures, s.bad_host_frames), (1, 1, 1));
    assert_eq!(bridge.take_faults(), None);
    bridge.end_link(); // ending twice or feeding afterwards must not panic
    bridge.end_link();
    bridge.feed(status_frame(3));
}

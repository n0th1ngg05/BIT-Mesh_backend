//! Certificates issued by the Python central server (`contracts/test-vectors/central-certs.json`) verify in Rust
//! with the same results (phase 3, task 2).
use std::collections::HashSet;
use std::path::Path;

use bitmesh_auth::certs::{verify_balance, verify_device, verify_issuer, TrustAnchor};
use bitmesh_contracts::{Address, BalanceCertificate, DeviceCertificate, IssuerCertificate, PublicKeyBytes};
use serde_json::Value;
use ssz::Decode;

fn unhex(s: &str) -> Vec<u8> {
    let s = s.strip_prefix("0x").unwrap_or(s);
    (0..s.len()).step_by(2).map(|i| u8::from_str_radix(&s[i..i + 2], 16).unwrap()).collect()
}

#[test]
fn certificates_from_the_python_central_server_verify_in_rust() {
    let path = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../../contracts/test-vectors/central-certs.json");
    let doc: Value = serde_json::from_str(&std::fs::read_to_string(path).expect("run tools/gen_central_certs.py")).unwrap();
    let cases = doc["cases"].as_array().unwrap();
    assert!(cases.len() >= 6);
    for c in cases {
        let name = c["name"].as_str().unwrap();
        let mut key = [0u8; 33];
        key.copy_from_slice(&unhex(c["root_key"].as_str().unwrap()));
        let anchor = TrustAnchor { root_key: PublicKeyBytes(key) };
        let issuer = IssuerCertificate::from_ssz_bytes(&unhex(c["issuer_cert_ssz"].as_str().unwrap())).unwrap();
        let device = DeviceCertificate::from_ssz_bytes(&unhex(c["device_cert_ssz"].as_str().unwrap())).unwrap();
        let now = c["now_ms"].as_u64().unwrap();
        let result = match c["fn"].as_str().unwrap() {
            "verify_issuer" => verify_issuer(&anchor, &issuer, now),
            "verify_device" => {
                let revoked: HashSet<Address> = c["revoked"].as_array().unwrap().iter()
                    .map(|a| { let mut b = [0u8; 20]; b.copy_from_slice(&unhex(a.as_str().unwrap())); Address(b) }).collect();
                verify_device(&anchor, &issuer, &device, &revoked, now)
            }
            _ => {
                let bal = BalanceCertificate::from_ssz_bytes(&unhex(c["balance_cert_ssz"].as_str().unwrap())).unwrap();
                verify_balance(&anchor, &issuer, &bal, &device)
            }
        };
        let got = match result { Ok(()) => "ok".to_string(), Err(e) => format!("{e:?}") };
        assert_eq!(got, c["expect"].as_str().unwrap(), "case {name}");
    }
}

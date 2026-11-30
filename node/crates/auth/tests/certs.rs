//! Phase 2, task 2: certificate verification.
use std::collections::HashSet;

use bitmesh_auth::certs::{verify_balance, verify_device, verify_issuer, CertError, TrustAnchor};
use bitmesh_auth::standins::{SoftwareKeyStore, TestIssuer};
use bitmesh_auth::KeyStore;
use bitmesh_contracts::{Address, DeviceCertificate, IssuerCertificate};
use rand::rngs::StdRng;
use rand::SeedableRng;

const DAY: u64 = 86_400_000;
const T0: u64 = 1_700_000_000_000;

struct World {
    issuer: TestIssuer,
    anchor: TrustAnchor,
    icert: IssuerCertificate,
    device: SoftwareKeyStore,
    dcert: DeviceCertificate,
}

fn world() -> World {
    let mut rng = StdRng::seed_from_u64(42);
    let issuer = TestIssuer::new(&mut rng);
    let anchor = TrustAnchor { root_key: issuer.root_key() };
    let icert = issuer.issuer_cert(T0, T0 + 30 * DAY);
    let device = SoftwareKeyStore::generate(&mut rng);
    let dcert = issuer.device_cert(&device, T0 + DAY, T0 + 365 * DAY);
    World { issuer, anchor, icert, device, dcert }
}

#[test]
fn valid_chain_passes() {
    let w = world();
    let now = T0 + 2 * DAY;
    assert_eq!(verify_issuer(&w.anchor, &w.icert, now), Ok(()));
    assert_eq!(verify_device(&w.anchor, &w.icert, &w.dcert, &HashSet::new(), now), Ok(()));
    let bcert = w.issuer.balance_cert(w.device.address(), 1000, 3, T0 + 2 * DAY, false, vec![]);
    assert_eq!(verify_balance(&w.anchor, &w.icert, &bcert, &w.dcert), Ok(()));
}

#[test]
fn issuer_window_edges_are_inclusive() {
    let w = world();
    assert_eq!(verify_issuer(&w.anchor, &w.icert, T0), Ok(()));
    assert_eq!(verify_issuer(&w.anchor, &w.icert, T0 + 30 * DAY), Ok(()));
    assert_eq!(verify_issuer(&w.anchor, &w.icert, T0 - 1), Err(CertError::NotYetValid));
    assert_eq!(verify_issuer(&w.anchor, &w.icert, T0 + 30 * DAY + 1), Err(CertError::Expired));
}

#[test]
fn issuer_cert_not_signed_by_root_is_bad_signature() {
    let w = world();
    let other_root = TrustAnchor { root_key: TestIssuer::new(&mut StdRng::seed_from_u64(7)).root_key() };
    assert_eq!(verify_issuer(&other_root, &w.icert, T0 + DAY), Err(CertError::BadSignature));
    let mut tampered = w.icert.clone();
    tampered.valid_until_ms += 1;
    assert_eq!(verify_issuer(&w.anchor, &tampered, T0 + DAY), Err(CertError::BadSignature));
}

#[test]
fn device_cert_errors() {
    let w = world();
    let now = T0 + 2 * DAY;
    let none = HashSet::new();
    // BadSignature: any field changed
    let mut bad = w.dcert.clone();
    bad.expires_ms += 1;
    assert_eq!(verify_device(&w.anchor, &w.icert, &bad, &none, now), Err(CertError::BadSignature));
    // Expired / NotYetValid
    assert_eq!(verify_device(&w.anchor, &w.icert, &w.dcert, &none, T0 + 365 * DAY + 1), Err(CertError::Expired));
    assert_eq!(verify_device(&w.anchor, &w.icert, &w.dcert, &none, T0 + DAY - 1), Err(CertError::NotYetValid));
    // Revoked
    let revoked: HashSet<Address> = [w.dcert.address].into_iter().collect();
    assert_eq!(verify_device(&w.anchor, &w.icert, &w.dcert, &revoked, now), Err(CertError::Revoked));
    // WrongIssuer: certificate signed under a different issuer key id
    let other_issuer = TestIssuer::new(&mut StdRng::seed_from_u64(9));
    let other_icert = other_issuer.issuer_cert(T0, T0 + 30 * DAY);
    assert_eq!(verify_device(&w.anchor, &other_icert, &w.dcert, &none, now), Err(CertError::BadSignature),
        "an issuer cert not signed by our root fails before the issuer id is compared");
    let second_issuer_cert = w.issuer.issuer_cert(T0, T0 + 30 * DAY); // same key, so same key id
    assert_eq!(verify_device(&w.anchor, &second_issuer_cert, &w.dcert, &none, now), Ok(()));
    let mut wrong_id = w.dcert.clone();
    wrong_id.issuer_key_id.0[0] ^= 1; // would also break the signature, so re-sign through a helper
    let resigned = w.issuer.resign_device(wrong_id);
    assert_eq!(verify_device(&w.anchor, &w.icert, &resigned, &none, now), Err(CertError::WrongIssuer));
    // AddressMismatch: address field not derived from the signing key
    let mut wrong_addr = w.dcert.clone();
    wrong_addr.address.0[0] ^= 1;
    let resigned = w.issuer.resign_device(wrong_addr);
    assert_eq!(verify_device(&w.anchor, &w.icert, &resigned, &none, now), Err(CertError::AddressMismatch));
}

#[test]
fn device_cert_outlives_issuer_cert_window() {
    // Device certificates last 365 days, issuer certificates 30 [P-19, P-28]: the issuer window is checked
    // at the time the device certificate was issued, so a valid device certificate keeps verifying.
    let w = world();
    let later = T0 + 200 * DAY;
    assert_eq!(verify_issuer(&w.anchor, &w.icert, later), Err(CertError::Expired));
    assert_eq!(verify_device(&w.anchor, &w.icert, &w.dcert, &HashSet::new(), later), Ok(()));
}

#[test]
fn device_cert_issued_outside_issuer_window_fails() {
    let w = world();
    let late_cert = w.issuer.device_cert(&w.device, T0 + 31 * DAY, T0 + 365 * DAY);
    assert_eq!(verify_device(&w.anchor, &w.icert, &late_cert, &HashSet::new(), T0 + 32 * DAY), Err(CertError::Expired));
    let early_cert = w.issuer.device_cert(&w.device, T0 - DAY, T0 + 365 * DAY);
    assert_eq!(verify_device(&w.anchor, &w.icert, &early_cert, &HashSet::new(), T0 + DAY), Err(CertError::NotYetValid));
}

#[test]
fn balance_cert_errors() {
    let w = world();
    let b = w.issuer.balance_cert(w.device.address(), 500, 2, T0 + 2 * DAY, true, vec![]);
    assert_eq!(verify_balance(&w.anchor, &w.icert, &b, &w.dcert), Ok(()));
    // different address than the device certificate
    let other = SoftwareKeyStore::generate(&mut StdRng::seed_from_u64(77));
    let b_other = w.issuer.balance_cert(other.address(), 500, 2, T0 + 2 * DAY, false, vec![]);
    assert_eq!(verify_balance(&w.anchor, &w.icert, &b_other, &w.dcert), Err(CertError::AddressMismatch));
    // tampered balance
    let mut tampered = b.clone();
    tampered.balance += 1;
    assert_eq!(verify_balance(&w.anchor, &w.icert, &tampered, &w.dcert), Err(CertError::BadSignature));
    // tampered revocation list is covered by the signature
    let mut tampered = b.clone();
    tampered.revoked = ssz_types::VariableList::new(vec![w.device.address()]).unwrap();
    assert_eq!(verify_balance(&w.anchor, &w.icert, &tampered, &w.dcert), Err(CertError::BadSignature));
    // wrong issuer id
    let mut wrong = b.clone();
    wrong.issuer_key_id.0[0] ^= 1;
    let wrong = w.issuer.resign_balance(wrong);
    assert_eq!(verify_balance(&w.anchor, &w.icert, &wrong, &w.dcert), Err(CertError::WrongIssuer));
}

#[test]
fn balance_cert_with_revocation_list_round_trips() {
    let w = world();
    let r = vec![Address([1; 20]), Address([2; 20])];
    let b = w.issuer.balance_cert(w.device.address(), 1, 1, T0 + 2 * DAY, false, r.clone());
    assert_eq!(b.revoked.iter().copied().collect::<Vec<_>>(), r);
    assert_eq!(verify_balance(&w.anchor, &w.icert, &b, &w.dcert), Ok(()));
}

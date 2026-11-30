//! Certificate verification (master blueprint 7.4) [P-19, P-28].
//!
//! Chain: root key → issuer certificate → device / balance certificate. Each signature covers the SSZ of the
//! container **without** its signature field (the `*Body` structs below, which Python mirrors).
//!
//! Time rules (a ruling recorded in the phase 2 build log): an issuer certificate lasts 30 days but device
//! certificates 365, so a leaf certificate is checked against the issuer window **at the moment the leaf was
//! issued** (`issued_ms`), not at `now`. Only `verify_issuer` itself checks its window against `now`.
use std::collections::HashSet;

use bitmesh_contracts::{
    address_from_key, Address, BalanceCertificate, DeviceCertificate, Hash32, IssuerCertificate, List, PublicKeyBytes,
};
use ssz::Encode;
use ssz_derive::Encode;
use ssz_types::typenum::U1024;

use crate::sign::verify;

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
pub enum CertError {
    #[error("bad certificate signature")]
    BadSignature,
    #[error("certificate expired")]
    Expired,
    #[error("certificate not yet valid")]
    NotYetValid,
    #[error("certificate revoked")]
    Revoked,
    #[error("certificate not issued by the presented issuer key")]
    WrongIssuer,
    #[error("address does not match the certified key")]
    AddressMismatch,
}

/// The root public key every node trusts (`BITMESH_CENTRAL_ROOT_PUB` in production).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TrustAnchor {
    pub root_key: PublicKeyBytes,
}

/// `IssuerCertificate` without `root_signature`: what the root signs (domain `issuer-cert`).
#[derive(Encode)]
pub struct IssuerCertificateBody {
    pub key_id: Hash32,
    pub public_key: PublicKeyBytes,
    pub valid_from_ms: u64,
    pub valid_until_ms: u64,
}

/// `DeviceCertificate` without `signature`: what the issuer signs (domain `device-cert`).
#[derive(Encode)]
pub struct DeviceCertificateBody {
    pub address: Address,
    pub signing_key: PublicKeyBytes,
    pub encryption_key: PublicKeyBytes,
    pub attestation: u8,
    pub issued_ms: u64,
    pub expires_ms: u64,
    pub issuer_key_id: Hash32,
}

/// `BalanceCertificate` without `signature`: what the issuer signs (domain `balance-cert`).
#[derive(Encode)]
pub struct BalanceCertificateBody {
    pub address: Address,
    pub balance: u64,
    pub last_nonce: u64,
    pub issued_ms: u64,
    pub in_pool: bool,
    pub revoked: List<Address, U1024>,
    pub issuer_key_id: Hash32,
}

pub fn issuer_body(c: &IssuerCertificate) -> IssuerCertificateBody {
    IssuerCertificateBody { key_id: c.key_id, public_key: c.public_key, valid_from_ms: c.valid_from_ms, valid_until_ms: c.valid_until_ms }
}
pub fn device_body(c: &DeviceCertificate) -> DeviceCertificateBody {
    DeviceCertificateBody {
        address: c.address, signing_key: c.signing_key, encryption_key: c.encryption_key, attestation: c.attestation,
        issued_ms: c.issued_ms, expires_ms: c.expires_ms, issuer_key_id: c.issuer_key_id,
    }
}
pub fn balance_body(c: &BalanceCertificate) -> BalanceCertificateBody {
    BalanceCertificateBody {
        address: c.address, balance: c.balance, last_nonce: c.last_nonce, issued_ms: c.issued_ms, in_pool: c.in_pool,
        revoked: c.revoked.clone(), issuer_key_id: c.issuer_key_id,
    }
}

fn window(from: u64, until: u64, at: u64) -> Result<(), CertError> {
    if at < from {
        Err(CertError::NotYetValid)
    } else if at > until {
        Err(CertError::Expired)
    } else {
        Ok(())
    }
}

fn check_issuer_signature(anchor: &TrustAnchor, cert: &IssuerCertificate) -> Result<(), CertError> {
    if verify(&anchor.root_key, "issuer-cert", &issuer_body(cert).as_ssz_bytes(), &cert.root_signature) {
        Ok(())
    } else {
        Err(CertError::BadSignature)
    }
}

/// Root signature, then validity window at `now_ms` (both ends inclusive).
pub fn verify_issuer(anchor: &TrustAnchor, cert: &IssuerCertificate, now_ms: u64) -> Result<(), CertError> {
    check_issuer_signature(anchor, cert)?;
    window(cert.valid_from_ms, cert.valid_until_ms, now_ms)
}

/// Issuer certificate must be root-signed and valid at `leaf_issued_ms`; the leaf must name this issuer.
fn check_issuer_for_leaf(
    anchor: &TrustAnchor,
    issuer: &IssuerCertificate,
    leaf_issuer_id: &Hash32,
    leaf_issued_ms: u64,
) -> Result<(), CertError> {
    check_issuer_signature(anchor, issuer)?;
    window(issuer.valid_from_ms, issuer.valid_until_ms, leaf_issued_ms)?;
    if &issuer.key_id != leaf_issuer_id {
        return Err(CertError::WrongIssuer);
    }
    Ok(())
}

/// Order: issuer chain, issuer id, signature, address, validity window at `now_ms`, revocation.
pub fn verify_device(
    anchor: &TrustAnchor,
    issuer: &IssuerCertificate,
    device: &DeviceCertificate,
    revoked: &HashSet<Address>,
    now_ms: u64,
) -> Result<(), CertError> {
    check_issuer_for_leaf(anchor, issuer, &device.issuer_key_id, device.issued_ms)?;
    if !verify(&issuer.public_key, "device-cert", &device_body(device).as_ssz_bytes(), &device.signature) {
        return Err(CertError::BadSignature);
    }
    if address_from_key(&device.signing_key) != device.address {
        return Err(CertError::AddressMismatch);
    }
    window(device.issued_ms, device.expires_ms, now_ms)?;
    if revoked.contains(&device.address) {
        return Err(CertError::Revoked);
    }
    Ok(())
}

/// Balance certificates have no expiry of their own; callers refresh them (`certs.balance_refresh_seconds`).
pub fn verify_balance(
    anchor: &TrustAnchor,
    issuer: &IssuerCertificate,
    balance: &BalanceCertificate,
    device: &DeviceCertificate,
) -> Result<(), CertError> {
    check_issuer_for_leaf(anchor, issuer, &balance.issuer_key_id, balance.issued_ms)?;
    if !verify(&issuer.public_key, "balance-cert", &balance_body(balance).as_ssz_bytes(), &balance.signature) {
        return Err(CertError::BadSignature);
    }
    if balance.address != device.address {
        return Err(CertError::AddressMismatch);
    }
    Ok(())
}


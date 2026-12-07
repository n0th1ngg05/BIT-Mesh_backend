//! Admission of envelopes (master 6.1): a frame is dropped unless its signature checks out against a key the node
//! already trusts, or the frame carries its own certificates (`CapabilityReport`, `SessionHello`).
use std::collections::{HashMap, HashSet};
use std::sync::RwLock;

use bitmesh_auth::certs::{verify_device, verify_issuer, TrustAnchor};
use bitmesh_auth::open_envelope;
use bitmesh_contracts::{
    address_from_key, Address, CapabilityReport, DeviceCertificate, Envelope, IssuerCertificate, MsgType, PublicKeyBytes, SessionHello,
};
use ssz::Decode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DropReason {
    Malformed,
    StaleTime,
    UnknownSender,
    BadSignature,
    BadCertificate,
}

/// Verified signing keys of the peers this node has met, by address.
pub struct PeerKeys {
    anchor: TrustAnchor,
    keys: RwLock<HashMap<Address, PublicKeyBytes>>,
}

impl PeerKeys {
    pub fn new(anchor: TrustAnchor) -> Self {
        PeerKeys { anchor, keys: RwLock::new(HashMap::new()) }
    }

    pub fn key_of(&self, address: &Address) -> Option<PublicKeyBytes> {
        self.keys.read().expect("keys lock").get(address).copied()
    }

    /// Checks the certificate chain and remembers the device's signing key.
    pub fn learn(&self, device: &DeviceCertificate, issuer: &IssuerCertificate, revoked: &HashSet<Address>, now_ms: u64) -> Result<(), DropReason> {
        verify_issuer(&self.anchor, issuer, now_ms).map_err(|_| DropReason::BadCertificate)?;
        verify_device(&self.anchor, issuer, device, revoked, now_ms).map_err(|_| DropReason::BadCertificate)?;
        self.keys.write().expect("keys lock").insert(device.address, device.signing_key);
        Ok(())
    }

    pub fn forget(&self, address: &Address) {
        self.keys.write().expect("keys lock").remove(address);
    }

    pub fn known(&self) -> usize {
        self.keys.read().expect("keys lock").len()
    }

    /// Full admission check for one received envelope.
    pub fn admit(&self, env: &Envelope, now_ms: u64, max_offset_ms: u64) -> Result<(), DropReason> {
        if env.sent_ms.abs_diff(now_ms) > max_offset_ms {
            return Err(DropReason::StaleTime);
        }
        let msg_type = env.msg_type().map_err(|_| DropReason::Malformed)?;
        let key = match msg_type {
            MsgType::CapabilityReport => {
                let report = CapabilityReport::from_ssz_bytes(env.payload.as_slice()).map_err(|_| DropReason::Malformed)?;
                self.learn_from_certs(&report.device_cert, &report.issuer_cert, &report.balance_cert.revoked, env, now_ms)?
            }
            MsgType::SessionHello => {
                let hello = SessionHello::from_ssz_bytes(env.payload.as_slice()).map_err(|_| DropReason::Malformed)?;
                self.learn_from_certs(&hello.device_cert, &hello.issuer_cert, &[], env, now_ms)?
            }
            _ => self.key_of(&env.sender).ok_or(DropReason::UnknownSender)?,
        };
        open_envelope(env, &key).map_err(|_| DropReason::BadSignature)
    }

    fn learn_from_certs(
        &self,
        device: &DeviceCertificate,
        issuer: &IssuerCertificate,
        revoked: &[Address],
        env: &Envelope,
        now_ms: u64,
    ) -> Result<PublicKeyBytes, DropReason> {
        if device.address != env.sender || address_from_key(&device.signing_key) != env.sender {
            return Err(DropReason::BadSignature);
        }
        let revoked: HashSet<Address> = revoked.iter().copied().collect();
        // Verify before trusting: the signature is checked against this key by the caller, and the key is remembered
        // only after the chain verified. A bad envelope signature therefore still leaves the (valid) key learned,
        // which is harmless: it is the device's real, certified key.
        self.learn(device, issuer, &revoked, now_ms)?;
        Ok(device.signing_key)
    }
}

use bitmesh_auth::proofs::{check_h2, check_h3};
use bitmesh_contracts::{DeviceCertificate, Hash32, Reason, SignedTx};

/// Parameters built by the caller from configuration (`clock.max_offset_ms`, `auth.hash_rotation_seconds`,
/// `auth.epoch_tolerance`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct StatelessParams {
    pub max_offset_ms: u64,
    pub rotation_s: u64,
    pub epoch_tolerance: u64,
}

/// The stateless part of master 8.3 step 4, in order: H3 with the sender certificate, H2 (pool mode only),
/// timestamp within `max_offset_ms` of `now_ms`, sender ≠ receiver, amount > 0. Returns the first failing
/// reason. The certificate's own chain is verified by the caller (`auth::certs`).
pub fn check_stateless(
    tx: &SignedTx,
    sender_cert: &DeviceCertificate,
    pool: Option<(&[u8; 32], &Hash32)>,
    now_ms: u64,
    p: &StatelessParams,
) -> Result<(), Reason> {
    let body = &tx.body;
    if body.sender != sender_cert.address || !check_h3(&sender_cert.signing_key, body, &tx.h3) {
        return Err(Reason::BadSignature);
    }
    if let Some((pool_key, pool_id)) = pool {
        // [P-18] H2 proves the sender holds the current pool key.
        if !check_h2(pool_key, pool_id, body, &tx.h2, now_ms, p.rotation_s, p.epoch_tolerance) {
            return Err(Reason::BadH2);
        }
    }
    if body.timestamp_ms.abs_diff(now_ms) > p.max_offset_ms {
        return Err(Reason::StaleTimestamp);
    }
    if body.sender == body.receiver {
        return Err(Reason::SameSenderReceiver);
    }
    if body.amount == 0 {
        return Err(Reason::ZeroAmount);
    }
    Ok(())
}

//! Identifiers and hashing helpers (master blueprint section 5).
use sha2::{Digest, Sha256};
use ssz::Encode;

use crate::messages::TxBody;
use crate::types::{Address, Hash32, PublicKeyBytes};

pub fn sha256(data: &[u8]) -> Hash32 {
    Hash32(Sha256::digest(data).into())
}

/// First 20 bytes of SHA-256(signing public key) [P-29].
pub fn address_from_key(key: &PublicKeyBytes) -> Address {
    let digest = sha256(&key.0);
    let mut out = [0u8; 20];
    out.copy_from_slice(&digest.0[..20]);
    Address(out)
}

/// SHA-256 of the SSZ encoding of any container.
pub fn container_hash<T: Encode>(value: &T) -> Hash32 {
    sha256(&value.as_ssz_bytes())
}

/// SHA-256(SSZ(TxBody)).
pub fn tx_id(body: &TxBody) -> Hash32 {
    container_hash(body)
}

/// SHA-256 of the sorted member addresses concatenated [P-05]. Order of the input does not matter.
pub fn pool_id(members: &[Address]) -> Hash32 {
    let mut sorted: Vec<Address> = members.to_vec();
    sorted.sort();
    let mut buf = Vec::with_capacity(sorted.len() * 20);
    for a in &sorted {
        buf.extend_from_slice(&a.0);
    }
    sha256(&buf)
}

fn hash_pair(a: &Hash32, b: &Hash32) -> Hash32 {
    let mut buf = [0u8; 64];
    buf[..32].copy_from_slice(&a.0);
    buf[32..].copy_from_slice(&b.0);
    sha256(&buf)
}

/// Binary SHA-256 tree; an odd level duplicates its last node; one leaf is its own root; empty → `None`.
pub fn merkle_root(leaves: &[Hash32]) -> Option<Hash32> {
    if leaves.is_empty() {
        return None;
    }
    let mut level: Vec<Hash32> = leaves.to_vec();
    while level.len() > 1 {
        if level.len() % 2 == 1 {
            level.push(*level.last().expect("non-empty"));
        }
        level = level.chunks(2).map(|p| hash_pair(&p[0], &p[1])).collect();
    }
    Some(level[0])
}

//! Shared test vectors (phase 1). Written to `contracts/test-vectors/phase1.json` by `gen_vectors` and
//! checked by Rust and Python tests. Inputs are fixed values, never random.
//!
//! Case fields: `name`, `kind` (`container` | `frame` | `id` | `merkle`), `input` (JSON; bytes are `0x…` hex),
//! and as relevant `ssz_hex`, `frame_hex`, `output_hex` (plain lowercase hex, no prefix).
use serde_json::{json, Value};
use ssz::Encode;

use crate::envelope::{encode_frame, signing_bytes};
use crate::ids::*;
use crate::samples::{addr, containers, envelopes, h32, pk, tx_body};
use crate::types::to_hex;

fn plain(bytes: &[u8]) -> String {
    to_hex(bytes)[2..].to_string()
}

pub fn phase1_cases() -> Vec<Value> {
    let mut cases = Vec::new();
    let samples = containers();
    for s in &samples {
        cases.push(json!({"name": s.name, "kind": "container", "input": s.json, "ssz_hex": plain(&s.ssz)}));
    }
    for (name, env) in envelopes() {
        cases.push(json!({
            "name": format!("frame/{name}"), "kind": "frame", "message": name,
            "input": serde_json::to_value(&env).unwrap(),
            "ssz_hex": plain(&env.as_ssz_bytes()), "frame_hex": plain(&encode_frame(&env)),
        }));
    }
    let key = pk(3);
    cases.push(json!({"name": "address_from_key", "kind": "id", "input": {"fn": "address_from_key", "public_key": key.to_hex()}, "output_hex": plain(&address_from_key(&key).0)}));
    let body = tx_body(1);
    cases.push(json!({"name": "tx_id", "kind": "id", "input": {"fn": "tx_id", "body": serde_json::to_value(&body).unwrap()}, "output_hex": plain(&tx_id(&body).0)}));
    let members = [addr(3), addr(1), addr(2)];
    cases.push(json!({"name": "pool_id", "kind": "id", "input": {"fn": "pool_id", "members": members.iter().map(|a| a.to_hex()).collect::<Vec<_>>()}, "output_hex": plain(&pool_id(&members).0)}));
    let vote = samples.iter().find(|s| s.name == "Vote").unwrap();
    cases.push(json!({"name": "container_hash/Vote", "kind": "id", "input": {"fn": "container_hash", "container": "Vote", "value": vote.json}, "output_hex": plain(&sha256(&vote.ssz).0)}));
    cases.push(json!({"name": "signing_bytes/tx", "kind": "id", "input": {"fn": "signing_bytes", "domain": "tx", "ssz_hex": "78"}, "output_hex": plain(&signing_bytes("tx", b"x"))}));
    for n in 1..=5u8 {
        let leaves: Vec<_> = (1..=n).map(h32).collect();
        cases.push(json!({"name": format!("merkle/{n}"), "kind": "merkle", "input": {"leaves": leaves.iter().map(|l| l.to_hex()).collect::<Vec<_>>()}, "output_hex": plain(&merkle_root(&leaves).unwrap().0)}));
    }
    cases
}

/// The exact text of `phase1.json` (pretty-printed, trailing newline).
pub fn phase1_json() -> String {
    let doc = json!({"version": 1, "cases": phase1_cases()});
    let mut text = serde_json::to_string_pretty(&doc).expect("serialisable");
    text.push('\n');
    text
}

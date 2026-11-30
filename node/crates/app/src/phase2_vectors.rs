//! Phase 2 test vectors: signatures, certificate chains, proofs H2/H3, role sizes, vote certificates and
//! blocks. Written to `contracts/test-vectors/phase2.json` by `gen_phase2_vectors` and checked by Rust and
//! Python. All keys are fixed secrets, never random.
//!
//! Every case carries the result it should have (`expect`, written by hand below). Generating the file runs
//! the Rust rule on each case and panics if Rust disagrees with the expectation, so a written vector is
//! always one Rust agrees with; the Python tests then check Python agrees too.
//!
//! This lives in the app crate because the contracts crate may not depend on the rule crates (master 4).
use std::collections::{HashMap, HashSet};
use std::fmt::Debug;

use bitmesh_auth::certs::{verify_balance, verify_device, verify_issuer, TrustAnchor};
use bitmesh_auth::proofs::{check_h2, check_h3, make_h2, make_h3};
use bitmesh_auth::standins::{SoftwareKeyStore, TestIssuer};
use bitmesh_auth::{verify, KeyStore};
use bitmesh_consensus::{role_sizes, verify_vote_certificate, RoleParams};
use bitmesh_contracts::samples::{addr, decision, h32, sig, tx_body};
use bitmesh_contracts::{
    container_hash, tx_id, Address, Block, Decision, Hash32, PublicKeyBytes, RoleList, SignatureBytes, SignedTx,
    SignedVote, TxBody, Vote,
};
use bitmesh_ledger::{block_hash, verify_block, BlockBuilder};
use serde_json::{json, Value};
use ssz::Encode;
use ssz_types::VariableList;

fn js<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).expect("serialisable")
}

/// Variant name of an error value (`BadVoteSignature(..)` becomes `BadVoteSignature`).
fn name(e: &impl Debug) -> String {
    let s = format!("{e:?}");
    s.split(|c| c == '(' || c == ' ' || c == '{').next().unwrap_or("").to_string()
}

fn status<E: Debug>(r: Result<(), E>) -> Value {
    match r {
        Ok(()) => json!("ok"),
        Err(e) => json!(name(&e)),
    }
}

fn valid(b: bool) -> Value {
    json!(if b { "valid" } else { "invalid" })
}

struct Cases(Vec<Value>);

impl Cases {
    fn add(&mut self, name: &str, kind: &str, input: Value, expect: Value, actual: Value) {
        assert_eq!(expect, actual, "Rust disagrees with the expected result of vector {name}");
        self.0.push(json!({"name": name, "kind": kind, "input": input, "expect": expect}));
    }
}

const GROUP_ORDER: [u8; 32] = [
    0xff, 0xff, 0xff, 0xff, 0x00, 0x00, 0x00, 0x00, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff, 0xbc, 0xe6, 0xfa,
    0xad, 0xa7, 0x17, 0x9e, 0x84, 0xf3, 0xb9, 0xca, 0xc2, 0xfc, 0x63, 0x25, 0x51,
];

/// The malleable twin of a signature: (r, n − s).
fn high_s(s: &SignatureBytes) -> SignatureBytes {
    let mut out = s.0;
    let mut borrow = 0i16;
    for i in (0..32).rev() {
        let mut d = GROUP_ORDER[i] as i16 - s.0[32 + i] as i16 - borrow;
        borrow = if d < 0 { d += 256; 1 } else { 0 };
        out[32 + i] = d as u8;
    }
    SignatureBytes(out)
}

fn ks(n: u8) -> SoftwareKeyStore {
    SoftwareKeyStore::from_secrets([n; 32], [n.wrapping_add(100); 32])
}

fn signatures(c: &mut Cases) {
    let k = ks(3);
    let pk = k.signing_key();
    let ssz = b"phase2 signature vector".to_vec();
    let good = k.sign("tx", &ssz);
    let mut tag5 = pk;
    tag5.0[0] = 5;
    let one = |pk: &PublicKeyBytes, domain: &str, ssz: &[u8], s: &SignatureBytes, expect: bool, name: &str, c: &mut Cases| {
        let input = json!({"public_key": pk.to_hex(), "domain": domain, "ssz_hex": format!("0x{}", hex(ssz)), "signature": s.to_hex()});
        c.add(&format!("sign/{name}"), "sign", input, valid(expect), valid(verify(pk, domain, ssz, s)));
    };
    one(&pk, "tx", &ssz, &good, true, "valid", c);
    one(&pk, "tx", &ssz, &high_s(&good), false, "high_s", c);
    one(&pk, "vote", &ssz, &good, false, "wrong_domain", c);
    one(&pk, "tx", b"phase2 signature vectoR", &good, false, "tampered_message", c);
    one(&tag5, "tx", &ssz, &good, false, "bad_key_tag", c);
    one(&ks(4).signing_key(), "tx", &ssz, &good, false, "other_key", c);
    one(&pk, "tx", &ssz, &SignatureBytes([0; 64]), false, "zero_signature", c);
}

fn hex(b: &[u8]) -> String {
    b.iter().map(|x| format!("{x:02x}")).collect()
}

const ISSUER_FROM: u64 = 1_700_000_000_000;
const ISSUER_UNTIL: u64 = ISSUER_FROM + 2_592_000_000; // 30 days
const DEVICE_ISSUED: u64 = ISSUER_FROM + 100_000_000;
const DEVICE_EXPIRES: u64 = DEVICE_ISSUED + 31_536_000_000; // 365 days
const NOW: u64 = ISSUER_FROM + 1_000_000_000;

fn certificates(c: &mut Cases) {
    let root = TestIssuer::from_secrets([5; 32], [6; 32]);
    let other = TestIssuer::from_secrets([7; 32], [8; 32]);
    let anchor = TrustAnchor { root_key: root.root_key() };
    let issuer = root.issuer_cert(ISSUER_FROM, ISSUER_UNTIL);
    let dev = ks(9);
    let device = root.device_cert(&dev, DEVICE_ISSUED, DEVICE_EXPIRES);

    // issuer certificates
    let iss = |name: &str, key: &PublicKeyBytes, cert: &bitmesh_contracts::IssuerCertificate, now: u64, expect: &str, c: &mut Cases| {
        let input = json!({"fn": "verify_issuer", "root_key": key.to_hex(), "issuer_cert": js(cert), "now_ms": now});
        c.add(&format!("cert/issuer/{name}"), "cert", input, json!(expect), status(verify_issuer(&TrustAnchor { root_key: *key }, cert, now)));
    };
    iss("valid", &anchor.root_key, &issuer, NOW, "ok", c);
    iss("first_ms", &anchor.root_key, &issuer, ISSUER_FROM, "ok", c);
    iss("last_ms", &anchor.root_key, &issuer, ISSUER_UNTIL, "ok", c);
    iss("expired", &anchor.root_key, &issuer, ISSUER_UNTIL + 1, "Expired", c);
    iss("not_yet_valid", &anchor.root_key, &issuer, ISSUER_FROM - 1, "NotYetValid", c);
    iss("wrong_root", &other.root_key(), &issuer, NOW, "BadSignature", c);

    // device certificates
    let dv = |name: &str, key: &PublicKeyBytes, iss: &bitmesh_contracts::IssuerCertificate, dev: &bitmesh_contracts::DeviceCertificate,
              revoked: Vec<Address>, now: u64, expect: &str, c: &mut Cases| {
        let set: HashSet<Address> = revoked.iter().copied().collect();
        let input = json!({"fn": "verify_device", "root_key": key.to_hex(), "issuer_cert": js(iss), "device_cert": js(dev),
            "revoked": revoked.iter().map(|a| a.to_hex()).collect::<Vec<_>>(), "now_ms": now});
        c.add(&format!("cert/device/{name}"), "cert", input, json!(expect),
            status(verify_device(&TrustAnchor { root_key: *key }, iss, dev, &set, now)));
    };
    let rk = anchor.root_key;
    dv("valid", &rk, &issuer, &device, vec![], NOW, "ok", c);
    dv("valid_after_issuer_expired", &rk, &issuer, &device, vec![], ISSUER_UNTIL + 5_000_000_000, "ok", c);
    dv("first_ms", &rk, &issuer, &device, vec![], DEVICE_ISSUED, "ok", c);
    dv("last_ms", &rk, &issuer, &device, vec![], DEVICE_EXPIRES, "ok", c);
    dv("expired", &rk, &issuer, &device, vec![], DEVICE_EXPIRES + 1, "Expired", c);
    dv("not_yet_valid", &rk, &issuer, &device, vec![], DEVICE_ISSUED - 1, "NotYetValid", c);
    dv("revoked", &rk, &issuer, &device, vec![device.address], NOW, "Revoked", c);
    dv("other_revoked", &rk, &issuer, &device, vec![addr(9)], NOW, "ok", c);
    dv("wrong_root", &other.root_key(), &issuer, &device, vec![], NOW, "BadSignature", c);
    let mut tampered = device.clone();
    tampered.attestation = 1;
    dv("tampered_after_signing", &rk, &issuer, &tampered, vec![], NOW, "BadSignature", c);
    let mut wrong_addr = device.clone();
    wrong_addr.address = addr(77);
    dv("address_mismatch", &rk, &issuer, &root.resign_device(wrong_addr), vec![], NOW, "AddressMismatch", c);
    let mut wrong_issuer = device.clone();
    wrong_issuer.issuer_key_id = h32(7);
    dv("wrong_issuer", &rk, &issuer, &root.resign_device(wrong_issuer), vec![], NOW, "WrongIssuer", c);
    let early = root.device_cert(&dev, ISSUER_FROM - 1, DEVICE_EXPIRES);
    dv("issued_before_issuer_window", &rk, &issuer, &early, vec![], NOW, "NotYetValid", c);
    let late = root.device_cert(&dev, ISSUER_UNTIL + 1, DEVICE_EXPIRES + 1_000_000_000);
    dv("issued_after_issuer_window", &rk, &issuer, &late, vec![], ISSUER_UNTIL + 2, "Expired", c);

    // balance certificates
    let balance = root.balance_cert(device.address, 1000, 3, DEVICE_ISSUED + 1000, false, vec![addr(50)]);
    let bl = |name: &str, key: &PublicKeyBytes, bal: &bitmesh_contracts::BalanceCertificate, dev: &bitmesh_contracts::DeviceCertificate,
              expect: &str, c: &mut Cases| {
        let input = json!({"fn": "verify_balance", "root_key": key.to_hex(), "issuer_cert": js(&issuer), "balance_cert": js(bal), "device_cert": js(dev)});
        c.add(&format!("cert/balance/{name}"), "cert", input, json!(expect),
            status(verify_balance(&TrustAnchor { root_key: *key }, &issuer, bal, dev)));
    };
    bl("valid", &rk, &balance, &device, "ok", c);
    let mut changed = balance.clone();
    changed.balance += 1;
    bl("tampered_after_signing", &rk, &changed, &device, "BadSignature", c);
    let other_device = root.device_cert(&ks(11), DEVICE_ISSUED, DEVICE_EXPIRES);
    bl("address_mismatch", &rk, &balance, &other_device, "AddressMismatch", c);
    let mut wrong_issuer = balance.clone();
    wrong_issuer.issuer_key_id = h32(7);
    bl("wrong_issuer", &rk, &root.resign_balance(wrong_issuer), &device, "WrongIssuer", c);
    bl("wrong_root", &other.root_key(), &balance, &device, "BadSignature", c);
}

fn proofs(c: &mut Cases) {
    let pool_key = [7u8; 32];
    let pool_id = h32(40);
    const ROTATION: u64 = 60;
    const E: u64 = 1000;
    let mut body = tx_body(1);
    body.timestamp_ms = E * ROTATION * 1000 + 30_000;
    let h2 = make_h2(&pool_key, &pool_id, &body, ROTATION);

    let h2_case = |name: &str, key: &[u8; 32], pid: &Hash32, body: &TxBody, h2: &Hash32, now: u64, tol: u64, expect: bool, c: &mut Cases| {
        let input = json!({"pool_key": format!("0x{}", hex(key)), "pool_id": pid.to_hex(), "body": js(body), "h2": h2.to_hex(),
            "now_ms": now, "rotation_s": ROTATION, "tolerance": tol});
        c.add(&format!("h2/{name}"), "h2", input, valid(expect), valid(check_h2(key, pid, body, h2, now, ROTATION, tol)));
    };
    for d in -2i64..=2 {
        let epoch = (E as i64 + d) as u64;
        let (first, last) = (epoch * ROTATION * 1000, (epoch + 1) * ROTATION * 1000 - 1);
        let ok = d.abs() <= 1;
        h2_case(&format!("epoch{d:+}/first_ms"), &pool_key, &pool_id, &body, &h2, first, 1, ok, c);
        h2_case(&format!("epoch{d:+}/last_ms"), &pool_key, &pool_id, &body, &h2, last, 1, ok, c);
    }
    let now = E * ROTATION * 1000 + 1;
    h2_case("tolerance_zero_same_epoch", &pool_key, &pool_id, &body, &h2, now, 0, true, c);
    h2_case("tolerance_zero_next_epoch", &pool_key, &pool_id, &body, &h2, now + ROTATION * 1000, 0, false, c);
    let mut bad = h2;
    bad.0[0] ^= 1;
    h2_case("wrong_h2", &pool_key, &pool_id, &body, &bad, now, 1, false, c);
    h2_case("wrong_pool_key", &[8u8; 32], &pool_id, &body, &h2, now, 1, false, c);
    h2_case("wrong_pool_id", &pool_key, &h32(41), &body, &h2, now, 1, false, c);
    let mut changed = body.clone();
    changed.amount += 1;
    h2_case("tampered_body", &pool_key, &pool_id, &changed, &h2, now, 1, false, c);

    // H3
    let sender = ks(12);
    let pk = sender.signing_key();
    let h3 = make_h3(&sender, &body);
    let h3_case = |name: &str, pk: &PublicKeyBytes, body: &TxBody, s: &SignatureBytes, expect: bool, c: &mut Cases| {
        let input = json!({"public_key": pk.to_hex(), "body": js(body), "signature": s.to_hex()});
        c.add(&format!("h3/{name}"), "h3", input, valid(expect), valid(check_h3(pk, body, s)));
    };
    h3_case("valid", &pk, &body, &h3, true, c);
    h3_case("tampered_body", &pk, &changed, &h3, false, c);
    h3_case("high_s", &pk, &body, &high_s(&h3), false, c);
    h3_case("other_key", &ks(13).signing_key(), &body, &h3, false, c);
}

fn role_size_cases(c: &mut Cases) {
    let prod = RoleParams {
        validator_percent: 30, relayer_percent: 20, backup_percent: 10, min_validators: 4, approval_exceed_percent: 70,
        min_battery_stand: 30, min_battery_role: 15, testbench_small: false,
    };
    let tb = RoleParams { testbench_small: true, ..prod.clone() };
    let one = |n: usize, p: &RoleParams, label: &str, c: &mut Cases| {
        let s = role_sizes(n, p);
        let input = json!({"n": n, "params": {"validator_percent": p.validator_percent, "relayer_percent": p.relayer_percent,
            "backup_percent": p.backup_percent, "min_validators": p.min_validators,
            "approval_exceed_percent": p.approval_exceed_percent, "testbench_small": p.testbench_small}});
        // expected values are computed independently here from the formulas in master 8.2 and 8.3
        let ceil = |pct: u32| (pct as usize * n).div_ceil(100);
        let v = if p.testbench_small { ceil(30).max(1) } else { ceil(30).max(4) };
        let r = if p.testbench_small { ceil(20).max(1) } else { ceil(20) };
        let b = ceil(10).min(r.saturating_sub(1));
        let expect = json!({"v": v, "r": r, "b": b, "approvals": 70 * v / 100 + 1});
        c.add(&format!("role_sizes/{label}/{n}"), "role_sizes", input, expect, json!({"v": s.v, "r": s.r, "b": s.b, "approvals": s.approvals}));
    };
    for n in 3..=100 {
        one(n, &prod, "production", c);
    }
    for n in 1..=12 {
        one(n, &tb, "testbench", c);
    }
}

fn vote(who: &SoftwareKeyStore, tx: &SignedTx, pool: &Hash32, approve: bool) -> SignedVote {
    let v = Vote {
        tx_id: tx_id(&tx.body), pool_id: *pool, validator: who.address(), approve, reason: if approve { 0 } else { 6 },
    };
    let signature = who.sign("vote", &v.as_ssz_bytes());
    SignedVote { vote: v, signature }
}

fn vote_certificates(c: &mut Cases) {
    let validators: Vec<SoftwareKeyStore> = (0..4).map(|i| ks(20 + i)).collect();
    let outsider = ks(30);
    let pool = h32(60);
    let roles = RoleList {
        pool_id: pool,
        validators: VariableList::new(validators.iter().map(|k| k.address()).collect()).unwrap(),
        relayers: VariableList::new(vec![outsider.address()]).unwrap(),
        primary: outsider.address(),
        backups: VariableList::new(vec![]).unwrap(),
    };
    let tx = SignedTx { body: tx_body(1), h2: h32(1), h3: sig(1) };
    let all_keys: Vec<(Address, PublicKeyBytes)> =
        validators.iter().chain(std::iter::once(&outsider)).map(|k| (k.address(), k.signing_key())).collect();
    let dec = |approved: bool, votes: Vec<SignedVote>, pool: Hash32| Decision {
        seq: 1, pool_id: pool, tx: tx.clone(), approved, votes: VariableList::new(votes).unwrap(),
    };
    let case = |name: &str, d: Decision, keys: &[(Address, PublicKeyBytes)], expect: Value, c: &mut Cases| {
        let map: HashMap<Address, PublicKeyBytes> = keys.iter().cloned().collect();
        let actual = match verify_vote_certificate(&d, &roles, &map, 3) {
            Ok(b) => json!({"ok": b}),
            Err(e) => json!({"error": name_of(&e)}),
        };
        let input = json!({"roles": js(&roles), "approvals": 3, "decision": js(&d),
            "keys": keys.iter().map(|(a, k)| json!({"address": a.to_hex(), "public_key": k.to_hex()})).collect::<Vec<_>>()});
        c.add(&format!("vote_certificate/{name}"), "vote_certificate", input, expect, actual);
    };
    fn name_of(e: &impl Debug) -> String { name(e) }
    let v = |i: usize, approve: bool| vote(&validators[i], &tx, &pool, approve);
    case("approved", dec(true, vec![v(0, true), v(1, true), v(2, true)], pool), &all_keys, json!({"ok": true}), c);
    case("rejected", dec(false, vec![v(0, false), v(1, false), v(2, true)], pool), &all_keys, json!({"ok": false}), c);
    case("approved_flag_with_two_yes", dec(true, vec![v(0, true), v(1, true), v(2, false)], pool), &all_keys, json!({"error": "OutcomeMismatch"}), c);
    case("rejected_flag_with_three_yes", dec(false, vec![v(0, true), v(1, true), v(2, true)], pool), &all_keys, json!({"error": "OutcomeMismatch"}), c);
    case("duplicate_votes_count_once", dec(true, vec![v(0, true), v(0, true), v(0, true), v(1, true)], pool), &all_keys, json!({"error": "OutcomeMismatch"}), c);
    let outsider_vote = vote(&outsider, &tx, &pool, true);
    case("non_validator_ignored", dec(true, vec![v(0, true), v(1, true), outsider_vote], pool), &all_keys, json!({"error": "OutcomeMismatch"}), c);
    let mut forged = vec![v(0, true), v(1, true), v(2, true)];
    forged[1].signature.0[3] ^= 1;
    case("forged_signature", dec(true, forged, pool), &all_keys, json!({"error": "BadVoteSignature"}), c);
    let mut foreign = v(0, true);
    foreign.vote.tx_id = h32(9);
    foreign.signature = validators[0].sign("vote", &foreign.vote.as_ssz_bytes());
    case("vote_for_other_transaction", dec(true, vec![foreign, v(1, true), v(2, true)], pool), &all_keys, json!({"error": "VoteMismatch"}), c);
    let missing: Vec<_> = all_keys.iter().filter(|(a, _)| *a != validators[1].address()).cloned().collect();
    case("unknown_validator_key", dec(true, vec![v(0, true), v(1, true), v(2, true)], pool), &missing, json!({"error": "UnknownValidatorKey"}), c);
    case("other_pool", dec(true, vec![v(0, true), v(1, true), v(2, true)], h32(61)), &all_keys, json!({"error": "PoolMismatch"}), c);
}

fn blocks(c: &mut Cases) {
    let primary = ks(40);
    let decisions: Vec<Decision> = (1..=3u8).map(|i| { let mut d = decision(i); d.seq = i as u64; d }).collect();
    let mut builder = BlockBuilder::new(h32(5), 5000, 100, 1000);
    for d in &decisions { builder.push(d.clone()); }
    let zero = Hash32([0; 32]);
    let one = builder.build(&primary, 7000, None).expect("block");
    let case = |name: &str, b: &Block, prev: &Hash32, key: &PublicKeyBytes, expect: &str, c: &mut Cases| {
        let input = json!({"block": js(b), "prev_hash": prev.to_hex(), "primary_key": key.to_hex()});
        c.add(&format!("block/{name}"), "block", input, json!(expect), status(verify_block(b, prev, key)));
    };
    let pk = primary.signing_key();
    case("valid_first", &one, &zero, &pk, "ok", c);
    builder.push(decision(9));
    let two = builder.build(&primary, 13_000, Some(&one)).expect("block");
    assert_eq!((two.height, two.prev_hash), (2, block_hash(&one)));
    case("valid_second_linked", &two, &block_hash(&one), &pk, "ok", c);
    case("wrong_prev_hash", &one, &h32(9), &pk, "BadPrevHash", c);
    let mut altered = one.clone();
    altered.decisions[1].approved = !altered.decisions[1].approved;
    case("altered_decision", &altered, &zero, &pk, "BadMerkleRoot", c);
    let mut height = one.clone();
    height.height += 1;
    case("altered_height", &height, &zero, &pk, "BadBlockSignature", c);
    case("foreign_signer", &one, &zero, &ks(41).signing_key(), "BadBlockSignature", c);
    let mut empty = one.clone();
    empty.decisions = VariableList::new(vec![]).unwrap();
    case("empty", &empty, &zero, &pk, "EmptyBlock", c);
    let leaves: Vec<Hash32> = one.decisions.iter().map(container_hash).collect();
    assert_eq!(bitmesh_contracts::merkle_root(&leaves), Some(one.merkle_root));
}

pub fn phase2_cases() -> Vec<Value> {
    let mut c = Cases(vec![]);
    signatures(&mut c);
    certificates(&mut c);
    proofs(&mut c);
    role_size_cases(&mut c);
    vote_certificates(&mut c);
    blocks(&mut c);
    c.0
}

/// The exact text of `phase2.json` (pretty-printed, trailing newline).
pub fn phase2_json() -> String {
    let doc = json!({"version": 1, "cases": phase2_cases()});
    let mut text = serde_json::to_string_pretty(&doc).expect("serialisable");
    text.push('\n');
    text
}

//! Phase 5 test vectors for the central sync intake: `contracts/test-vectors/sync-batches.json`, written by
//! `gen_sync_vectors` and checked by `tests/sync_vectors.rs` (Rust) and `tests/central/test_sync_intake.py` (Python).
//! All keys are fixed secrets. Generating panics if Rust disagrees with an expectation written here, so Python only
//! ever has to agree with a result Rust has confirmed.
//!
//! The pool: seven members; validators m0, m1, m2; primary m4; backup m5; standby validator m3 replaces m2 by a role
//! change signed by the primary. Six members sign the role ballot.
use std::collections::HashMap;
use std::fmt::Debug;

use bitmesh_auth::envelope::seal_envelope;
use bitmesh_auth::proofs::make_h3;
use bitmesh_auth::standins::SoftwareKeyStore;
use bitmesh_auth::KeyStore;
use bitmesh_consensus::{role_list_hash, verify_vote_certificate};
use bitmesh_contracts::samples::h32;
use bitmesh_contracts::{
    encode_frame, pool_id, tx_id, Address, AuditRecord, Block, ByteList, Decision, Hash32, MsgType, PoolInfo, PublicKeyBytes,
    RoleBallot, RoleChange, RoleList, SignedTx, SignedVote, SyncBatch, TxBody, Vote,
};
use bitmesh_ledger::{verify_block, BlockBuilder};
use serde_json::{json, Value};
use ssz::Encode;
use ssz_types::VariableList;

fn ks(n: u8) -> SoftwareKeyStore {
    SoftwareKeyStore::from_secrets([n; 32], [n.wrapping_add(100); 32])
}

fn name(e: &impl Debug) -> String {
    let s = format!("{e:?}");
    s.split(|c| c == '(' || c == ' ' || c == '{').next().unwrap_or("").to_string()
}

fn js<T: serde::Serialize>(v: &T) -> Value {
    serde_json::to_value(v).expect("serialisable")
}

const FORMED_MS: u64 = 1_000_000;

struct World {
    members: Vec<SoftwareKeyStore>, // m0..m6
    pool: Hash32,
}

impl World {
    fn new() -> World {
        let members: Vec<SoftwareKeyStore> = (0..7).map(|i| ks(60 + i)).collect();
        let addrs: Vec<Address> = members.iter().map(|k| k.address()).collect();
        World { pool: pool_id(&addrs), members }
    }
    fn addr(&self, i: usize) -> Address {
        self.members[i].address()
    }
    fn roles(&self) -> RoleList {
        RoleList {
            pool_id: self.pool,
            validators: VariableList::new(vec![self.addr(0), self.addr(1), self.addr(2)]).unwrap(),
            relayers: VariableList::new(vec![self.addr(4), self.addr(5)]).unwrap(),
            primary: self.addr(4),
            backups: VariableList::new(vec![self.addr(5)]).unwrap(),
        }
    }
    fn tx(&self, from: usize, to: usize, nonce: u64, amount: u64) -> SignedTx {
        let body = TxBody { nonce, timestamp_ms: FORMED_MS + 1000 * nonce + from as u64, sender: self.addr(from), receiver: self.addr(to), amount };
        SignedTx { h2: h32(7), h3: make_h3(&self.members[from], &body), body }
    }
    fn decision(&self, seq: u64, tx: SignedTx, approved: bool, voters: &[usize]) -> Decision {
        let votes: Vec<SignedVote> = voters
            .iter()
            .map(|i| {
                let v = Vote { tx_id: tx_id(&tx.body), pool_id: self.pool, validator: self.addr(*i), approve: approved, reason: if approved { 0 } else { 6 } };
                SignedVote { signature: self.members[*i].sign("vote", &v.as_ssz_bytes()), vote: v }
            })
            .collect();
        Decision { seq, pool_id: self.pool, tx, approved, votes: VariableList::new(votes).unwrap() }
    }
    fn info(&self, role_changes: Vec<Vec<u8>>) -> PoolInfo {
        let roles = self.roles();
        let payload = RoleBallot { pool_id: self.pool, role_list_hash: role_list_hash(&roles) }.as_ssz_bytes();
        let ballots: Vec<ByteList<ssz_types::typenum::U2048>> = (0..6)
            .map(|i| ByteList::new(encode_frame(&seal_envelope(&self.members[i], MsgType::RoleBallot, FORMED_MS - 500, payload.clone()))).unwrap())
            .collect();
        PoolInfo {
            pool_id: self.pool,
            formed_ms: FORMED_MS,
            members: VariableList::new((0..7).map(|i| self.addr(i)).collect()).unwrap(),
            roles,
            ballots: VariableList::new(ballots).unwrap(),
            role_changes: VariableList::new(role_changes.into_iter().map(|b| ByteList::new(b).unwrap()).collect()).unwrap(),
        }
    }
    fn role_change(&self) -> Vec<u8> {
        let rc = RoleChange { pool_id: self.pool, seq: 4, failed: self.addr(2), replacement: self.addr(3), role: 1 };
        encode_frame(&seal_envelope(&self.members[4], MsgType::RoleChange, FORMED_MS + 5000, rc.as_ssz_bytes()))
    }
    fn audit(&self) -> Vec<AuditRecord> {
        (0..2u64)
            .map(|i| AuditRecord { kind: 3, time_ms: FORMED_MS + 1000 * (i + 1), pool_id: self.pool, subject: self.addr(0), detail: ByteList::new(format!("audit {i}").into_bytes()).unwrap() })
            .collect()
    }
}

/// Three linked blocks: seq 1-3 (one rejected), then seq 4-5 under the replacement validator, then seq 6.
/// `tweak` may change the decisions before the blocks are cut (so a forged vote still sits in a correctly signed block).
fn chain(w: &World, tweak: impl Fn(&mut Vec<Vec<Decision>>)) -> Vec<Block> {
    let mut groups = vec![
        vec![
            w.decision(1, w.tx(6, 0, 1, 100), true, &[0, 1, 2]),
            w.decision(2, w.tx(6, 1, 2, 200), true, &[0, 1, 2]),
            w.decision(3, w.tx(6, 0, 3, 9_999_999_999), false, &[0, 1, 2]),
        ],
        vec![w.decision(4, w.tx(6, 2, 3, 300), true, &[0, 1, 3]), w.decision(5, w.tx(0, 6, 1, 50), true, &[0, 1, 3])],
        vec![w.decision(6, w.tx(1, 6, 1, 20), true, &[0, 3, 1])],
    ];
    tweak(&mut groups);
    let mut out: Vec<Block> = vec![];
    let mut builder = BlockBuilder::new(w.pool, 5000, 100, FORMED_MS);
    for (i, g) in groups.into_iter().enumerate() {
        for d in g {
            builder.push(d);
        }
        let b = builder.build(&w.members[4], FORMED_MS + 10_000 * (i as u64 + 1), out.last()).expect("block");
        out.push(b);
    }
    out
}

fn batch(w: &World, blocks: Vec<Block>) -> SyncBatch {
    SyncBatch { pool_info: w.info(vec![w.role_change()]), from_height: 1, blocks: VariableList::new(blocks).unwrap(), audit: VariableList::new(w.audit()).unwrap() }
}

fn rust_check(w: &World, blocks: &[Block]) -> String {
    let primary = w.members[4].signing_key();
    let mut keys: HashMap<Address, PublicKeyBytes> = HashMap::new();
    for k in &w.members {
        keys.insert(k.address(), k.signing_key());
    }
    let mut prev = Hash32([0; 32]);
    for (i, b) in blocks.iter().enumerate() {
        if let Err(e) = verify_block(b, &prev, &primary) {
            return name(&e);
        }
        prev = bitmesh_ledger::block_hash(b);
        // validator set in force: m2 until the role change, m3 afterwards (blocks 2 and 3)
        let mut roles = w.roles();
        if i > 0 {
            roles.validators = VariableList::new(vec![w.addr(0), w.addr(1), w.addr(3)]).unwrap();
        }
        for d in b.decisions.iter() {
            if let Err(e) = verify_vote_certificate(d, &roles, &keys, 3) {
                return name(&e);
            }
        }
    }
    "ok".to_string()
}

pub fn sync_cases() -> Vec<Value> {
    let w = World::new();
    let mut cases = vec![];
    let mut add = |case: &str, blocks: Vec<Block>, expect: &str| {
        assert_eq!(rust_check(&w, &blocks), expect, "Rust disagrees with the expected result of sync vector {case}");
        cases.push(json!({"name": case, "batch": js(&batch(&w, blocks)), "expect": expect}));
    };
    add("sync/valid_chain", chain(&w, |_| {}), "ok");
    // a decision changed after the block was built: the Merkle root no longer matches
    let mut broken = chain(&w, |_| {});
    broken[1].decisions[0].approved = false;
    add("sync/broken_merkle_root", broken, "BadMerkleRoot");
    // a forged vote inside a correctly built and signed block
    let forged = chain(&w, |g| g[1][1].votes[1].signature.0[5] ^= 1);
    add("sync/forged_vote", forged, "BadVoteSignature");
    cases
}

pub fn sync_json() -> String {
    let w = World::new();
    let members: Vec<Value> =
        (0..7).map(|i| json!({"index": i, "address": w.addr(i).to_hex(), "signing_key": w.members[i].signing_key().to_hex()})).collect();
    let doc = json!({
        "version": 1,
        "pool_id": w.pool.to_hex(),
        "formed_ms": FORMED_MS,
        "mode": "testbench",
        "members": members,
        "roles": {"validators": [0, 1, 2], "replacement_validator": 3, "primary": 4, "backup": 5},
        "cases": sync_cases(),
    });
    let mut text = serde_json::to_string_pretty(&doc).expect("serialisable");
    text.push('\n');
    text
}

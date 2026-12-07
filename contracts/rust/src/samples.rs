//! Fixed sample values for every container (never random). Used by the contract tests and by
//! `gen_vectors`, which turns them into the shared test vectors read by the Python tests.
use serde_json::Value;
use ssz::{Decode, Encode};
use ssz_types::typenum::Unsigned;

use crate::envelope::{Envelope, ENVELOPE_VERSION};
use crate::messages::*;
use crate::types::*;

pub struct ContainerSample {
    pub name: &'static str,
    pub ssz: Vec<u8>,
    pub json: Value,
    /// decoding `ssz` gives back the original value, and encoding that gives `ssz` again.
    pub roundtrip_ok: bool,
}

fn fill<const N: usize>(seed: u8) -> [u8; N] {
    let mut out = [0u8; N];
    for (i, b) in out.iter_mut().enumerate() {
        *b = seed.wrapping_mul(7).wrapping_add(i as u8);
    }
    out
}
pub fn addr(s: u8) -> Address { Address(fill(s)) }
pub fn h32(s: u8) -> Hash32 { Hash32(fill(s)) }
pub fn pk(s: u8) -> PublicKeyBytes { PublicKeyBytes(fill(s)) }
pub fn sig(s: u8) -> SignatureBytes { SignatureBytes(fill(s)) }
pub fn mac(s: u8) -> Mac6 { Mac6(fill(s)) }
pub fn bl<N: Unsigned>(s: u8, len: usize) -> ByteList<N> {
    ByteList::new((0..len).map(|i| s.wrapping_add(i as u8)).collect()).expect("sample within limit")
}
pub fn list<T, N: Unsigned>(items: Vec<T>) -> List<T, N> {
    List::new(items).expect("sample within limit")
}

pub fn tx_body(s: u8) -> TxBody {
    TxBody { nonce: 1 + s as u64, timestamp_ms: 1_700_000_000_000 + s as u64, sender: addr(s), receiver: addr(s + 1), amount: 25_000 + s as u64 }
}
pub fn signed_tx(s: u8) -> SignedTx { SignedTx { body: tx_body(s), h2: h32(s + 2), h3: sig(s + 3) } }
pub fn vote(s: u8, approve: bool) -> Vote {
    Vote { tx_id: h32(s), pool_id: h32(s + 1), validator: addr(s + 2), approve, reason: if approve { 0 } else { 6 } }
}
pub fn signed_vote(s: u8, approve: bool) -> SignedVote { SignedVote { vote: vote(s, approve), signature: sig(s + 3) } }
pub fn decision(s: u8) -> Decision {
    Decision { seq: 7 + s as u64, pool_id: h32(s), tx: signed_tx(s), approved: true, votes: list(vec![signed_vote(s, true), signed_vote(s + 4, false)]) }
}
pub fn block(s: u8) -> Block {
    Block { pool_id: h32(s), height: 3, prev_hash: h32(s + 1), time_ms: 1_700_000_005_000, merkle_root: h32(s + 2), decisions: list(vec![decision(s)]), signature: sig(s + 3) }
}
pub fn issuer_cert(s: u8) -> IssuerCertificate {
    IssuerCertificate { key_id: h32(s), public_key: pk(s + 1), valid_from_ms: 1_700_000_000_000, valid_until_ms: 1_702_592_000_000, root_signature: sig(s + 2) }
}
pub fn device_cert(s: u8) -> DeviceCertificate {
    DeviceCertificate { address: addr(s), signing_key: pk(s + 1), encryption_key: pk(s + 2), attestation: 2, issued_ms: 1_700_000_000_000, expires_ms: 1_731_536_000_000, issuer_key_id: h32(s + 3), signature: sig(s + 4) }
}
pub fn balance_cert(s: u8) -> BalanceCertificate {
    BalanceCertificate { address: addr(s), balance: 1_000_000, last_nonce: 4, issued_ms: 1_700_000_001_000, in_pool: false, revoked: list(vec![addr(s + 5), addr(s + 6)]), issuer_key_id: h32(s + 3), signature: sig(s + 4) }
}
pub fn capability_report(s: u8) -> CapabilityReport {
    CapabilityReport {
        device_cert: device_cert(s), issuer_cert: issuer_cert(s + 10), balance_cert: balance_cert(s),
        battery_pct: 88, bench_score: 4321,
        rtts: list(vec![PeerRtt { peer: addr(s + 1), rtt_ms: 35, success_pct: 99 }, PeerRtt { peer: addr(s + 2), rtt_ms: 80, success_pct: 90 }]),
        peer_id: bl(s, 38), multiaddrs: list(vec![bl(s, 20), bl(s + 1, 33)]), mac: mac(s),
    }
}
pub fn signed_report(s: u8) -> SignedReport { SignedReport { envelope_bytes: bl(s, 300) } }
pub fn role_list(s: u8) -> RoleList {
    RoleList { pool_id: h32(s), validators: list(vec![addr(1), addr(2), addr(3), addr(4)]), relayers: list(vec![addr(5), addr(6)]), primary: addr(5), backups: list(vec![addr(6)]) }
}
pub fn pool_info(s: u8) -> PoolInfo {
    PoolInfo { pool_id: h32(s), formed_ms: 1_700_000_002_000, members: list(vec![addr(1), addr(2), addr(5)]), roles: role_list(s), ballots: list(vec![bl(s, 150), bl(s + 1, 151)]), role_changes: list(vec![bl(s, 90)]) }
}

fn roundtrips<T: Encode + Decode + PartialEq>(value: &T, ssz: &[u8]) -> bool {
    match T::from_ssz_bytes(ssz) {
        Ok(back) => &back == value && back.as_ssz_bytes() == ssz,
        Err(_) => false,
    }
}

macro_rules! sample {
    ($v:expr, $name:literal) => {{
        let value = $v;
        let ssz = value.as_ssz_bytes();
        let roundtrip_ok = roundtrips(&value, &ssz);
        ContainerSample { name: $name, ssz, json: serde_json::to_value(&value).expect("serialisable"), roundtrip_ok }
    }};
}

/// One sample for every container of master 6.2 (and `Envelope`).
pub fn containers() -> Vec<ContainerSample> {
    let envelope = Envelope { msg_type: 17, version: ENVELOPE_VERSION, sender: addr(9), sent_ms: 1_700_000_003_000, payload: bl(5, 40), signature: sig(8) };
    vec![
        sample!(tx_body(1), "TxBody"),
        sample!(signed_tx(1), "SignedTx"),
        sample!(TxRequest { tx: signed_tx(2), h1: h32(40) }, "TxRequest"),
        sample!(ConsensusRequest { tx_id: h32(3), sender: addr(4) }, "ConsensusRequest"),
        sample!(vote(5, true), "Vote"),
        sample!(signed_vote(6, false), "SignedVote"),
        sample!(decision(7), "Decision"),
        sample!(DecisionFetch { pool_id: h32(8), from_seq: 10, to_seq: 20 }, "DecisionFetch"),
        sample!(block(9), "Block"),
        sample!(BlockAck { pool_id: h32(10), height: 3, block_hash: h32(11) }, "BlockAck"),
        sample!(issuer_cert(12), "IssuerCertificate"),
        sample!(device_cert(13), "DeviceCertificate"),
        sample!(balance_cert(14), "BalanceCertificate"),
        sample!(PeerRtt { peer: addr(15), rtt_ms: 42, success_pct: 97 }, "PeerRtt"),
        sample!(capability_report(16), "CapabilityReport"),
        sample!(signed_report(17), "SignedReport"),
        sample!(LossReport { lost_since_ms: 1_700_000_000_500 }, "LossReport"),
        sample!(MemberSetAnnounce { reports: list(vec![signed_report(18), signed_report(19)]) }, "MemberSetAnnounce"),
        sample!(role_list(20), "RoleList"),
        sample!(RoleBallot { pool_id: h32(21), role_list_hash: h32(22) }, "RoleBallot"),
        sample!(PoolKeyGrant { pool_id: h32(23), recipient: addr(24), ephemeral_key: pk(25), nonce: bl(26, 12), ciphertext: bl(27, 48) }, "PoolKeyGrant"),
        sample!(MemberJoined { report: signed_report(28) }, "MemberJoined"),
        sample!(DirectoryLookup { address: addr(29) }, "DirectoryLookup"),
        sample!(DirectoryResult { found: true, address: addr(30), peer_id: bl(31, 38), multiaddrs: list(vec![bl(32, 20)]), mac: mac(33) }, "DirectoryResult"),
        sample!(TimeBeacon { pool_id: h32(34), pool_time_ms: 1_700_000_004_000 }, "TimeBeacon"),
        sample!(Heartbeat { pool_id: h32(35), seq: 99 }, "Heartbeat"),
        sample!(RoleChange { pool_id: h32(36), seq: 12, failed: addr(37), replacement: addr(38), role: 1 }, "RoleChange"),
        sample!(ReplicaUpdate { pool_id: h32(39), seq: 13, kind: 2, body: bl(40, 120) }, "ReplicaUpdate"),
        sample!(ReplicaAck { pool_id: h32(41), seq: 13 }, "ReplicaAck"),
        sample!(SessionHello { ephemeral_x25519: h32(42), device_cert: device_cert(43), issuer_cert: issuer_cert(44), transcript_signature: sig(45) }, "SessionHello"),
        sample!(pool_info(46), "PoolInfo"),
        sample!(AuditRecord { kind: 5, time_ms: 1_700_000_006_000, pool_id: h32(47), subject: addr(48), detail: bl(49, 60) }, "AuditRecord"),
        sample!(SyncBatch { pool_info: pool_info(50), from_height: 1, blocks: list(vec![block(51)]), audit: list(vec![AuditRecord { kind: 1, time_ms: 1_700_000_007_000, pool_id: h32(52), subject: addr(53), detail: bl(54, 10) }]) }, "SyncBatch"),
        sample!(SyncAck { pool_id: h32(55), up_to_height: 4 }, "SyncAck"),
        sample!(SyncComplete { pool_id: h32(56), final_height: 9 }, "SyncComplete"),
        sample!(DeviceHistory { txs: list(vec![signed_tx(57)]), decisions: list(vec![decision(58)]) }, "DeviceHistory"),
        sample!(EnrolRequest { challenge: h32(59), signing_key: pk(60), encryption_key: pk(61), attestation: 1, evidence: bl(62, 200) }, "EnrolRequest"),
        sample!(AttestationEvidence { sign_chain: list(vec![bl(80, 700), bl(81, 650), bl(82, 500)]), enc_chain: list(vec![bl(83, 690), bl(84, 650), bl(85, 500)]) }, "AttestationEvidence"),
        sample!(EnrolResponse { device_cert: device_cert(63), issuer_cert: issuer_cert(64), balance_cert: balance_cert(65) }, "EnrolResponse"),
        sample!(BalanceCertRequest { address: addr(66) }, "BalanceCertRequest"),
        sample!(BalanceCertResponse { balance_cert: balance_cert(67), issuer_cert: issuer_cert(68) }, "BalanceCertResponse"),
        sample!(CentralTxSubmit { tx: signed_tx(69) }, "CentralTxSubmit"),
        sample!(CentralTxReceipt { tx_id: h32(70), approved: false, reason: 6, balance_cert: balance_cert(71) }, "CentralTxReceipt"),
        sample!(ErrorMsg { code: 4, detail: bl(72, 30) }, "ErrorMsg"),
        sample!(envelope, "Envelope"),
    ]
}

/// One signed-looking envelope for every message type code of master 6.3 (code 12 is reserved).
/// The payload is the SSZ of the matching container sample.
pub fn envelopes() -> Vec<(String, Envelope)> {
    let samples = containers();
    crate::codes::MsgType::ALL
        .iter()
        .map(|t| {
            let name = t.name();
            let payload = samples.iter().find(|s| s.name == name).unwrap_or_else(|| panic!("no sample for {name}")).ssz.clone();
            let env = Envelope {
                msg_type: t.code(), version: ENVELOPE_VERSION, sender: addr(200), sent_ms: 1_700_000_100_000 + t.code() as u64,
                payload: ByteList::new(payload).expect("sample within limit"), signature: sig(t.code()),
            };
            (name, env)
        })
        .collect()
}

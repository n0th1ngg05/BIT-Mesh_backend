//! Every container of master blueprint section 6.2, with the same names, field order and limits.
use serde::Serialize;
use ssz_derive::{Decode, Encode};
use ssz_types::typenum::{U1024, U12, U128, U16384, U2048, U256, U4096, U64, U8, U1048576};

use crate::types::{Address, ByteList, Hash32, List, Mac6, PublicKeyBytes, SignatureBytes};

macro_rules! container {
    ($(#[$doc:meta])* $name:ident { $($(#[$fdoc:meta])* $field:ident : $ty:ty),* $(,)? }) => {
        $(#[$doc])*
        #[derive(Clone, Debug, PartialEq, Eq, Encode, Decode, Serialize)]
        pub struct $name { $($(#[$fdoc])* pub $field: $ty),* }
    };
}

container!(TxBody { nonce: u64, timestamp_ms: u64, sender: Address, receiver: Address, amount: u64 });
container!(SignedTx { body: TxBody, h2: Hash32, h3: SignatureBytes });
container!(TxRequest { tx: SignedTx, h1: Hash32 });
container!(ConsensusRequest { tx_id: Hash32, sender: Address });
container!(Vote { tx_id: Hash32, pool_id: Hash32, validator: Address, approve: bool, reason: u8 });
container!(SignedVote { vote: Vote, signature: SignatureBytes });
container!(Decision {
    seq: u64, pool_id: Hash32, tx: SignedTx, approved: bool, votes: List<SignedVote, U64>
});
container!(DecisionFetch { pool_id: Hash32, from_seq: u64, to_seq: u64 });
container!(Block {
    pool_id: Hash32, height: u64, prev_hash: Hash32, time_ms: u64, merkle_root: Hash32,
    decisions: List<Decision, U128>, signature: SignatureBytes
});
container!(BlockAck { pool_id: Hash32, height: u64, block_hash: Hash32 });
container!(IssuerCertificate {
    key_id: Hash32, public_key: PublicKeyBytes, valid_from_ms: u64, valid_until_ms: u64,
    root_signature: SignatureBytes
});
container!(DeviceCertificate {
    address: Address, signing_key: PublicKeyBytes, encryption_key: PublicKeyBytes, attestation: u8,
    issued_ms: u64, expires_ms: u64, issuer_key_id: Hash32, signature: SignatureBytes
});
container!(BalanceCertificate {
    address: Address, balance: u64, last_nonce: u64, issued_ms: u64, in_pool: bool,
    revoked: List<Address, U1024>, issuer_key_id: Hash32, signature: SignatureBytes
});
container!(PeerRtt { peer: Address, rtt_ms: u32, success_pct: u8 });
container!(CapabilityReport {
    device_cert: DeviceCertificate, issuer_cert: IssuerCertificate, balance_cert: BalanceCertificate,
    battery_pct: u8, bench_score: u32, rtts: List<PeerRtt, U64>, peer_id: ByteList<U64>,
    multiaddrs: List<ByteList<U128>, U8>, mac: Mac6
});
container!(
    /// A full signed `Envelope` (bytes) carrying a `CapabilityReport`.
    SignedReport { envelope_bytes: ByteList<U16384> }
);
container!(LossReport { lost_since_ms: u64 });
container!(MemberSetAnnounce { reports: List<SignedReport, U64> });
container!(
    /// Computed by every member, never sent on its own.
    RoleList {
        pool_id: Hash32, validators: List<Address, U64>, relayers: List<Address, U64>, primary: Address,
        backups: List<Address, U64>
    }
);
container!(RoleBallot { pool_id: Hash32, role_list_hash: Hash32 });
container!(PoolKeyGrant {
    pool_id: Hash32, recipient: Address, ephemeral_key: PublicKeyBytes, nonce: ByteList<U12>,
    ciphertext: ByteList<U64>
});
container!(MemberJoined { report: SignedReport });
container!(DirectoryLookup { address: Address });
container!(DirectoryResult {
    found: bool, address: Address, peer_id: ByteList<U64>, multiaddrs: List<ByteList<U128>, U8>, mac: Mac6
});
container!(TimeBeacon { pool_id: Hash32, pool_time_ms: u64 });
container!(Heartbeat { pool_id: Hash32, seq: u64 });
container!(RoleChange { pool_id: Hash32, seq: u64, failed: Address, replacement: Address, role: u8 });
container!(ReplicaUpdate { pool_id: Hash32, seq: u64, kind: u8, body: ByteList<U1048576> });
container!(ReplicaAck { pool_id: Hash32, seq: u64 });
container!(SessionHello {
    ephemeral_x25519: Hash32, device_cert: DeviceCertificate, issuer_cert: IssuerCertificate,
    transcript_signature: SignatureBytes
});
container!(
    /// `ballots` and `role_changes` hold complete signed Envelope bytes (RoleBallot, RoleChange).
    PoolInfo {
        pool_id: Hash32, formed_ms: u64, members: List<Address, U64>, roles: RoleList,
        ballots: List<ByteList<U2048>, U64>, role_changes: List<ByteList<U1024>, U64>
    }
);
container!(AuditRecord { kind: u8, time_ms: u64, pool_id: Hash32, subject: Address, detail: ByteList<U256> });
container!(SyncBatch {
    pool_info: PoolInfo, from_height: u64, blocks: List<Block, U64>, audit: List<AuditRecord, U4096>
});
container!(SyncAck { pool_id: Hash32, up_to_height: u64 });
container!(SyncComplete { pool_id: Hash32, final_height: u64 });
container!(DeviceHistory { txs: List<SignedTx, U4096>, decisions: List<Decision, U4096> });
container!(EnrolRequest {
    challenge: Hash32, signing_key: PublicKeyBytes, encryption_key: PublicKeyBytes, attestation: u8,
    evidence: ByteList<U16384>
});
// The content of `EnrolRequest.evidence` for attestation 1 or 2 (phase 9, decision 0007): the Android Key Attestation
// certificate chains of the signing key and of the encryption key, DER certificates, leaf first.
container!(AttestationEvidence { sign_chain: List<ByteList<U4096>, U8>, enc_chain: List<ByteList<U4096>, U8> });
container!(EnrolResponse {
    device_cert: DeviceCertificate, issuer_cert: IssuerCertificate, balance_cert: BalanceCertificate
});
container!(BalanceCertRequest { address: Address });
container!(BalanceCertResponse { balance_cert: BalanceCertificate, issuer_cert: IssuerCertificate });
container!(CentralTxSubmit { tx: SignedTx });
container!(CentralTxReceipt { tx_id: Hash32, approved: bool, reason: u8, balance_cert: BalanceCertificate });
container!(ErrorMsg { code: u16, detail: ByteList<U256> });

/// Builds the `EnrolRequest.evidence` bytes (SSZ `AttestationEvidence`) from two DER chains, leaf first. At most 8
/// certificates per chain, each at most 4096 bytes.
pub fn encode_attestation_evidence(sign_chain: Vec<Vec<u8>>, enc_chain: Vec<Vec<u8>>) -> Result<Vec<u8>, String> {
    use ssz::Encode as _;
    let chain = |name: &str, c: Vec<Vec<u8>>| -> Result<List<ByteList<U4096>, U8>, String> {
        let items = c.into_iter().map(|d| ByteList::new(d).map_err(|e| format!("{name}: {e}"))).collect::<Result<Vec<_>, _>>()?;
        List::new(items).map_err(|e| format!("{name}: {e}"))
    };
    Ok(AttestationEvidence { sign_chain: chain("sign_chain", sign_chain)?, enc_chain: chain("enc_chain", enc_chain)? }.as_ssz_bytes())
}

/// The two chains of `EnrolRequest.evidence`, or why it does not parse.
pub fn decode_attestation_evidence(bytes: &[u8]) -> Result<(Vec<Vec<u8>>, Vec<Vec<u8>>), String> {
    use ssz::Decode as _;
    let ev = AttestationEvidence::from_ssz_bytes(bytes).map_err(|e| format!("{e:?}"))?;
    let out = |c: &List<ByteList<U4096>, U8>| c.iter().map(|d| d.as_slice().to_vec()).collect::<Vec<_>>();
    Ok((out(&ev.sign_chain), out(&ev.enc_chain)))
}

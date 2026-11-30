# Phase 2: Core Rules Implementation Plan

> **For agentic workers:** use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans, task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** every protocol rule as pure, tested Rust: keys, certificates, proofs, secure-channel key
schedule, transaction checks, ledger, voting, election ranking and blocks. Python gets the verification
functions the central server needs, proven equal by vectors.
**Architecture:** pure crates (no I/O) per master section 4; Python verification in `bitmesh_contracts.crypto`.
**Spec:** `00-master-blueprint.md` sections 5, 6, 7, 8.2, 8.3, 8.4, 9.2.

## Global constraints
- Documentation: follow master section 14 after every task (reference documents) and at the end of the
  phase (`docs/build-log/phase-NN.md`, both READMEs, `modules.md`).
- Rule crates take parameters as structs built by the caller; they never read config files.
- Every proposal-based rule carries a `// [P-xx]` comment.
- Randomness only through an injected `rand::RngCore`; tests use a seeded RNG.

## Review focus
- High-S signature on otherwise valid data: rejected in Rust and Python.
- Transaction timestamp exactly at the epoch boundary (`…59_999` vs `…00_000` ms): epoch −1/0/+1 accepted, ±2 rejected.
- Two validators' votes with the same validator address in one certificate: counted once.
- Vote from a non-validator (ordinary member) in a certificate: ignored and certificate fails if the remaining yes < A.
- Ledger receiving decision seq 7 when it holds 5: reports gap 6, applies nothing until 6 arrives.

---

### Task 1: Key store and signatures

**Files:** `node/crates/auth/src/{lib.rs,keys.rs,sign.rs,envelope.rs}`, `node/crates/auth/src/standins/{mod.rs,software.rs}`,
tests in `node/crates/auth/tests/keys.rs`.

**Interfaces (produces):**
- `KeyStore` trait exactly as master 11.1; `Attestation` enum (0,1,2).
- `standins::SoftwareKeyStore::generate(rng: &mut impl RngCore) -> Self`; `::from_secrets(sign: [u8;32], enc: [u8;32]) -> Self`
  (attestation `Simulated`). Module doc comment: "testbench stand-in, P-39; never used in production".
- `pub fn verify(pk: &PublicKeyBytes, domain: &str, ssz: &[u8], sig: &SignatureBytes) -> bool` (rejects high-S).
- `pub fn seal_envelope(ks: &dyn KeyStore, msg_type: MsgType, sent_ms: u64, payload: Vec<u8>) -> Envelope`;
  `pub fn open_envelope(env: &Envelope, sender_key: &PublicKeyBytes) -> Result<(), AuthError>`.

- [ ] **Step 1: Failing tests:** sign/verify round trip; wrong domain fails; flipped byte fails; high-S
  variant of a valid signature fails; address equals `ids::address_from_key`; sealed envelope opens; tampered
  payload fails.
- [ ] **Step 2:** `cargo test -p bitmesh-auth` → FAIL. **Step 3:** Implement with `p256` (RFC 6979 signing, normalise low-S).
- [ ] **Step 4:** → PASS. **Step 5:** Commit `feat(auth): key store, signatures, envelopes`.

### Task 2: Certificates

**Files:** `node/crates/auth/src/certs.rs`, `node/crates/auth/src/standins/test_issuer.rs`, tests `certs.rs`.

**Interfaces:**
- `pub struct TrustAnchor { root_key: PublicKeyBytes }`.
- `pub fn verify_issuer(anchor, &IssuerCertificate, now_ms) -> Result<(), CertError>`.
- `pub fn verify_device(anchor, &IssuerCertificate, &DeviceCertificate, revoked: &HashSet<Address>, now_ms) -> Result<(), CertError>`.
- `pub fn verify_balance(anchor, &IssuerCertificate, &BalanceCertificate, &DeviceCertificate) -> Result<(), CertError>`.
- `standins::TestIssuer::new(rng) -> Self`; `.issuer_cert(valid_from, valid_until)`; `.device_cert(&dyn KeyStore, issued, expires)`;
  `.balance_cert(addr, balance, last_nonce, issued, in_pool, revoked)` (tests and testbench only).
- `CertError` variants: `BadSignature`, `Expired`, `NotYetValid`, `Revoked`, `WrongIssuer`, `AddressMismatch`.

- [ ] **Step 1: Failing tests:** valid chain passes; each `CertError` variant is produced by a matching
  broken input; balance certificate for a different address → `AddressMismatch`; issuer valid window edges inclusive.
- [ ] **Steps 2–4:** fail → implement → pass. **Step 5:** Commit `feat(auth): certificate verification`.

### Task 3: Proofs, pool key and channel key schedule

**Files:** `node/crates/auth/src/{proofs.rs,pool_key.rs,channel.rs}`, tests `proofs.rs`, `channel.rs`.

**Interfaces:**
- `pub fn epoch_of(time_ms: u64, rotation_s: u64) -> u64`
- `pub fn epoch_key(pool_key: &[u8;32], pool_id: &Hash32, epoch: u64) -> [u8;32]`
- `pub fn make_h1(mac_key: &[u8;32], body: &TxBody) -> Hash32`; `make_h2(pool_key, pool_id, body, rotation_s) -> Hash32`;
  `make_h3(ks: &dyn KeyStore, body) -> SignatureBytes`
- `pub fn check_h1(...) -> bool`; `pub fn check_h2(pool_key, pool_id, body, now_ms, rotation_s, tolerance: u64) -> bool`;
  `pub fn check_h3(sender_key, body, sig) -> bool`
- `pub fn seal_pool_key(rng, pool_key, pool_id, recipient: Address, recipient_enc_key) -> PoolKeyGrant`;
  `pub fn open_pool_key(ks: &dyn KeyStore, grant: &PoolKeyGrant) -> Result<[u8;32], AuthError>`
- `pub struct ChannelKeys { send: [u8;32], recv: [u8;32], mac: [u8;32] }`;
  `pub fn derive_channel_keys(secret: [u8;32], transcript: &[u8], initiator: bool) -> ChannelKeys`;
  `pub fn rekey(key: &[u8;32]) -> [u8;32]`;
  `pub struct FrameCipher` with `encrypt(&mut self, plaintext) -> Vec<u8>` / `decrypt(&mut self, ciphertext) -> Result<Vec<u8>, AuthError>`,
  counting messages and rekeying after `rekey_messages` (time-based rekey is triggered by the caller via `force_rekey()`).

- [ ] **Step 1: Failing tests:** h2 accepted at epochs −1, 0, +1 and rejected at ±2 (use boundary
  timestamps); h1 with another session's key fails; grant opens only for its recipient; both sides of a
  simulated handshake derive mirrored keys (`a.send == b.recv`, `a.mac == b.mac`); a replayed or reordered
  ciphertext fails; after `rekey_messages` frames both sides still decrypt.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(auth): proofs, pool key grants, channel key schedule`.

### Task 4: Transactions

**Files:** `node/crates/transaction/src/{lib.rs,build.rs,check.rs}`, tests `node/crates/transaction/tests/check.rs`.

**Interfaces:**
- `pub fn build_tx(ks: &dyn KeyStore, receiver: Address, amount: u64, nonce: u64, now_ms: u64, pool: Option<(&[u8;32], &Hash32)>, rotation_s: u64) -> SignedTx`
  (`pool = None` → h2 is zero, for central mode).
- `pub struct StatelessParams { max_offset_ms: u64, rotation_s: u64, epoch_tolerance: u64 }`
- `pub fn check_stateless(tx: &SignedTx, sender_cert: &DeviceCertificate, pool: Option<(&[u8;32], &Hash32)>, now_ms: u64, p: &StatelessParams) -> Result<(), Reason>`
  checking in master 8.3 order: h3, h2 (if pool), timestamp, sender ≠ receiver, amount > 0.
  (h1 is checked by the network layer, which owns session keys.)

- [ ] **Step 1: Failing tests:** one test per reason code 1, 2, 8, 11, 12 with only that defect; valid
  pool and central transactions pass; check order: a tx with bad h3 and zero amount returns `BadSignature`.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(transaction): build and stateless checks`.

### Task 5: Consensus: sizes, scoring, ranking, tally

**Files:** `node/crates/consensus/src/{lib.rs,sizes.rs,election.rs,tally.rs,certificate.rs}`, tests per file.

**Interfaces:**
- `pub struct RoleParams { validator_percent, relayer_percent, backup_percent, min_validators, approval_exceed_percent, min_battery_stand, min_battery_role, testbench_small: bool }`
- `pub fn role_sizes(n: usize, p: &RoleParams) -> RoleSizes { v, r, b, approvals }`
- `pub struct Weights { reliability, processing, battery, security, security_tee, security_strongbox }`
- `pub struct Candidate { address, report: CapabilityReport }`
- `pub fn rank(candidates: &[Candidate], pool_id: &Hash32, w: &Weights, p: &RoleParams) -> Vec<Ranked>` (score, eligibility flags)
- `pub fn assign_roles(ranked: &[Ranked], sizes: &RoleSizes, rtts: &RttMatrix) -> RoleList`; `pub fn standby(ranked, roles) -> Vec<Address>`
- `pub fn role_list_hash(&RoleList) -> Hash32`
- `pub struct Tally` with `new(tx_id, validators: &[Address], approvals: usize)`, `add(&SignedVote, validator_key) -> TallyState`
  (`Pending | Approved | Rejected`), `finish_at_deadline() -> TallyState`, `votes() -> Vec<SignedVote>`.
- `pub fn verify_vote_certificate(d: &Decision, roles: &RoleList, keys: &HashMap<Address, PublicKeyBytes>, approvals: usize) -> Result<bool /*approved*/, ConsensusError>`

- [ ] **Step 1: Failing tests:**
  ```rust
  assert_eq!(role_sizes(50,&prod).v, 15); assert_eq!(role_sizes(50,&prod).approvals, 11);
  assert_eq!(role_sizes(100,&prod).approvals, 22); assert_eq!(role_sizes(10,&prod).v, 4);
  assert_eq!(role_sizes(10,&prod).approvals, 3);  assert_eq!(role_sizes(50,&prod).r, 10);
  assert_eq!(role_sizes(50,&prod).b, 5);          assert_eq!(role_sizes(5,&testbench_small).v, 2);
  ```
  plus: ranking deterministic regardless of input order; battery below stand threshold never validator;
  below role threshold excluded from standby; primary = relayer with lowest median RTT; tally approves at
  the A-th distinct yes, rejects as soon as no > V − A, ignores duplicate validators and non-validators;
  certificate verification recomputes the outcome and rejects a decision whose `approved` flag disagrees.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(consensus): sizes, election ranking, tally, certificates`.

### Task 6: Ledger

**Files:** `node/crates/ledger/src/{lib.rs,ledger.rs}`, tests `ledger.rs`.

**Interfaces:**
- `pub struct LedgerParams { offline_cap: u64 }`
- `pub struct Ledger` with `seed(&[(Address, BalanceCertificate)])` (newest by `issued_ms` wins),
  `check_vote(&SignedTx) -> Result<(), Reason>` (reasons 4, 5, 6, 7, 9 in master 8.3 order),
  `reserve(&SignedTx)`, `apply(&Decision) -> Result<ApplyOutcome, LedgerError>` (`Applied | Released | Gap{missing_from} | Duplicate`),
  `account(&Address) -> Option<AccountState>`, `next_seq() -> u64`.

- [ ] **Step 1: Failing tests:** seeding picks the newest certificate; second tx from same sender while one
  pending → `PendingExists`; nonce skip → `BadNonce`; cap exceeded across two approved txs → `OverOfflineCap`;
  approved decision moves money and clears pending; rejected decision only clears pending; seq gap reported;
  same decision twice → `Duplicate`, balances unchanged.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(ledger): pool ledger with reservations`.

### Task 7: Blocks

**Files:** `node/crates/ledger/src/blocks.rs`, tests `blocks.rs`.

**Interfaces:** `pub struct BlockBuilder` with `new(pool_id, interval_ms, max_decisions)`, `push(Decision)`,
`due(now_ms) -> bool`, `build(ks: &dyn KeyStore, now_ms, prev: &Block?) -> Option<Block>` (none if empty);
`pub fn verify_block(b: &Block, prev_hash: &Hash32, primary_key: &PublicKeyBytes) -> Result<(), LedgerError>`.

- [ ] **Step 1: Failing tests:** no block when empty; block due at 100 decisions or interval; heights
  consecutive; prev hash linkage checked; altered decision breaks Merkle check.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(ledger): blocks`.

### Task 8: Python verification and phase 2 vectors

**Files:** `contracts/python/bitmesh_contracts/crypto.py`, extend `gen_vectors.rs` to write
`contracts/test-vectors/phase2.json`, `tests/test_vectors_phase2.py`.

**Interfaces (Python):** `verify(pk: bytes, domain: str, ssz: bytes, sig: bytes) -> bool`;
`sign(private_key, domain, ssz) -> bytes` (64-byte r‖s, low-S); `verify_issuer/verify_device/verify_balance`
(same rules as Task 2); `check_h3`; `verify_block`; `verify_vote_certificate`; `role_sizes`;
`merkle_root`. Built on `cryptography` (convert DER ↔ r‖s; normalise S).

Vectors: signatures (valid, high-S, wrong domain), certificate chains (valid + each error), h2 at epoch
edges (Python verifies via HKDF/HMAC from `cryptography`), role sizes for N = 3…100, a vote certificate,
a block.

- [ ] **Step 1:** Python tests asserting every vector's expected result. Rust test: vectors current.
- [ ] **Steps 2–4.** **Step 5:** Update `modules.md` statuses; commit `feat: python verification and phase 2 vectors`.

**Phase done when:** the phase build log and README updates (master 14.2) are committed, master section 13 holds and every rule above has a passing test in its owning crate.

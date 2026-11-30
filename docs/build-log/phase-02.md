# Phase 2 build log: core rules

Plan: `docs/blueprints/02-core-rules.md`. Built 2026-12-01. Status: **done, waiting for Humza's go-ahead for phase 3**.

## What was built
- `bitmesh-auth`: key store trait with software and test-issuer stand-ins, signatures (low-S only), envelope sealing,
  certificate chain checks, proofs H1/H2/H3, pool key grants, secure-channel key schedule (`docs/reference/security.md`).
- `bitmesh-transaction`: `build_tx` and the stateless checks (`docs/reference/node.md`).
- `bitmesh-consensus`: role sizes, scoring and ranking, role assignment, stand-by list, tally, vote certificates.
- `bitmesh-ledger`: accounts seeded from balance certificates, vote checks, reservations, applying decisions, blocks.
- `bitmesh_contracts/crypto.py`: Python verification of the same rules, and `contracts/test-vectors/phase2.json`
  (179 cases) written by Rust and read by Python (`docs/reference/contracts.md`).

## Commits (oldest first)
| Commit | Task |
|---|---|
| e7d44b8 | Task 1: key store, signatures, envelopes |
| 53ccd23 | Task 2: certificate verification |
| 3c415c0 | Task 3: proofs, pool key grants, channel key schedule |
| d13890f | Task 4: transaction build and stateless checks |
| 1e9b2d7 | Task 5: consensus sizes, election ranking, tally, certificates |
| 260f7e3 | Task 6: pool ledger with reservations |
| df0c3d6 | Task 7: blocks |
| 6a70d9e | Task 8: Python verification and phase 2 vectors |

## Test results (final run, 2026-12-01)
| Command (from `app/backend`) | Result |
|---|---|
| `cargo test --workspace` | 138 passed, 0 failed (auth 38, transaction 11, consensus 30, ledger 27, contracts 17, config/mode 13, app vectors 2) |
| `python -m pytest` | 374 passed (183 of them are the phase 2 vectors) |
| `python tools/check_deps.py` | `check_deps: ok` |

Review-focus cases of the plan, each with a passing test: high-S signature rejected in Rust (`auth/tests/keys.rs`) and
Python (`test_high_s_is_rejected_in_python`, vector `sign/high_s`); H2 accepted at epochs ±1 and refused at ±2 on the
first and last millisecond (Rust `auth/tests/proofs.rs`, vectors `h2/epoch…`); a validator voting several times counts
once (tally and certificate); votes from non-validators are ignored and the certificate fails when the remaining yes
votes are below A; a decision with seq 7 while the ledger holds 5 reports a gap from 6 and applies nothing.

## Rulings the builder made (the blueprint is silent or ambiguous; Humza and the team should review)
1. **Issuer window is checked at the leaf's `issued_ms`**, not at now: issuer certificates last 30 days, device
   certificates 365 days. Consequence: a leaf certificate stays valid after its issuer certificate expires, until the leaf
   itself expires or is revoked. Only `verify_issuer` checks its window against now. (OPEN-045)
2. `check_h2` takes `rotation_s` and `tolerance` besides the blueprint's arguments (they are needed and come from config).
3. `agree` (key agreement) returns the raw 32-byte x coordinate; key derivation happens in the callers.
4. **Consensus** (OPEN-046): reliability of a node = mean over peers' reports about it of `success_pct/100 × (1 − rtt/max_rtt)`,
   no reports = 0; a simulated device scores like the TEE level, unknown attestation scores 0; median RTT is the lower median,
   and a relayer nobody measured counts as worst; eligibility needs battery at or above both thresholds; `assign_roles`
   returns `NotEnoughEligible` unless V + 1 members are eligible; fewer relayers than R are allowed, with backups kept
   below the relayer count; the tally records late votes but keeps its first outcome; a tally does not check the pool id
   (the validator list belongs to one pool), the certificate check does.
5. **Ledger** (OPEN-047): check order is unknown account (9), nonce (4), pending (5), balance (6), cap (7); a competing
   transaction with the same next nonce fails with 5, a later nonce with 4; an approved decision the state cannot honour
   is a `LedgerError`, changes nothing and does not use the seq; seeding with a newer certificate keeps session spending
   and the pending mark; decisions must arrive in seq order starting at 1.
6. **Blocks** (OPEN-044): `block_hash` = SHA-256 of the SSZ of the whole signed block; the first block has height 1 and an
   all-zero `prev_hash`; `BlockBuilder::new` takes a fourth argument `start_ms` because the interval needs a start; the
   Merkle leaves are `SHA-256(SSZ(decision))` in block order.
7. The phase 2 vector generator lives in the app crate (`gen_phase2_vectors`), not in contracts, because contracts may not
   depend on the rule crates. `TestIssuer::from_secrets` was added so vectors do not depend on a random generator.

## Deviations
None from master sections 3–12, message definitions, settings keys or layout. Items 1–7 fill gaps; none changes a locked item.

## Process notes
- Tasks 5, 6, 7: the tests were written and run first and failed (missing items) before the implementation. In Task 6 one
  of my tests was wrong (a nonce-6 transaction fails with BadNonce, not PendingExists); the test was corrected, not the code.
- Task 8: `crypto.py` was written before its test file, so there was no clean first red run; the first run of the vector tests
  failed 29 cases because `from __future__ import annotations` breaks remerkleable containers (same cause as in
  `envelope.py` in phase 1). The import was removed and all 183 pass. The vectors themselves were checked from the Rust
  side first (generation panics if Rust disagrees with a written `expect`).
- Tasks 1–4 were built before the session's context was compacted; this log relies on their commits and tests, which pass.
- No fresh whole-branch review has been run yet; the plan and the executing-plans process call for one. Suggested before phase 3 starts.
- Commits use the identity `BIT-Mesh-builder`; nothing was pushed.

## Known limits
- The scoring uses `f64`. Rust does not fuse or reorder float operations, so every Rust node computes the same ranking;
  a port to another language would have to reproduce the order of operations (members are processed in address order).
- Python verifies only; it has no ranking, role assignment, ledger, pool key grants or channel key schedule.
- The hardware-backed key store (Android Keystore/StrongBox) is not started; all keys are software stand-ins.
- What a pool does when too few members are eligible, and how a replica that cannot apply a certified decision recovers,
  is not specified (OPEN-046, OPEN-047); the code only reports the error.

# Phase 9: Attestation and Production Enrolment Implementation Plan

> **For agentic workers:** use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans, task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** production enrolment: the central server verifies Android Key Attestation for both device keys
before issuing certificates; production nodes run end to end on phones.
**Architecture:** `central/processing/attestation.py` replaces the `NotBuilt` stub from phase 3 task 3;
the Android side supplies certificate chains generated with the central challenge.
**Spec:** master 6.2 (EnrolRequest), 7.4, 8.5, 11.2; proposals P-20, P-28, P-32/33.
**New dependency:** `pyasn1` + `pyasn1-modules` for the Key Description extension.

## Global constraints
- Documentation: follow master section 14 after every task (reference documents) and at the end of the
  phase (`docs/build-log/phase-NN.md`, both READMEs, `modules.md`).
- Evidence format (`EnrolRequest.evidence`): SSZ `AttestationEvidence { sign_chain: List[BL[4096], 8], enc_chain: List[BL[4096], 8] }`
  (DER certificates, leaf first). Add this container to master 6.2 through a decision record in Task 1.
- Google hardware attestation root certificates are pinned in `central/processing/attestation_roots/` (PEM files);
  updating them is an operator task documented in the backend README.
- Production refuses attestation 0 in every path.

## Review focus
- Chain with a valid structure but a non-Google root: rejected.
- Valid chain whose challenge differs from the issued one: rejected.
- Key Description says `Software` security level: rejected.
- Leaf public key not equal to `signing_key` in the request: rejected.
- Device certificate revoked in Google's revocation status list: rejected (list file refreshed by the operator; age shown in `/api/central/status`).

---

### Task 1: Evidence container (decision record)

**Files:** `docs/decisions/NNNN-attestation-evidence.md`, master 6.2 + `contracts/schema/messages.md`,
Rust and Python contracts, vectors.

- [ ] Steps: failing round-trip tests → add container in both languages → regenerate vectors → pass → commit
  `feat(contracts): attestation evidence`.

### Task 2: Chain verification

**Files:** `central/processing/attestation.py`, tests with recorded real chains from an emulator and a
StrongBox phone (stored under `tests/fixtures/attestation/`, no personal data) plus synthetic bad chains.

**Interfaces:** `verify_attestation(req: EnrolRequest, challenge: bytes, now_ms) -> AttestationResult{level: 1|2}`:
chain signatures and validity, pinned root, revocation list, Key Description: challenge, security level
(TEE → 1, StrongBox → 2), purpose (sign / agree), algorithm EC P-256, leaf key equals request key; both chains.

- [ ] **Step 1:** Failing tests for each Review focus item plus a valid TEE and StrongBox chain.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(central): android key attestation`.

### Task 3: Android enrolment path

**Files:** `KeyStoreProvider.kt` (`generateForEnrolment(challenge)`), `node/crates/app` enrolment path passing evidence through FFI, tests.

- [ ] **Step 1:** Failing instrumented test: production-mode enrolment against a central server in production
  mode with pinned test roots (emulator roots in a test-only root folder selected by `BITMESH_ATTESTATION_ROOTS`, which production config forbids pointing at test roots).
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(android): production enrolment`.

### Task 4: Production root key handling

**Files:** `central/records/keys.py` (offline root import/export commands), README section.

**Interfaces:** CLI `bitmesh-central keys create-root --out <dir>` (run on an offline machine),
`bitmesh-central keys issue --root <dir>` producing the issuer key and certificate to install on the server;
the app ships `root.pub` as `BITMESH_CENTRAL_ROOT_PUB` content.

- [ ] Steps: failing tests for the CLI → implement → pass → commit `feat(central): offline root key workflow`. Update `modules.md`.

**Phase done when:** the phase build log and README updates (master 14.2) are committed, a phone in production mode enrols with real attestation and transacts in central mode
against a production-mode central server.

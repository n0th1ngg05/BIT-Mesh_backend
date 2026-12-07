# Phase 9 build log: attestation and production enrolment

Plan: `docs/blueprints/09-attestation.md`, decision 0007 (evidence format). Built 2026-12-08. Status: **built and unit-tested; never run with a real phone or a real attestation chain.**

## What was built
- Task 1, evidence container: `AttestationEvidence` (two DER chains) in Rust and Python contracts, vectors regenerated (`122e825`).
- Task 2, chain verification: `central/processing/attestation.py` (`AttestationVerifier`), wired into `EnrolmentService`; `/health` shows `attestation: {roots, revocation_age_s}`, the dashboard status passes it through; `BITMESH_ATTESTATION_ROOTS` (testbench only) and `BITMESH_ATTESTATION_STATUS` (`ae60286`).
- Task 3, production enrolment path: `KeyStore::enrolment_proof` (auth), `enrol` sends the proof's challenge and evidence instead of a new challenge, FFI callbacks `enrolment_challenge` / `enrolment_evidence`, helpers `attestation_evidence` and `fetch_enrol_challenge`; Kotlin `KeyStoreProvider.generateForEnrolment`, `EnrolmentPolicy`, `NodeService` wiring (`55583fb`, `927cf3a`). The commit `927cf3a` also fixes a bug found by compiling the generated Kotlin: the FFI error field `message` clashed with `Throwable.message`; it is now `detail`.
- Task 4, offline root key workflow: `bitmesh-central keys create-root` / `keys issue`, and a production central that needs only `root.pub` plus installed issuer files.

## Tests that ran
| Command | Result |
|---|---|
| `pytest tests/central tests/dashboard` (with Postgres) | 385 passed |
| `cargo test -p bitmesh-auth -p bitmesh-sync -p bitmesh-contracts -p bitmesh-ffi` | all passed (sync central_link 12, ffi adapters 14) |
| `cargo test -p bitmesh-app --test platform` | 11 passed |
| Kotlin: generated bindings + `app/android` main sources with `kotlinc` against `android.jar`, a JNA stub and an androidx stub | compiled, no errors |
| Kotlin: `EnrolmentPolicyTest` (4 tests) on the JVM through a small runner | 4 passed |

## Not done / not verified
- No real Google root certificates (network blocked): `attestation_roots/` is empty, so hardware enrolment is refused until the operator pins them.
- No recorded device chains: the verifier is tested with synthetic chains only (OPEN-105).
- No phone ran the enrolment; the Android code has not been built with Gradle (OPEN-104, OPEN-107).
- The phase 9 done condition (a production-mode phone enrols with real attestation and transacts against production central) is **not met**.

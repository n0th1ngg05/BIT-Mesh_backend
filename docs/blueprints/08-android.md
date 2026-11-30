# Phase 8: Android Node Implementation Plan

> **For agentic workers:** use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans, task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** the Rust node runs on Android phones as a library inside an Android service, with keys in the
Android keystore, so the user-facing app can embed it.
**Architecture:** `bitmesh-ffi` exposes `bitmesh_app` through UniFFI; Kotlin implements the `KeyStore`
callback with Android keystore keys; an Android library module `node/android` packages the native
libraries, generated bindings and a foreground `NodeService`. The user-facing app itself is out of scope.
**Spec:** master sections 2, 3, 4, 7, 11.1, 12; proposals P-19, P-20, P-21, P-23, P-29 (minimum Android 12).

## Global constraints
- Documentation: follow master section 14 after every task (reference documents) and at the end of the
  phase (`docs/build-log/phase-NN.md`, both READMEs, `modules.md`).
- Minimum SDK 31; ABIs `arm64-v8a` (devices) and `x86_64` (emulator).
- Private keys never leave the keystore. Signing key: `PURPOSE_SIGN`, EC P-256, SHA-256, StrongBox when
  available else TEE. Encryption key: `PURPOSE_AGREE_KEY`, EC P-256.
- Keystore signatures are DER: convert to 64-byte `r‖s` and normalise to low-S before returning to Rust.
- Phones may run either mode; testbench on a phone still uses the Android keystore (real keys, attestation level reported).
- No UI beyond a debug notification; the app team builds screens.

## Review focus
- Device without StrongBox: falls back to TEE and reports attestation 1.
- App killed by the system: the service restarts and the runtime resumes from its SQLite data.
- Battery saver / Doze: health checks continue at the configured interval while the foreground service runs; document the limit if the OS delays them.
- Signing called from many Rust tasks at once: the Kotlin callback is thread-safe.
- Device without hardware-backed key support: enrolment refused with a clear message.

---

### Task 1: Runtime library API

**Files:** `node/crates/app/src/lib.rs` (public API), tests.

**Interfaces:** `pub struct NodeConfigInput { mode, config_dir_contents: Vec<(String,String)>, data_dir, central_url, dashboard_url, root_pub: Option<Vec<u8>>, listen_port }`;
`pub fn start_node(input, deps: PlatformDeps) -> Result<NodeHandle>`; `NodeHandle::{stop, submit_tx, status, recent_txs}`;
`PlatformDeps { keys: Arc<dyn KeyStore>, battery: Arc<dyn BatteryInfo>, telemetry: Arc<dyn TelemetrySink> }`;
`trait BatteryInfo { fn percent(&self) -> u8; }`. The laptop launcher is refactored to use the same API.

- [ ] **Step 1:** Failing tests: launcher still passes all phase 4–7 tests through the new API; config can be passed as strings (Android assets).
- [ ] **Steps 2–4.** **Step 5:** Commit `refactor(app): platform-neutral runtime api`.

### Task 2: FFI crate

**Files:** `node/crates/ffi/{Cargo.toml,src/lib.rs,uniffi.toml}`, tests.

**Interfaces (UniFFI):** callback interfaces `AndroidKeyStore { address, signing_key, encryption_key, attestation, sign(domain, ssz), agree(peer) }`,
`AndroidBattery { percent }`, `TelemetryListener { on_event(json) }`; objects `BitmeshNode` with `start(config)`, `stop()`,
`submit_tx(receiver_hex, amount) -> TxOutcome`, `status() -> NodeStatus` (records); errors as a UniFFI enum.
Adapters wrap callbacks into `KeyStore` etc. Update `tools/check_deps.py` (`bitmesh-ffi` row of master 4).

- [ ] **Step 1:** Failing Rust tests: adapter around a fake callback signs and verifies; panics in callbacks become errors, not crashes.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(ffi): uniffi bindings`.

### Task 3: Android library module and build

**Files:** `node/android/{settings.gradle.kts,build.gradle.kts,bitmesh-node/build.gradle.kts,bitmesh-node/src/main/AndroidManifest.xml}`,
`node/android/scripts/build-native.sh` (`cargo ndk -t arm64-v8a -t x86_64 build --release -p bitmesh-ffi`, then
`uniffi-bindgen generate` into `src/main/java`), config files copied into `src/main/assets/config/`.

- [ ] **Step 1:** Failing check: `./gradlew :bitmesh-node:assembleRelease` fails (module missing).
- [ ] **Step 2–3:** create module and script. **Step 4:** build produces an AAR containing both ABIs and the generated Kotlin.
- [ ] **Step 5:** Commit `build(android): library module`.

### Task 4: Android keystore provider

**Files:** `node/android/bitmesh-node/src/main/java/org/bitmesh/node/KeyStoreProvider.kt`, instrumented tests `src/androidTest/...`.

**Interfaces:** `class KeyStoreProvider(context): AndroidKeyStore` — creates aliases `bitmesh.sign` and `bitmesh.enc`
on first use; `attestation()` = 2 if StrongBox-backed else 1 (checked with `KeyInfo.securityLevel`);
`attestationChain(challenge: ByteArray): List<ByteArray>` (used in phase 9; set `setAttestationChallenge`
when generating keys at enrolment; regenerate keys only on re-enrolment).

- [ ] **Step 1:** Failing instrumented tests (emulator API 31+): sign → Rust verifier (through FFI) accepts; low-S
  enforced; agree() matches a Rust-side ECDH with the public key; keys survive app restart.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(android): keystore provider`.

### Task 5: Node service

**Files:** `.../NodeService.kt`, `.../BatteryProvider.kt`, `.../BitmeshClient.kt` (bound-service API for the app), tests.

**Interfaces:** foreground service type `connectedDevice`; `BitmeshClient.start(mode, centralUrl, dashboardUrl)`,
`submit(receiver, amount)`, `status(): Flow<NodeStatus>`; acquires a Wi-Fi multicast lock (mDNS) while running;
restarts the runtime after process death from the stored data folder.

- [ ] **Step 1:** Failing instrumented tests: service starts and reports `CENTRAL` against a testbench central on the host
  (`10.0.2.2:8100` on the emulator); stop/start resumes; submit in central mode succeeds after a test credit.
- [ ] **Steps 2–4.** **Step 5:** Commit `feat(android): node service`.

### Task 6: Mixed pool check (manual, recorded)

Two or more phones in testbench mode on the same Wi-Fi as a laptop launcher with 8 simulated nodes;
outage via conditions (phones honour conditions polled from the dashboard); pool forms with phones as members;
transactions phone↔simulated node approved. Record results in `docs/design/YYYY-MM-DD-android-mixed-pool.md`.

- [ ] Run, record, commit `docs: android mixed-pool check`. Update `modules.md`.

**Phase done when:** the phase build log and README updates (master 14.2) are committed, master 13 holds, the AAR builds, instrumented tests pass on an API 31+ emulator and one real phone.

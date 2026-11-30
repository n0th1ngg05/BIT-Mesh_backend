# Phase 11: Local Connectivity on Android Implementation Plan

> **For agentic workers:** use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans, task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** phones find a shared local network during an outage in the order of proposal P-00a: surviving
Wi-Fi, then a member-hosted hotspot or Wi-Fi Direct group, then relays.
**Architecture:** a Kotlin `ConnectivityManager` in `node/android` chooses and joins a network, then reports
the active interface to the runtime; libp2p runs unchanged over whatever IP network results.
**Spec:** proposal P-00a, concern C-08; master 8.1 (PROBING/GATHERING), 11.1.

## Global constraints
- Documentation: follow master section 14 after every task (reference documents) and at the end of the
  phase (`docs/build-log/phase-NN.md`, both READMEs, `modules.md`).
- The runtime never depends on which local network is used.
- Joining a network created by another member uses `WifiNetworkSpecifier` (user approval prompt is
  expected on Android 12+; the app must explain it).
- Hosting: `WifiManager.startLocalOnlyHotspot`; Wi-Fi Direct: `WifiP2pManager` group owner.
- Group size limits observed on test devices are recorded, not assumed.

## Review focus
- Two phones both decide to host at once: the one with the lower address keeps hosting; the other joins it.
- Host phone leaves: members fall back to the next option within one probe period.
- Location / nearby-devices permission denied: clear status shown; relay-only mode continues if a relay is attached.
- Phone already on a working Wi-Fi without internet: stays on it; no hotspot is created.

---

### Task 1: Connectivity state reporting

**Files:** `.../ConnectivityWatcher.kt`, FFI method `report_connectivity(kind, ssid_hash)`, runtime telemetry field, tests.

- [ ] Steps: failing tests (fake network callbacks) → implement → pass → commit `feat(android): connectivity reporting`.

### Task 2: Hosting and joining

**Files:** `.../LocalNetworkManager.kt`, tests.

**Interfaces:** `ensureLocalNetwork(): LocalNetwork` — keep current Wi-Fi if peers are discoverable within 15 s;
else discover hosts advertising a BIT-Mesh service over Wi-Fi Direct service discovery
(`_bitmesh._tcp`, TXT: address prefix, member count); join the best (most members; tie → lowest address);
if none within 30 s, host (Wi-Fi Direct group owner, falling back to local-only hotspot) and advertise.

- [ ] Steps: failing unit tests for the decision logic (pure Kotlin) → implement → instrumented test on two
  devices → commit `feat(android): local network hosting and joining`.

### Task 3: Field checklist and limits

**Files:** `docs/design/YYYY-MM-DD-local-network-field-checklist.md`: permissions, battery impact, observed
group sizes per device model, recovery times, and the steps to run a production pool on site.

- [ ] Run with available phones; record; commit `docs: local network field checklist`. Update `modules.md`.

**Phase done when:** the phase build log and README updates (master 14.2) are committed, phones without any pre-existing Wi-Fi form a pool through a member-hosted network and
complete transactions, and the checklist records the measured limits.

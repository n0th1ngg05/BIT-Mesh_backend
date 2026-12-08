# Phase 11 build log: local connectivity on Android

Plan: `docs/blueprints/11-local-transports.md`. Built 2026-12-08. Status: **Rust side tested on the host; Android code compiled against SDK stubs and its pure logic unit-tested on a JVM; nothing ran on a phone.**

## What was built
- Task 1, connectivity: `bitmesh_app::connectivity` and `NodeHandle::report_connectivity` (kind, SSID hash), FFI `report_connectivity`, status fields (`dd244a4`). Android `ConnectivityLogic.kt` (network ranking and reporter) and `ConnectivityWatcher.kt` (registers a network callback and reports).
- Task 2, local network: `LocalNetworkPlanner.kt` (decision logic, 10 tests written first) and `LocalNetworkManager.kt` (Wi-Fi Direct group and `_bitmesh._tcp` DNS-SD, local-only hotspot fallback, hotspot join by network specifier, permission check). Wired into `NodeService` (`localNetwork` state flow, reports to the node).
- Manifest: Wi-Fi state/network permissions, location (up to API 32) and NEARBY_WIFI_DEVICES.
- Field procedure: `docs/design/2026-12-08-local-network-field-checklist.md` (measurements not performed). Open item OPEN-113.

## Tests that ran
- Rust `app/tests/connectivity.rs` (committed earlier), JVM: `ConnectivityLogicTest` 5, `LocalNetworkPlannerTest` 10, `RelayBleLogicTest` 6, all passing. Kotlin compiled against `android.jar` (API 31/32) with regenerated bindings.

## Not done / not verified
- `LocalNetworkManager` and the Android service wiring have no tests and never ran; Wi-Fi Direct, hotspot, discovery and joins are untested.
- Connectivity tests were written after the code; planner tests before.
- No phone, no Gradle build. The phase 11 done condition (a pool transaction over a phone-made local network) is **not met**.

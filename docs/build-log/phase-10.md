# Phase 10 build log: LoRa relay

Plan: `docs/blueprints/10-relay.md`. Built 2026-12-08. Status: **logic built and unit-tested on the host; firmware never built for a board; nothing ran on a radio or a phone.**

## What was built
- Task 1, frame format: Rust (`network/src/relay/{frame,slip}.rs`), vectors (`contracts/test-vectors/relay-frames.json`, `gen_relay_vectors`), C codec (`components/relayframe`) checked against the same vectors.
- Task 2, forwarding: `components/relayforward` (dedup, ttl, ack, one retry, reassembly) with 18 host tests.
- Task 3, radio and host links (firmware): `components/radio` (vendored SX126x driver, HAL, task), `main/` (core, transmit, serial, BLE, config), `CMakeLists.txt`, `sdkconfig.defaults`. Syntax-checked only (`0937fd9`).
- Task 4, host links on the node side: `RelayTransport` (serial, external), relay route inside `Libp2pNetwork`, carried-type filter, counters (`ea9ddbf`); FFI `RelayBridge` (`281e298`); Android `RelayBle`, `RelayBleLogic`, manifest permissions, `NodeService.relay` (the Android folder is not in git).
- Task 5, measurements: **not performed**; procedure in `docs/design/2026-12-08-relay-measurements.md` [OPEN-112].
- Reference: `docs/reference/relay.md`. Open items OPEN-108 to OPEN-112.

## Tests that ran
See the table in `docs/reference/relay.md`.

## Not done / not verified
- No ESP-IDF here: firmware not built; the ESP-IDF and NimBLE calls were checked only against stubs I wrote [OPEN-108i].
- No board, radio, phone or serial device: the two-board smoke test, the laptop to laptop pool transaction and the Bluetooth link on a phone are not done.
- Disclosure: the transport tests were written after the code; the tests of tasks 1 and 2 were written first.
- The phase 10 done condition (a transaction approved between two laptops whose only link is a pair of relays, and the measurement document) is **not met**.

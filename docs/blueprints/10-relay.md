# Phase 10: ESP32 + LoRa Relay Implementation Plan

> **For agentic workers:** use superpowers:subagent-driven-development (recommended) or
> superpowers:executing-plans, task by task. Steps use checkbox (`- [ ]`) syntax.

**Goal:** ESP32 + SX1262 relays that carry compact pool messages between nodes out of Wi-Fi reach, attached
to laptops over USB serial and to phones over Bluetooth LE, with a matching relay transport in the node.
**Architecture:** C firmware in `relay/firmware` (ESP-IDF); relay frame format shared with Rust through test
vectors; `bitmesh-network` gains `RelayTransport` used when no IP path to a peer exists.
**Spec:** master 2, 6, 7.2, 11.1, 12; proposal P-35; baseline 8.1 (ESP32 as relay, LoRa for range).

## Global constraints
- Documentation: follow master section 14 after every task (reference documents) and at the end of the
  phase (`docs/build-log/phase-NN.md`, both READMEs, `modules.md`).
- Radio defaults (configurable in the relay's NVS and documented): 866.0 MHz, SF7, BW 125 kHz, CR 4/5,
  14 dBm. Operators must check current Indian rules for the 865–867 MHz band before field use.
- Carried message types only: TxRequest (9), ConsensusRequest (10), Decision (11), SignedVote (34),
  Heartbeat (17), DirectoryLookup/Result (7, 8), SessionHello (21). Others are refused by the transport.
- The secure channel (master 7.2) runs over the relay exactly as over IP.
- The relay never decrypts or interprets BIT-Mesh payloads; it only frames, fragments, forwards and deduplicates.

## Relay frame (locked by this plan; vectors in `contracts/test-vectors/relay-frames.json`)
```text
RelayFrame { magic: 0xB7, version: 1, kind: 0 data | 1 ack, ttl: u8 (default 3),
             msg_id: u32, src_relay: u16, dst_relay: u16 (0xFFFF broadcast),
             frag_index: u8, frag_count: u8, len: u8, payload[len], crc16-CCITT over all previous bytes }
```
Max LoRa payload 255 bytes → payload ≤ 240 bytes per fragment; a message is the BIT-Mesh frame (master 6.1)
split into fragments. Host link framing (serial and BLE): SLIP-encoded `HostFrame { kind: 0 send | 1 deliver | 2 status, dst_relay, data }`.
Reassembly timeout 30 s; dedup cache of the last 256 `(src_relay, msg_id)`; ack per complete message; one retry after 5 s.

## Review focus
- Fragment lost: message not delivered, sender retries once, then the node marks the peer unreachable via relay.
- Same message heard from two relays: delivered once.
- TTL 0 frames: never forwarded.
- Host sends a message type outside the allowed list: refused by the Rust transport before reaching the relay.
- Relay reboot mid-reassembly: partial message discarded, no crash.

---

### Task 1: Frame codec in Rust and vectors

**Files:** `node/crates/network/src/relay/{frame.rs,slip.rs}`, extend `gen_vectors`, tests.

**Interfaces:** `encode_message(msg_id, src, dst, ttl, frame_bytes) -> Vec<RelayFrame>`; `Reassembler::push(RelayFrame, now_ms) -> Option<Vec<u8>>`;
`RelayFrame::{encode, decode}`; `slip::{encode, decode}`.

- [ ] Steps: failing tests (split/merge, CRC, dedup, timeout) → implement → write vectors → pass → commit `feat(network): relay frame codec`.

### Task 2: Firmware skeleton and codec in C

**Files:** `relay/firmware/{CMakeLists.txt,sdkconfig.defaults,main/main.c,components/relayframe/{relayframe.c,include/relayframe.h},components/relayframe/test/test_relayframe.c}`.

**Interfaces:** same operations as Task 1 in C. Unit tests with Unity run on the Linux target
(`idf.py --preview set-target linux && idf.py build && ./build/*.elf`) and check `relay-frames.json` vectors
(vectors converted to a C header by `relay/firmware/tools/vectors_to_header.py`).

- [ ] Steps: failing Unity tests → implement → pass → commit `feat(relay): frame codec in C`.

### Task 3: Radio and forwarding

**Files:** `relay/firmware/components/radio/` (Semtech SX126x C driver, vendored with licence, plus a thin HAL for ESP32 SPI/GPIO pins set in Kconfig),
`relay/firmware/main/forward.c`.

Behaviour: receive → CRC check → dedup → if `dst_relay` is self or broadcast deliver to host → if TTL > 1 and not
self-addressed, decrement TTL and retransmit after random 20–120 ms backoff; acks generated on complete reassembly.

- [ ] Steps: host-target unit tests for forwarding decisions (dedup, TTL, backoff bounds) → implement → on-hardware
  smoke test: two boards exchange 100 messages, delivery rate logged → commit `feat(relay): radio forwarding`.

### Task 4: Host links

**Files:** `relay/firmware/main/{serial_link.c,ble_link.c}` (BLE GATT service UUIDs fixed in `relay/firmware/README` section of the backend README),
`node/crates/network/src/relay/{serial.rs,transport.rs}`; Android BLE side in `node/android/.../RelayBle.kt` through the FFI transport callback.

**Interfaces (Rust):** `RelayTransport::serial(path, baud)`; `RelayTransport::external(callback)` (Android);
`RelayTransport` plugs into `Libp2pNetwork` as a fallback route: directory entries gain the relay id
(`DirectoryResult.multiaddrs` entry `/bitmesh-relay/<id>`), and `request/send` to a peer without an IP route use it.
Per-transport byte counters feed telemetry.

- [ ] Steps: failing tests with a loopback fake relay → implement → hardware test laptop↔relay↔relay↔laptop pool
  transaction → commit `feat(network): relay transport`.

### Task 5: Field measurement

Using phase 7's runner with a hardware scenario `relay-range.json`: delay, loss and throughput at increasing
distance; results recorded in a run folder and summarised in `docs/design/YYYY-MM-DD-relay-measurements.md`.
Update `modules.md`.

**Phase done when:** the phase build log and README updates (master 14.2) are committed, a transaction is approved between two laptops whose only link is a pair of relays,
and the measurement document exists.

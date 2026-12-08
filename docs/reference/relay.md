# LoRa relay (phase 10) [blueprint `10-relay.md`]

**Status: logic tested on the host; firmware never built against ESP-IDF; nothing ran on a radio, a board, a phone or a real relay.**
The Rust transport runs against a loopback fake relay. The C forwarding logic and the frame codec run on the host with Unity,
gcc, AddressSanitizer and UBSan. The ESP-IDF files (radio, serial, BLE, main) were only syntax-checked against hand-written stub
headers, which shows they agree with themselves, not with the real ESP-IDF or NimBLE APIs.

## Relay frame (locked by the plan; vectors in `contracts/test-vectors/relay-frames.json`)
`0xB7 | version 1 | kind (0 data, 1 ack) | ttl | msg_id u32 | src u16 | dst u16 (0xFFFF broadcast) | frag_index | frag_count | len | payload | CRC-16/CCITT-FALSE`,
all multi-byte fields big-endian. Payload limit **238 bytes** (the plan said 240, which would exceed the 255 bytes LoRa carries once the 15-byte header and 2-byte CRC are added) [OPEN-108].
Reassembly timeout 30 s, dedup cache 256 `(src, msg_id)`, one retry after 5 s, ack per complete message, default ttl 3. Rust: `bitmesh_network::relay::frame`; C: `relay/firmware/components/relayframe`.

## Host link
SLIP-framed `HostFrame { kind u8: 0 send | 1 deliver | 2 status, dst_relay u16 BE, data }` over a serial port (USB) or Bluetooth LE.
A `deliver` frame carries the **sender's** relay id in `dst_relay` [OPEN-108]. Status frames: type 0 info (bad frames, pending), 1 queued (id), 2 refused (reason), 3 acked (id), 4 failed (id).
The relay never reads the BIT-Mesh payload.

## Relay messages and the transport (`relay::transport`)
A relay message is `kind u8 (0 request, 1 reply) | correlation u32 | body`; `body` is exactly what the libp2p request-response protocol carries
(a plain hello or a sealed channel frame), so the secure channel (master 7.2) runs over the relay unchanged. At most **2048 bytes** per message (`RF_MAX_MESSAGE`).
- `RelayTransport::serial(path, baud)` opens a USB serial port (crate `serialport`, [OPEN-110]); `RelayTransport::external(send_fn)` takes any byte sink, the owner calls `feed(bytes)` with what the relay sends.
- `request(dst_relay, body, timeout)`, `take_incoming()` + `respond(...)`, `stats()` (bytes and messages sent and received, relay acks, failures, bad host frames).
- Carried message types: TxRequest 9, ConsensusRequest 10, Decision 11, SignedVote 34, Heartbeat 17, DirectoryLookup 7, DirectoryResult 8, SessionHello 21. A request of any other type to a peer reached through the relay is refused with `NetError::Refused` before anything is sent; an inbound sealed request of another type gets an `ErrorMsg` back.

## Routing in `Libp2pNetwork`
A relay route is a synthetic `PeerId` (identity multihash `bm-relay` + relay id), so handshakes, sessions and rekeying are the same code on both routes.
- `attach_relay(transport)`, `register_relay(address, id)`, `register_directory_entries(address, peer_id, entries)` (entries are multiaddr text or `/bitmesh-relay/<id>`), `uses_relay(address)`, `relay_stats()`.
- A peer with only a relay id is reached through the relay. For a peer with an IP address the IP route is tried first; if it fails with unreachable, timeout or closed and a relay id is registered and the type is carried, the session is closed and the request is retried once through the relay.
- The peer stays on the relay until `register_peer` (fresh IP information) is called for it [OPEN-110].
- `request_timeout` applies to relay requests too: set it long enough for LoRa (several seconds per hop at SF7, more with retries).

## FFI and Android
`bitmesh-ffi`: callback interface `RelayLink { write(bytes) }`, object `RelayBridge` (`new(link)`, `feed(bytes)`, `stats()`, `take_faults()`, `end_link()`), and `BitmeshNode.start(..., relay: RelayBridge?)`.
Android (`app/android`): `RelayBle` connects to the relay's GATT service (scan by service UUID), writes SLIP to RX, reads notifications on TX, and hands its `bridge` to `NodeService.relay` before the node starts. Pure parts (`WriteQueue`, `payloadFor`, UUIDs) are in `RelayBleLogic.kt` and unit-tested.
Permissions in the manifest: `BLUETOOTH_SCAN` (neverForLocation), `BLUETOOTH_CONNECT`; the app asks for them at run time.

## Bluetooth LE service (builder choice, [OPEN-109])
| | UUID |
|---|---|
| Service | `6f0b0001-b7e5-4c0f-9a3e-2d5c1f7a0001` |
| RX (phone writes) | `6f0b0002-b7e5-4c0f-9a3e-2d5c1f7a0001` |
| TX (relay notifies) | `6f0b0003-b7e5-4c0f-9a3e-2d5c1f7a0001` |
`tests/relay/test_ble_uuids.py` checks the firmware and the Android constants agree.

## Firmware (`relay/firmware`, ESP-IDF)
`components/relayframe` (codec, SLIP, reassembler) and `components/relayforward` (forwarding, dedup, ttl, ack, retry) are portable C; `components/radio` wraps the vendored Semtech SX126x driver (`sx126x/`, BSD-3 licence file included);
`main/` has the core task, the transmit task (waits out each frame's backoff), `serial_link.c`, `ble_link.c` and `config.c`.
- Settings (NVS namespace `relay`): `id` u16 (default: low 16 bits of the MAC), `freq` Hz (866 000 000), `sf` (7), `bw` kHz (125), `cr` (5, meaning 4/5), `pwr` dBm (14).
- Pins (SPI, NSS, RESET, BUSY, DIO1) have **no defaults**, because the board is not specified: set them in `idf.py menuconfig`, "BIT-Mesh relay radio". Operators must check current Indian rules for 865 to 867 MHz before field use.
- `sdkconfig.defaults`: console off (the serial link carries SLIP on UART0), NimBLE peripheral on.
- Host tests: `make -C relay/firmware/test-host test` (codec 23, forwarding 18). Build for a board: `idf.py set-target <chip> && idf.py build` (not done here).

## Tests that ran
| Command | Result |
|---|---|
| `make -C relay/firmware/test-host test` | 23 + 18 passed (ASan, UBSan) |
| `cargo test -p bitmesh-network` | all passed, including `relay_transport` (11), `relay_frame`, `relay_vectors` |
| `cargo test -p bitmesh-ffi` | 15 passed (one is the relay bridge) |
| `cargo test -p bitmesh-app --test platform` | 11 passed |
| `pytest tests/relay` | 2 passed |
| `gcc -fsyntax-only -Wall -Wextra` on main, ble_link, config, serial_link, radio, radio_hal with stub ESP-IDF headers | no warnings in our files |
| Kotlin: bindings + `app/android` main sources with `kotlinc`; `RelayBleLogicTest` (6) on the JVM | compiled; 6 passed |

The relay transport tests were written after the code (not test-first).

## Not done
Hardware: building the firmware with ESP-IDF, the radio smoke test of two boards, the laptop to relay to relay to laptop pool transaction, the Bluetooth link on a phone, and the field measurement [OPEN-112].

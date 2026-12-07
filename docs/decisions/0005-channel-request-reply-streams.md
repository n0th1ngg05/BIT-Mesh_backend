# 0005: secure channel keeps separate counter streams for requests and replies

- **What:** master 7.2 step 2 derives 160 bytes instead of 96 (`info` stays `BITMESH/v1/channel`):
  bytes 0-31 initiator's requests (initiator to responder), 32-63 responder's replies to those requests, 64-95
  responder's requests (responder to initiator), 96-127 initiator's replies to those, 128-159 `mac_key`.
  Each of the four keys has its own ChaCha20-Poly1305 counter and rekey schedule; a request and the reply to it form one
  pair that rekeys together. Nothing else in 7.2 changes (frame format, nonce, rekey KDF, kind bytes).
- **Why:** with one counter per direction, a node's replies and its own requests to the same peer shared a counter but
  travelled on separate libp2p streams, so they could arrive out of order and fail authentication. Found in phase 5
  task 5 (primary fan-out racing a sender's first request); reproduced by `two_peers_can_send_each_other_requests_at_the_same_time`.
  Alternatives rejected: explicit counters with a reorder window (bigger wire change), retry on failure (can re-run a
  handled request).
- **Approved by:** Humza (developer), 2026-12-07 (option 1 in the build chat).
- **Affected:** master 7.2, `bitmesh_auth::channel` (`derive_channel_keys`, `ChannelKeys`, `FrameCipher`),
  `bitmesh_network` (`Session`, handshake, `swarm.rs`), `docs/reference/security.md`, `docs/reference/node.md`.
  Test vectors for the key schedule: none existed.

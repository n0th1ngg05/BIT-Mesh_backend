//! The LoRa relay link (phase 10, blueprint `10-relay.md`): the frame format shared with the ESP32 firmware, the host
//! framing (SLIP) and, in later tasks, the transport that carries compact pool messages when no IP route exists.
pub mod frame;
pub mod serial;
pub mod slip;
pub mod transport;
pub mod vectors;

pub use transport::{carried, RelayRequest, RelayStats, RelayTransport, CARRIED_TYPES, MAX_MESSAGE};

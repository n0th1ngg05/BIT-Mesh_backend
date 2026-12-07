//! Relay frames (blueprint 10-relay.md, "Relay frame"). All multi-byte fields are big-endian [OPEN-108].
//!
//! ```text
//! magic 0xB7 | version 1 | kind (0 data, 1 ack) | ttl | msg_id u32 | src_relay u16 | dst_relay u16 (0xFFFF broadcast)
//! | frag_index u8 | frag_count u8 | len u8 | payload[len] | crc16 u16 over everything before it
//! ```
//! The CRC is CRC-16/CCITT-FALSE (polynomial 0x1021, initial value 0xFFFF, no reflection, no final xor) [OPEN-108].
use std::collections::{HashMap, HashSet, VecDeque};

pub const MAGIC: u8 = 0xB7;
pub const VERSION: u8 = 1;
pub const BROADCAST: u16 = 0xFFFF;
pub const DEFAULT_TTL: u8 = 3;
/// Header (15 bytes) and CRC (2 bytes) leave 238 of the 255 bytes a LoRa packet holds. The plan says "≤ 240", which would
/// give 257 bytes on the air, so the limit is 238 [OPEN-108].
pub const MAX_PAYLOAD: usize = 238;
pub const HEADER_LEN: usize = 15;
pub const MIN_FRAME_LEN: usize = HEADER_LEN + 2;
pub const REASSEMBLY_TIMEOUT_MS: u64 = 30_000;
pub const DEDUP_CACHE: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
    Data = 0,
    Ack = 1,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum FrameError {
    Truncated,
    BadMagic,
    BadVersion,
    BadKind,
    BadLength,
    BadCrc,
    BadFragment,
    TooLong,
}

impl std::fmt::Display for FrameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "relay frame: {self:?}")
    }
}

impl std::error::Error for FrameError {}

/// CRC-16/CCITT-FALSE.
pub fn crc16(data: &[u8]) -> u16 {
    let mut crc: u16 = 0xFFFF;
    for &b in data {
        crc ^= (b as u16) << 8;
        for _ in 0..8 {
            crc = if crc & 0x8000 != 0 { (crc << 1) ^ 0x1021 } else { crc << 1 };
        }
    }
    crc
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RelayFrame {
    pub kind: Kind,
    pub ttl: u8,
    pub msg_id: u32,
    pub src_relay: u16,
    pub dst_relay: u16,
    pub frag_index: u8,
    pub frag_count: u8,
    pub payload: Vec<u8>,
}

impl RelayFrame {
    pub fn encode(&self) -> Vec<u8> {
        assert!(self.payload.len() <= 255, "a payload is at most 255 bytes");
        let mut out = Vec::with_capacity(MIN_FRAME_LEN + self.payload.len());
        out.extend([MAGIC, VERSION, self.kind as u8, self.ttl]);
        out.extend(self.msg_id.to_be_bytes());
        out.extend(self.src_relay.to_be_bytes());
        out.extend(self.dst_relay.to_be_bytes());
        out.extend([self.frag_index, self.frag_count, self.payload.len() as u8]);
        out.extend(&self.payload);
        out.extend(crc16(&out).to_be_bytes());
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<RelayFrame, FrameError> {
        if bytes.len() < MIN_FRAME_LEN {
            return Err(FrameError::Truncated);
        }
        if bytes[0] != MAGIC {
            return Err(FrameError::BadMagic);
        }
        if bytes[1] != VERSION {
            return Err(FrameError::BadVersion);
        }
        let kind = match bytes[2] {
            0 => Kind::Data,
            1 => Kind::Ack,
            _ => return Err(FrameError::BadKind),
        };
        let len = bytes[14] as usize;
        if bytes.len() != MIN_FRAME_LEN + len {
            return Err(FrameError::BadLength);
        }
        let body = &bytes[..bytes.len() - 2];
        if crc16(body).to_be_bytes() != bytes[bytes.len() - 2..] {
            return Err(FrameError::BadCrc);
        }
        let (frag_index, frag_count) = (bytes[12], bytes[13]);
        if frag_count == 0 || frag_index >= frag_count {
            return Err(FrameError::BadFragment);
        }
        Ok(RelayFrame {
            kind,
            ttl: bytes[3],
            msg_id: u32::from_be_bytes(bytes[4..8].try_into().unwrap()),
            src_relay: u16::from_be_bytes(bytes[8..10].try_into().unwrap()),
            dst_relay: u16::from_be_bytes(bytes[10..12].try_into().unwrap()),
            frag_index,
            frag_count,
            payload: bytes[HEADER_LEN..HEADER_LEN + len].to_vec(),
        })
    }

    /// The frame to retransmit: one hop less to live. `None` when it must not be forwarded (TTL 1 is delivered but ends
    /// here; TTL 0 is never forwarded).
    pub fn forwarded(&self) -> Option<RelayFrame> {
        (self.ttl > 1).then(|| RelayFrame { ttl: self.ttl - 1, ..self.clone() })
    }
}

/// Splits one BIT-Mesh frame into relay frames (an empty message is one empty fragment).
pub fn encode_message(msg_id: u32, src_relay: u16, dst_relay: u16, ttl: u8, message: &[u8]) -> Result<Vec<RelayFrame>, FrameError> {
    let count = message.len().div_ceil(MAX_PAYLOAD).max(1);
    if count > 255 {
        return Err(FrameError::TooLong);
    }
    Ok((0..count)
        .map(|i| RelayFrame {
            kind: Kind::Data,
            ttl,
            msg_id,
            src_relay,
            dst_relay,
            frag_index: i as u8,
            frag_count: count as u8,
            payload: message[(i * MAX_PAYLOAD).min(message.len())..((i + 1) * MAX_PAYLOAD).min(message.len())].to_vec(),
        })
        .collect())
}

/// The acknowledgement for a complete message, sent by relay `me` back to the sender.
pub fn ack_for(frame: &RelayFrame, me: u16) -> RelayFrame {
    RelayFrame {
        kind: Kind::Ack,
        ttl: DEFAULT_TTL,
        msg_id: frame.msg_id,
        src_relay: me,
        dst_relay: frame.src_relay,
        frag_index: 0,
        frag_count: 1,
        payload: vec![],
    }
}

struct Partial {
    count: u8,
    first_ms: u64,
    parts: Vec<Option<Vec<u8>>>,
    received: usize,
}

/// Puts fragments back together. Keyed by `(src_relay, msg_id)`; partial messages older than 30 s are dropped; the last
/// 256 completed messages are remembered so a message heard from two relays is delivered once.
pub struct Reassembler {
    partial: HashMap<(u16, u32), Partial>,
    done: VecDeque<(u16, u32)>,
    done_set: HashSet<(u16, u32)>,
}

impl Default for Reassembler {
    fn default() -> Self {
        Self::new()
    }
}

impl Reassembler {
    pub fn new() -> Self {
        Reassembler { partial: HashMap::new(), done: VecDeque::new(), done_set: HashSet::new() }
    }

    /// Number of messages still waiting for fragments.
    pub fn pending(&self) -> usize {
        self.partial.len()
    }

    /// Drops partial messages that have waited longer than the timeout; returns how many.
    pub fn expire(&mut self, now_ms: u64) -> usize {
        let before = self.partial.len();
        self.partial.retain(|_, p| now_ms.saturating_sub(p.first_ms) <= REASSEMBLY_TIMEOUT_MS);
        before - self.partial.len()
    }

    /// The whole message once its last fragment arrives; `None` otherwise, for acks, and for a message already delivered.
    pub fn push(&mut self, frame: RelayFrame, now_ms: u64) -> Option<Vec<u8>> {
        if frame.kind != Kind::Data {
            return None;
        }
        self.expire(now_ms);
        let key = (frame.src_relay, frame.msg_id);
        if self.done_set.contains(&key) {
            return None;
        }
        if frame.frag_count == 0 || frame.frag_index >= frame.frag_count {
            return None;
        }
        if frame.frag_count == 1 {
            self.partial.remove(&key);
            self.remember(key);
            return Some(frame.payload);
        }
        let entry = self.partial.entry(key).or_insert_with(|| Partial {
            count: frame.frag_count,
            first_ms: now_ms,
            parts: vec![None; frame.frag_count as usize],
            received: 0,
        });
        if entry.count != frame.frag_count {
            self.partial.remove(&key); // the sender contradicts itself: forget the whole message
            return None;
        }
        let slot = &mut entry.parts[frame.frag_index as usize];
        if slot.is_none() {
            *slot = Some(frame.payload);
            entry.received += 1;
        }
        if entry.received < entry.count as usize {
            return None;
        }
        let done = self.partial.remove(&key).expect("present");
        self.remember(key);
        Some(done.parts.into_iter().flatten().flatten().collect())
    }

    fn remember(&mut self, key: (u16, u32)) {
        if self.done_set.insert(key) {
            self.done.push_back(key);
            while self.done.len() > DEDUP_CACHE {
                if let Some(old) = self.done.pop_front() {
                    self.done_set.remove(&old);
                }
            }
        }
    }
}

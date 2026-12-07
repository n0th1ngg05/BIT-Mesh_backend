//! Host link framing (SLIP, RFC 1055) and the host frame (blueprint 10-relay.md): `HostFrame { kind, dst_relay, data }`
//! encoded as `kind u8 | dst_relay u16 (big-endian) | data` [OPEN-108].
const END: u8 = 0xC0;
const ESC: u8 = 0xDB;
const ESC_END: u8 = 0xDC;
const ESC_ESC: u8 = 0xDD;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SlipError {
    BadEscape,
    BadHostFrame,
}

impl std::fmt::Display for SlipError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "relay host link: {self:?}")
    }
}

impl std::error::Error for SlipError {}

/// `END data END`, with END and ESC bytes escaped.
pub fn slip_encode(data: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(data.len() + 2);
    out.push(END);
    for &b in data {
        match b {
            END => out.extend([ESC, ESC_END]),
            ESC => out.extend([ESC, ESC_ESC]),
            _ => out.push(b),
        }
    }
    out.push(END);
    out
}

/// One frame (with or without the surrounding END bytes).
pub fn slip_decode(bytes: &[u8]) -> Result<Vec<u8>, SlipError> {
    let mut out = Vec::with_capacity(bytes.len());
    let mut escaped = false;
    for &b in bytes {
        if escaped {
            out.push(match b {
                ESC_END => END,
                ESC_ESC => ESC,
                _ => return Err(SlipError::BadEscape),
            });
            escaped = false;
        } else if b == ESC {
            escaped = true;
        } else if b != END {
            out.push(b);
        }
    }
    if escaped {
        return Err(SlipError::BadEscape);
    }
    Ok(out)
}

/// Splits a byte stream (a serial port, BLE notifications) into frames. Empty frames are ignored; a frame longer than
/// `max_len` or with a bad escape is dropped, and the next frame is read normally.
pub struct SlipDecoder {
    max_len: usize,
    buf: Vec<u8>,
    escaped: bool,
    bad: bool,
}

impl SlipDecoder {
    pub fn new(max_len: usize) -> Self {
        SlipDecoder { max_len, buf: Vec::new(), escaped: false, bad: false }
    }

    pub fn push(&mut self, bytes: &[u8]) -> Vec<Vec<u8>> {
        let mut frames = Vec::new();
        for &b in bytes {
            if b == END {
                if !self.bad && !self.escaped && !self.buf.is_empty() {
                    frames.push(std::mem::take(&mut self.buf));
                }
                self.buf.clear();
                self.escaped = false;
                self.bad = false;
                continue;
            }
            if self.bad {
                continue;
            }
            let value = if self.escaped {
                self.escaped = false;
                match b {
                    ESC_END => END,
                    ESC_ESC => ESC,
                    _ => {
                        self.bad = true;
                        continue;
                    }
                }
            } else if b == ESC {
                self.escaped = true;
                continue;
            } else {
                b
            };
            if self.buf.len() >= self.max_len {
                self.bad = true;
                self.buf.clear();
                continue;
            }
            self.buf.push(value);
        }
        frames
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum HostKind {
    /// host to relay: transmit `data` to `dst_relay`
    Send = 0,
    /// relay to host: a complete message arrived
    Deliver = 1,
    /// relay to host: its state
    Status = 2,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HostFrame {
    pub kind: HostKind,
    pub dst_relay: u16,
    pub data: Vec<u8>,
}

impl HostFrame {
    pub fn encode(&self) -> Vec<u8> {
        let mut out = vec![self.kind as u8];
        out.extend(self.dst_relay.to_be_bytes());
        out.extend(&self.data);
        out
    }

    pub fn decode(bytes: &[u8]) -> Result<HostFrame, SlipError> {
        if bytes.len() < 3 {
            return Err(SlipError::BadHostFrame);
        }
        let kind = match bytes[0] {
            0 => HostKind::Send,
            1 => HostKind::Deliver,
            2 => HostKind::Status,
            _ => return Err(SlipError::BadHostFrame),
        };
        Ok(HostFrame { kind, dst_relay: u16::from_be_bytes([bytes[1], bytes[2]]), data: bytes[3..].to_vec() })
    }
}

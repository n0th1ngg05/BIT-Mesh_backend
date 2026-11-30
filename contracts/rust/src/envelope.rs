//! Wire frame: Snappy-framed SSZ envelope (master blueprint 6.1) and signing bytes (master 5).
use std::io::{Read, Write};

use serde::Serialize;
use ssz::{Decode, Encode};
use ssz_derive::{Decode, Encode};
use ssz_types::typenum::U1048576;

use crate::codes::MsgType;
use crate::types::{Address, ByteList, ContractError, SignatureBytes};

pub const ENVELOPE_VERSION: u8 = 1;
/// Largest possible SSZ envelope: fixed part (1+1+20+8+4+64 = 98 bytes) plus a full payload.
pub const MAX_ENVELOPE_BYTES: usize = 98 + 1_048_576;

#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode, Serialize)]
pub struct Envelope {
    pub msg_type: u8,
    pub version: u8,
    pub sender: Address,
    pub sent_ms: u64,
    pub payload: ByteList<U1048576>,
    pub signature: SignatureBytes,
}

/// `Envelope` without the signature: this is what gets signed with domain `envelope`.
#[derive(Clone, Debug, PartialEq, Eq, Encode, Decode, Serialize)]
pub struct EnvelopeUnsigned {
    pub msg_type: u8,
    pub version: u8,
    pub sender: Address,
    pub sent_ms: u64,
    pub payload: ByteList<U1048576>,
}

impl Envelope {
    pub fn unsigned(&self) -> EnvelopeUnsigned {
        EnvelopeUnsigned {
            msg_type: self.msg_type,
            version: self.version,
            sender: self.sender,
            sent_ms: self.sent_ms,
            payload: self.payload.clone(),
        }
    }

    /// The message type, or an error for an unknown or reserved code.
    pub fn msg_type(&self) -> Result<MsgType, ContractError> {
        MsgType::try_from(self.msg_type).map_err(|_| ContractError::UnknownMsgType(self.msg_type))
    }
}

/// `b"BITMESH/v1/" + domain + b"\x00" + ssz` (master 5).
pub fn signing_bytes(domain: &str, ssz: &[u8]) -> Vec<u8> {
    let mut out = Vec::with_capacity(12 + domain.len() + ssz.len());
    out.extend_from_slice(b"BITMESH/v1/");
    out.extend_from_slice(domain.as_bytes());
    out.push(0);
    out.extend_from_slice(ssz);
    out
}

/// `frame = snappy_framed(SSZ(Envelope))`.
pub fn encode_frame(env: &Envelope) -> Vec<u8> {
    let mut encoder = snap::write::FrameEncoder::new(Vec::new());
    encoder.write_all(&env.as_ssz_bytes()).expect("writing to a Vec cannot fail");
    encoder.into_inner().expect("flushing to a Vec cannot fail")
}

/// Decode a frame. Fails (error code 1) on bad Snappy, oversize data, bad SSZ, `version` ≠ 1,
/// or a message type that is unknown or reserved.
pub fn decode_frame(bytes: &[u8]) -> Result<Envelope, ContractError> {
    let mut raw = Vec::new();
    // Read one byte past the limit so an oversize frame is detected without unbounded allocation.
    snap::read::FrameDecoder::new(bytes)
        .take(MAX_ENVELOPE_BYTES as u64 + 1)
        .read_to_end(&mut raw)
        .map_err(|e| ContractError::Snappy(e.to_string()))?;
    if raw.len() > MAX_ENVELOPE_BYTES {
        return Err(ContractError::TooLong { len: raw.len(), limit: MAX_ENVELOPE_BYTES });
    }
    let env = Envelope::from_ssz_bytes(&raw)?;
    if env.version != ENVELOPE_VERSION {
        return Err(ContractError::BadVersion(env.version));
    }
    env.msg_type()?;
    Ok(env)
}

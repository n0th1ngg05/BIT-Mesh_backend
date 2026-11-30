//! Fixed-size byte types, bounded lists and the contract error (master blueprint 5, 6).
use serde::{Serialize, Serializer};
use ssz::{Decode, DecodeError, Encode};
use ssz_types::typenum::Unsigned;
use ssz_types::VariableList;

/// Everything that can go wrong while decoding or validating a contract value.
/// Every variant maps to wire error code 1 (`malformed`, master 6.4).
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ContractError {
    #[error("invalid hex: {0}")]
    Hex(String),
    #[error("value too long: {len} bytes, limit {limit}")]
    TooLong { len: usize, limit: usize },
    #[error("bad snappy frame: {0}")]
    Snappy(String),
    #[error("bad SSZ encoding: {0}")]
    Ssz(String),
    #[error("unsupported envelope version {0}")]
    BadVersion(u8),
    #[error("unknown message type {0}")]
    UnknownMsgType(u8),
    #[error("unknown enumeration value {0}")]
    UnknownEnum(u64),
}

impl ContractError {
    /// Wire error code (master 6.4 "error code"): always 1, `malformed`.
    pub fn code(&self) -> u16 {
        1
    }
}

impl From<DecodeError> for ContractError {
    fn from(e: DecodeError) -> Self {
        ContractError::Ssz(format!("{e:?}"))
    }
}

pub(crate) fn to_hex(bytes: &[u8]) -> String {
    const DIGITS: &[u8; 16] = b"0123456789abcdef";
    let mut out = String::with_capacity(2 + bytes.len() * 2);
    out.push_str("0x");
    for b in bytes {
        out.push(DIGITS[(b >> 4) as usize] as char);
        out.push(DIGITS[(b & 15) as usize] as char);
    }
    out
}

pub(crate) fn from_hex(s: &str) -> Result<Vec<u8>, ContractError> {
    let body = s.strip_prefix("0x").ok_or_else(|| ContractError::Hex("missing 0x prefix".into()))?;
    if body.len() % 2 != 0 {
        return Err(ContractError::Hex("odd number of digits".into()));
    }
    let digit = |c: u8| -> Result<u8, ContractError> {
        match c {
            b'0'..=b'9' => Ok(c - b'0'),
            b'a'..=b'f' => Ok(c - b'a' + 10),
            b'A'..=b'F' => Ok(c - b'A' + 10),
            _ => Err(ContractError::Hex(format!("bad digit {:?}", c as char))),
        }
    };
    body.as_bytes().chunks(2).map(|p| Ok(digit(p[0])? << 4 | digit(p[1])?)).collect()
}

macro_rules! fixed_bytes {
    ($(#[$doc:meta])* $name:ident, $n:expr) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub [u8; $n]);

        impl Default for $name {
            fn default() -> Self { $name([0u8; $n]) }
        }
        impl std::fmt::Debug for $name {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                write!(f, "{}({})", stringify!($name), to_hex(&self.0))
            }
        }
        impl $name {
            pub const LEN: usize = $n;
            /// `0x` followed by lowercase hex.
            pub fn to_hex(&self) -> String { to_hex(&self.0) }
            /// Requires the `0x` prefix and exactly the right number of hex digits.
            pub fn from_hex(s: &str) -> Result<Self, ContractError> {
                let bytes = from_hex(s)?;
                let arr: [u8; $n] = bytes.try_into().map_err(|b: Vec<u8>| {
                    ContractError::Hex(format!("expected {} bytes, got {}", $n, b.len()))
                })?;
                Ok($name(arr))
            }
            pub fn as_bytes(&self) -> &[u8; $n] { &self.0 }
        }
        impl Encode for $name {
            fn is_ssz_fixed_len() -> bool { true }
            fn ssz_fixed_len() -> usize { $n }
            fn ssz_bytes_len(&self) -> usize { $n }
            fn ssz_append(&self, buf: &mut Vec<u8>) { buf.extend_from_slice(&self.0) }
        }
        impl Decode for $name {
            fn is_ssz_fixed_len() -> bool { true }
            fn ssz_fixed_len() -> usize { $n }
            fn from_ssz_bytes(bytes: &[u8]) -> Result<Self, DecodeError> {
                let arr: [u8; $n] = bytes.try_into().map_err(|_| DecodeError::InvalidByteLength {
                    len: bytes.len(),
                    expected: $n,
                })?;
                Ok($name(arr))
            }
        }
        impl Serialize for $name {
            fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
                s.serialize_str(&self.to_hex())
            }
        }
    };
}

fixed_bytes!(
    /// Account address: first 20 bytes of SHA-256(signing public key) (master 5).
    Address, 20
);
fixed_bytes!(
    /// 32-byte hash, SHA-256 (master 5).
    Hash32, 32
);
fixed_bytes!(
    /// P-256 public key, SEC1 compressed (master 5).
    PublicKeyBytes, 33
);
fixed_bytes!(
    /// ECDSA signature `r||s` (master 5).
    SignatureBytes, 64
);
fixed_bytes!(
    /// Hardware (MAC) address, 6 bytes.
    Mac6, 6
);

/// SSZ `ByteList[N]`: at most `N` bytes; decoding a longer value fails.
#[derive(Clone, PartialEq, Eq, Debug)]
pub struct ByteList<N: Unsigned>(VariableList<u8, N>);

impl<N: Unsigned> ByteList<N> {
    pub fn new(bytes: Vec<u8>) -> Result<Self, ContractError> {
        let len = bytes.len();
        VariableList::new(bytes)
            .map(ByteList)
            .map_err(|_| ContractError::TooLong { len, limit: N::to_usize() })
    }
    pub fn empty() -> Self {
        ByteList(VariableList::empty())
    }
    pub fn as_slice(&self) -> &[u8] {
        &self.0
    }
    pub fn len(&self) -> usize {
        self.0.len()
    }
    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }
}

impl<N: Unsigned> Default for ByteList<N> {
    fn default() -> Self {
        Self::empty()
    }
}

impl<N: Unsigned> Encode for ByteList<N> {
    fn is_ssz_fixed_len() -> bool { false }
    fn ssz_bytes_len(&self) -> usize { self.0.ssz_bytes_len() }
    fn ssz_append(&self, buf: &mut Vec<u8>) { self.0.ssz_append(buf) }
}

impl<N: Unsigned> Decode for ByteList<N> {
    fn is_ssz_fixed_len() -> bool { false }
    fn from_ssz_bytes(bytes: &[u8]) -> Result<Self, DecodeError> {
        VariableList::<u8, N>::from_ssz_bytes(bytes).map(ByteList)
    }
}

impl<N: Unsigned> Serialize for ByteList<N> {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(&to_hex(self.as_slice()))
    }
}

/// SSZ `List[T, N]`.
pub type List<T, N> = VariableList<T, N>;

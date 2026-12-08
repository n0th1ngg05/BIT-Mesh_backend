//! What the host reports about the phone's active network (phase 11, task 1). The runtime never depends on which network
//! carries libp2p; this is for status and for the operator, nothing in the node's behaviour changes with it.
use std::sync::Mutex;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectivityKind {
    /// no usable network
    None,
    /// an existing Wi-Fi network (with or without internet)
    Wifi,
    /// a local-only hotspot, hosted by this phone or joined
    Hotspot,
    /// a Wi-Fi Direct group, owned by this phone or joined
    WifiDirect,
    Cellular,
    Other,
}

impl ConnectivityKind {
    pub fn as_str(self) -> &'static str {
        match self {
            ConnectivityKind::None => "none",
            ConnectivityKind::Wifi => "wifi",
            ConnectivityKind::Hotspot => "hotspot",
            ConnectivityKind::WifiDirect => "wifi_direct",
            ConnectivityKind::Cellular => "cellular",
            ConnectivityKind::Other => "other",
        }
    }

    pub fn parse(s: &str) -> Result<Self, String> {
        Ok(match s {
            "none" => ConnectivityKind::None,
            "wifi" => ConnectivityKind::Wifi,
            "hotspot" => ConnectivityKind::Hotspot,
            "wifi_direct" => ConnectivityKind::WifiDirect,
            "cellular" => ConnectivityKind::Cellular,
            "other" => ConnectivityKind::Other,
            other => return Err(format!("connectivity kind must be none, wifi, hotspot, wifi_direct, cellular or other, got {other:?}")),
        })
    }

    fn has_name(self) -> bool {
        matches!(self, ConnectivityKind::Wifi | ConnectivityKind::Hotspot | ConnectivityKind::WifiDirect)
    }
}

/// The active network: its kind and, for named networks, the first 8 bytes of the SHA-256 of its SSID (so two phones can tell
/// whether they are on the same network without the status carrying the name).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Connectivity {
    pub kind: ConnectivityKind,
    pub ssid_hash: Option<[u8; 8]>,
}

impl Connectivity {
    pub fn ssid_hash_hex(&self) -> Option<String> {
        self.ssid_hash.map(|h| h.iter().map(|b| format!("{b:02x}")).collect())
    }
}

/// Checks what the host gave: a known kind, and no hash or exactly 8 bytes. A hash given with a kind that has no network name
/// is dropped.
pub fn parse_report(kind: &str, ssid_hash: &[u8]) -> Result<Connectivity, String> {
    let kind = ConnectivityKind::parse(kind)?;
    let hash = match ssid_hash.len() {
        0 => None,
        8 => {
            let mut h = [0u8; 8];
            h.copy_from_slice(ssid_hash);
            kind.has_name().then_some(h)
        }
        n => return Err(format!("ssid_hash must be empty or 8 bytes, got {n}")),
    };
    Ok(Connectivity { kind, ssid_hash: hash })
}

/// The latest report and the time (ms) it last changed.
#[derive(Default)]
pub struct ConnectivityCell(Mutex<Option<(Connectivity, u64)>>);

impl ConnectivityCell {
    pub fn set(&self, c: Connectivity, now_ms: u64) {
        let mut g = self.0.lock().unwrap_or_else(|p| p.into_inner());
        match *g {
            Some((old, _)) if old == c => {}
            _ => *g = Some((c, now_ms)),
        }
    }

    pub fn get(&self) -> Option<(Connectivity, u64)> {
        *self.0.lock().unwrap_or_else(|p| p.into_inner())
    }
}

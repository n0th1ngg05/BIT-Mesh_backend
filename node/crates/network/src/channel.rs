//! Secure channel (master 7.2) [P-16]: sessions, and the frame-kind byte that carries them over request-response.
//!
//! Wire (OPEN-055): every request-response body starts with one kind byte.
//! `0` plain: a frame (request) or a counted list of frames (response); only `SessionHello` may travel plain.
//! `1` sealed: ChaCha20-Poly1305 of the plain body under the session key.
//! `2` sealed after a time-based rekey: the receiver rekeys before decrypting.
use std::collections::HashMap;
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Arc, Mutex};

use bitmesh_auth::channel::{ChannelKeys, Ephemeral, FrameCipher, StreamKeys};
use bitmesh_contracts::Address;
use libp2p::PeerId;

pub const KIND_PLAIN: u8 = 0;
pub const KIND_SEALED: u8 = 1;
pub const KIND_SEALED_REKEY: u8 = 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ChannelError {
    /// Empty body or an unknown kind byte.
    Malformed,
    /// A sealed body arrived on a connection with no session, or a plain body that is not a hello.
    NoSession,
    /// Authentication failed (tampered, replayed, reordered or wrong key).
    Decrypt,
}

/// One request/reply pair: the cipher for requests sent and replies received, or for replies sent and requests received.
struct Pair {
    cipher: Mutex<FrameCipher>,
    last_rekey_ms: AtomicU64,
}

impl Pair {
    fn new(keys: StreamKeys, rekey_messages: u64, now_ms: u64) -> Pair {
        Pair { cipher: Mutex::new(FrameCipher::new(keys, rekey_messages)), last_rekey_ms: AtomicU64::new(now_ms) }
    }

    /// `kind ‖ ciphertext`. Rekeys first when `rekey_after_ms` have passed since the last rekey.
    fn seal(&self, now_ms: u64, rekey_after_ms: u64, plain_body: &[u8]) -> Vec<u8> {
        let mut cipher = self.cipher.lock().expect("cipher lock");
        let mut kind = KIND_SEALED;
        if now_ms.saturating_sub(self.last_rekey_ms.load(Ordering::Relaxed)) >= rekey_after_ms {
            cipher.force_rekey();
            self.last_rekey_ms.store(now_ms, Ordering::Relaxed);
            kind = KIND_SEALED_REKEY;
        }
        let mut out = vec![kind];
        out.extend_from_slice(&cipher.encrypt(plain_body));
        out
    }

    fn open(&self, now_ms: u64, body: &[u8]) -> Result<Vec<u8>, ChannelError> {
        let (&kind, rest) = body.split_first().ok_or(ChannelError::Malformed)?;
        let mut cipher = self.cipher.lock().expect("cipher lock");
        match kind {
            KIND_SEALED => {}
            KIND_SEALED_REKEY => {
                cipher.force_rekey();
                self.last_rekey_ms.store(now_ms, Ordering::Relaxed);
            }
            _ => return Err(ChannelError::Malformed),
        }
        cipher.decrypt(rest).map_err(|_| ChannelError::Decrypt)
    }
}

/// One established channel with one peer (decision 0005): requests this end sends and the replies to them use one
/// pair of counters, requests the peer sends and this end's replies another, so the two flows never share a counter.
pub struct Session {
    pub peer: Address,
    pub peer_id: PeerId,
    mac: [u8; 32],
    requesting: Pair,
    replying: Pair,
    rekey_after_ms: u64,
}

impl Session {
    pub fn from_keys(peer: Address, peer_id: PeerId, keys: ChannelKeys, rekey_messages: u64, rekey_seconds: u64, now_ms: u64) -> Session {
        Session {
            peer,
            peer_id,
            mac: keys.mac,
            requesting: Pair::new(keys.requests, rekey_messages, now_ms),
            replying: Pair::new(keys.replies, rekey_messages, now_ms),
            rekey_after_ms: rekey_seconds.saturating_mul(1000),
        }
    }

    /// The key for H1 (master 7.1).
    pub fn mac_key(&self) -> [u8; 32] {
        self.mac
    }

    /// A request this end sends.
    pub fn seal_request(&self, now_ms: u64, plain_body: &[u8]) -> Vec<u8> {
        self.requesting.seal(now_ms, self.rekey_after_ms, plain_body)
    }

    /// The peer's reply to a request this end sent. After an error the session must be dropped.
    pub fn open_reply(&self, now_ms: u64, body: &[u8]) -> Result<Vec<u8>, ChannelError> {
        self.requesting.open(now_ms, body)
    }

    /// A request the peer sent. After an error the session must be dropped: its counters are no longer trustworthy.
    pub fn open_request(&self, now_ms: u64, body: &[u8]) -> Result<Vec<u8>, ChannelError> {
        self.replying.open(now_ms, body)
    }

    /// This end's reply to a request the peer sent.
    pub fn seal_reply(&self, now_ms: u64, plain_body: &[u8]) -> Vec<u8> {
        self.replying.seal(now_ms, self.rekey_after_ms, plain_body)
    }
}

/// Half-finished handshake on the responder side (hello 1 answered, hello 3 not yet received).
pub struct PendingResponder {
    pub initiator_eph: [u8; 32],
    pub eph: Ephemeral,
    pub responder_eph: [u8; 32],
}

/// All sessions of one node.
#[derive(Default)]
pub struct Sessions {
    by_address: Mutex<HashMap<Address, Arc<Session>>>,
    by_peer: Mutex<HashMap<PeerId, Address>>,
    pending: Mutex<HashMap<Address, PendingResponder>>,
}

impl Sessions {
    pub fn install(&self, session: Session) -> Arc<Session> {
        let session = Arc::new(session);
        self.by_peer.lock().expect("lock").insert(session.peer_id, session.peer);
        self.by_address.lock().expect("lock").insert(session.peer, session.clone());
        session
    }

    pub fn get(&self, peer: &Address) -> Option<Arc<Session>> {
        self.by_address.lock().expect("lock").get(peer).cloned()
    }

    pub fn for_peer_id(&self, id: &PeerId) -> Option<Arc<Session>> {
        let address = *self.by_peer.lock().expect("lock").get(id)?;
        self.get(&address)
    }

    pub fn close(&self, peer: &Address) {
        if let Some(s) = self.by_address.lock().expect("lock").remove(peer) {
            self.by_peer.lock().expect("lock").remove(&s.peer_id);
        }
        self.pending.lock().expect("lock").remove(peer);
    }

    pub fn close_peer_id(&self, id: &PeerId) {
        let address = self.by_peer.lock().expect("lock").remove(id);
        if let Some(a) = address {
            self.by_address.lock().expect("lock").remove(&a);
        }
    }

    pub fn count(&self) -> usize {
        self.by_address.lock().expect("lock").len()
    }

    pub fn set_pending(&self, initiator: Address, pending: PendingResponder) {
        self.pending.lock().expect("lock").insert(initiator, pending);
    }

    pub fn take_pending(&self, initiator: &Address) -> Option<PendingResponder> {
        self.pending.lock().expect("lock").remove(initiator)
    }
}

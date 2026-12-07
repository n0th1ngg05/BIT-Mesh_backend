//! Choosing the route to a peer (IP or LoRa relay) and serving requests that arrive over the relay.
//!
//! A relay route appears to the rest of the crate as a synthetic `PeerId` (identity multihash of `bm-relay` and the relay id,
//! which cannot clash with a real key's id), so the secure-channel code is the same on both routes.
use std::sync::Arc;

use bitmesh_contracts::{Address, Envelope, ErrorCode, NetError};
use libp2p::PeerId;

use crate::codec::encode_envelopes;
use crate::events::{NetEvent, ReplyHandle};
use crate::relay::{carried, RelayRequest, RelayTransport};
use crate::swarm::{handle_request, Inbound, Shared};

const TAG: &[u8; 8] = b"bm-relay";

pub(crate) fn relay_peer_id(relay_id: u16) -> PeerId {
    let mut bytes = vec![0x00, 10];
    bytes.extend_from_slice(TAG);
    bytes.extend(relay_id.to_be_bytes());
    PeerId::from_bytes(&bytes).expect("an identity multihash of ten bytes is a valid peer id")
}

pub(crate) fn relay_id_of(peer: &PeerId) -> Option<u16> {
    let b = peer.to_bytes();
    (b.len() == 12 && b[0] == 0x00 && b[1] == 10 && &b[2..10] == TAG).then(|| u16::from_be_bytes([b[10], b[11]]))
}

/// `/bitmesh-relay/<id>` → `<id>`.
pub(crate) fn parse_relay_entry(entry: &str) -> Option<u16> {
    entry.strip_prefix("/bitmesh-relay/")?.parse().ok()
}

/// The peer to talk to: the relay while the peer is marked as reached through it, otherwise the IP peer, otherwise the
/// relay if that is all that is known.
pub(crate) fn peer_for(shared: &Shared, to: &Address) -> Option<PeerId> {
    let relay = shared.relay_routes.read().expect("relay lock").get(to).copied();
    if shared.via_relay.read().expect("relay lock").contains(to) {
        if let Some(id) = relay {
            return Some(relay_peer_id(id));
        }
    }
    shared.peers.read().expect("peers lock").get(to).copied().or_else(|| relay.map(relay_peer_id))
}

pub(crate) fn can_fall_back(shared: &Shared, to: &Address, env: &Envelope) -> bool {
    shared.relay.read().expect("relay lock").is_some()
        && shared.relay_routes.read().expect("relay lock").contains_key(to)
        && !shared.via_relay.read().expect("relay lock").contains(to)
        && env.msg_type().is_ok_and(carried)
}

/// Marks `to` as reached through the relay and ends its IP session (a session's counters belong to one route).
pub(crate) fn switch_to_relay(shared: &Shared, to: &Address) {
    shared.via_relay.write().expect("relay lock").insert(*to);
    shared.sessions.close(to);
}

pub(crate) async fn exchange_relay(shared: &Shared, relay_id: u16, bytes: &[u8]) -> Result<Vec<u8>, NetError> {
    let transport = shared.relay.read().expect("relay lock").clone().ok_or_else(|| NetError::Unreachable("no relay attached".into()))?;
    transport.request(relay_id, bytes, shared.request_timeout).await
}

pub(crate) fn attach(shared: &Arc<Shared>, transport: Arc<RelayTransport>) {
    let Some(mut rx) = transport.take_incoming() else { return };
    *shared.relay.write().expect("relay lock") = Some(transport.clone());
    let shared = shared.clone();
    tokio::spawn(async move {
        while let Some(req) = rx.recv().await {
            serve(&shared, &transport, req);
        }
    });
}

fn serve(shared: &Arc<Shared>, transport: &Arc<RelayTransport>, req: RelayRequest) {
    let RelayRequest { from_relay, corr, body } = req;
    let peer = relay_peer_id(from_relay);
    match handle_request(shared, peer, &body) {
        Inbound::Reply(bytes) => {
            let _ = transport.respond(from_relay, corr, &bytes);
        }
        Inbound::Deliver { from, env, session } => {
            let (t, sh) = (transport.clone(), shared.clone());
            if !env.msg_type().is_ok_and(carried) {
                let err = sh.error_envelope(ErrorCode::Malformed, "this message type is not carried over the relay");
                let _ = t.respond(from_relay, corr, &session.seal_reply(sh.clock.now_ms(), &encode_envelopes(&[err])));
                sh.dropped.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
                return;
            }
            let (reply, rx) = ReplyHandle::new();
            let timeout = shared.request_timeout;
            tokio::spawn(async move {
                let envs = tokio::time::timeout(timeout, rx).await.ok().and_then(|r| r.ok()).unwrap_or_default();
                let _ = t.respond(from_relay, corr, &session.seal_reply(sh.clock.now_ms(), &encode_envelopes(&envs)));
            });
            shared.emit(NetEvent::Request { from, env, reply });
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relay_peer_ids_round_trip_and_never_look_like_real_peers() {
        for id in [0u16, 1, 0x1234, 0xFFFE] {
            let p = relay_peer_id(id);
            assert_eq!(relay_id_of(&p), Some(id));
        }
        let real = PeerId::random();
        assert_eq!(relay_id_of(&real), None);
    }

    #[test]
    fn directory_entries_name_relays() {
        assert_eq!(parse_relay_entry("/bitmesh-relay/42"), Some(42));
        assert_eq!(parse_relay_entry("/bitmesh-relay/70000"), None);
        assert_eq!(parse_relay_entry("/ip4/1.2.3.4/tcp/9"), None);
    }
}

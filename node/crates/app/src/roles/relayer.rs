//! Relayer: answers directory lookups (master 8.3 step 1).
use bitmesh_contracts::{ByteList, DirectoryLookup, DirectoryResult, Envelope, Mac6, MsgType};
use ssz::{Decode, Encode};

use crate::runtime::Node;

impl Node {
    pub(crate) fn on_directory_lookup(&mut self, env: Envelope) -> Vec<Envelope> {
        let Some(c) = &self.ctx else { return vec![self.ok_reply(4)] };
        if !c.roles.relayers.contains(&self.me) {
            return vec![self.ok_reply(2)];
        }
        let Ok(q) = DirectoryLookup::from_ssz_bytes(env.payload.as_slice()) else { return vec![self.ok_reply(1)] };
        let found = c.members.contains(&q.address);
        let report = self.known.get(&q.address).map(|r| &r.report);
        let result = DirectoryResult {
            found,
            address: q.address,
            peer_id: report.map(|r| r.peer_id.clone()).unwrap_or_default(),
            multiaddrs: report.map(|r| r.multiaddrs.clone()).unwrap_or_default(),
            mac: report.map(|r| r.mac).unwrap_or_else(Mac6::default),
        };
        let _ = ByteList::<ssz_types::typenum::U64>::empty();
        vec![self.seal(MsgType::DirectoryResult, result.as_ssz_bytes())]
    }
}

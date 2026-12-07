//! Pool directory (master 8.4): who is reachable how; kept by the primary and replicated (kind 1; kind 5 for
//! a member that joins later and becomes stand-by).
use bitmesh_contracts::Address;

use crate::{Action, Whiteboard};

pub(crate) const KIND_DIRECTORY: u8 = 1;
pub(crate) const KIND_MEMBER_JOINED: u8 = 5;

impl Whiteboard {
    pub(crate) fn on_directory(&mut self, address: Address, entry: Vec<u8>) -> Vec<Action> {
        if !self.primary_mode {
            return vec![];
        }
        let mut body = address.0.to_vec();
        body.extend_from_slice(&entry);
        self.directory.insert(address, entry);
        vec![self.replicate(KIND_DIRECTORY, body)]
    }

    pub(crate) fn on_member_joined(&mut self, address: Address) -> Vec<Action> {
        if !self.primary_mode {
            return vec![];
        }
        self.add_standby(address);
        vec![self.replicate(KIND_MEMBER_JOINED, address.0.to_vec())]
    }

    pub(crate) fn add_standby(&mut self, address: Address) {
        let known = self.roles.validators.contains(&address)
            || self.roles.relayers.contains(&address)
            || self.roles.backups.contains(&address)
            || self.roles.primary == address
            || self.standby.contains(&address);
        if !known {
            self.standby.push(address);
        }
    }

    pub(crate) fn apply_directory(&mut self, body: &[u8]) {
        if body.len() >= 20 {
            let mut a = [0u8; 20];
            a.copy_from_slice(&body[..20]);
            self.directory.insert(Address(a), body[20..].to_vec());
        }
    }
}

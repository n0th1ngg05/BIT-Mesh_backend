//! The device's own history for `DeviceHistory` (master 6.2, proposal P-37).
use std::collections::HashSet;

use bitmesh_contracts::{tx_id, Decision, DeviceHistory, SignedTx};
use bitmesh_storage::MyTx;
use ssz::Encode;
use ssz_types::VariableList;

use crate::engine::MAX_PAYLOAD;

/// Lists in a message (master 6.2).
const MAX_ITEMS: usize = 4096;
/// Room left for the two list offsets of the container.
const OVERHEAD: usize = 64;

/// My transactions and the decisions made about them, in as many messages as the limits need (4096 of each per message and
/// 1 MiB per message). Decisions about other people's transactions are left out [OPEN-063].
pub fn build_history(mine: &[MyTx], decisions: &[Decision]) -> Vec<DeviceHistory> {
    let ids: HashSet<_> = mine.iter().map(|m| m.tx_id).collect();
    let mut chunks = vec![];
    let (mut txs, mut decs): (Vec<SignedTx>, Vec<Decision>) = (vec![], vec![]);
    let mut size = OVERHEAD;
    let mut flush = |txs: &mut Vec<SignedTx>, decs: &mut Vec<Decision>, size: &mut usize| {
        if !txs.is_empty() || !decs.is_empty() {
            chunks.push(DeviceHistory {
                txs: VariableList::new(std::mem::take(txs)).expect("at most 4096"),
                decisions: VariableList::new(std::mem::take(decs)).expect("at most 4096"),
            });
        }
        *size = OVERHEAD;
    };
    for m in mine {
        let n = m.tx.as_ssz_bytes().len() + 4;
        if txs.len() >= MAX_ITEMS || size + n > MAX_PAYLOAD {
            flush(&mut txs, &mut decs, &mut size);
        }
        size += n;
        txs.push(m.tx.clone());
    }
    for d in decisions.iter().filter(|d| ids.contains(&tx_id(&d.tx.body))) {
        let n = d.as_ssz_bytes().len() + 4;
        if decs.len() >= MAX_ITEMS || size + n > MAX_PAYLOAD {
            flush(&mut txs, &mut decs, &mut size);
        }
        size += n;
        decs.push(d.clone());
    }
    flush(&mut txs, &mut decs, &mut size);
    chunks
}

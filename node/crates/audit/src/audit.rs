use std::sync::Arc;

use bitmesh_contracts::{Address, AuditKind, AuditRecord, ByteList, Clock, Hash32};

use crate::EventBody;

/// Makes audit records stamped with the node clock. Storing them is the caller's job.
pub struct AuditLog {
    clock: Arc<dyn Clock>,
}

impl AuditLog {
    pub fn new(clock: Arc<dyn Clock>) -> Self {
        AuditLog { clock }
    }

    /// `detail` is cut to 256 bytes on a character boundary (the field limit of `AuditRecord`).
    pub fn record(&self, kind: AuditKind, pool_id: Hash32, subject: Address, detail: &str) -> AuditRecord {
        let mut end = detail.len().min(256);
        while !detail.is_char_boundary(end) {
            end -= 1;
        }
        AuditRecord {
            kind: kind.code(),
            time_ms: self.clock.now_ms(),
            pool_id,
            subject,
            detail: ByteList::new(detail.as_bytes()[..end].to_vec()).expect("at most 256 bytes"),
        }
    }
}

/// Which audit kind (if any) goes with a telemetry event. Heartbeats, mode changes, network interruptions
/// and the like have none and are never audited [P-41].
pub fn audit_kind_for(e: &EventBody) -> Option<AuditKind> {
    Some(match e {
        EventBody::NodeJoined { .. } => AuditKind::NodeJoined,
        EventBody::NodeLeft { .. } => AuditKind::NodeLeft,
        EventBody::ElectionResult { .. } => AuditKind::ElectionResult,
        EventBody::VoteCast { .. } => AuditKind::VoteRecord,
        EventBody::TxDecided { approved: true, .. } => AuditKind::TxApproved,
        EventBody::TxDecided { approved: false, .. } => AuditKind::TxRejected,
        EventBody::Suspicious { .. } => AuditKind::Suspicious,
        EventBody::WhiteboardChange { .. } => AuditKind::WhiteboardChange,
        EventBody::SyncProgress { .. } => AuditKind::SyncEvent,
        _ => return None,
    })
}

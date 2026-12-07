"""Pool sync intake (master 8.5): `handle_sync_batch`, `handle_sync_complete`, `handle_device_history`.

A batch is verified completely before anything is written, so a refused batch changes nothing. Accepted decisions are stored
as `transactions(source=pool, status=pending)`; the pool's members are locked at the first batch (accounts.pool_locked_pool_id)
and unlocked by the replay (phase 5 task 3). Everything is idempotent: a block central already holds is skipped after its
hash is compared, so a resend after a lost acknowledgement is harmless. Readings [OPEN-065] to [OPEN-067].
"""
from __future__ import annotations

from typing import Callable

from bitmesh_contracts.codes import AuditKind, ErrorCode
from bitmesh_contracts.config import Config, Mode
from bitmesh_contracts.ids import container_hash, tx_id
from bitmesh_contracts.messages import DeviceHistory, SyncAck, SyncBatch, SyncComplete
from bitmesh_contracts.types import Hash32

from central.processing.errors import CentralError
from central.records.repo import Records
from central.sync_intake.verify import Refused, Stored, verify_batch

BLOCK_KIND = "sync_block"  # audit rows that remember the hash of every stored block [OPEN-066]


def _conflict(why: str) -> CentralError:
    return CentralError(ErrorCode.CONFLICT, why[:256])


class SyncIntake:
    def __init__(self, records: Records, config: Config, mode: Mode, replay: Callable | None = None):
        self.records = records
        self.config = config
        self.mode = mode
        # `replay(conn, pool_id, now_ms)` runs at SyncComplete (phase 5 task 3)
        self.replay = replay

    def _stored(self, conn, pool_id: bytes) -> Stored:
        pool = self.records.get_pool(conn, pool_id, for_update=True)
        if pool is None:
            return Stored()
        hashes = {int(a.detail["height"]): bytes.fromhex(a.detail["hash"]) for a in self.records.audit_for_pool(conn, pool_id, BLOCK_KIND)}
        return Stored(pool.last_height, self.records.max_pool_seq(conn, pool_id), hashes)

    def handle_sync_batch(self, conn, batch: SyncBatch, now_ms: int, sender: bytes | None = None) -> SyncAck:
        info = batch.pool_info
        pool_id = bytes(info.pool_id)
        members = [bytes(a) for a in info.members]
        if sender is not None and bytes(sender) not in members:
            raise CentralError(ErrorCode.UNAUTHORISED, "only a member of the pool may upload its chain")
        stored = self._stored(conn, pool_id)
        if stored.last_height > 0 and self.records.get_pool(conn, pool_id).completed_ms is not None:
            return SyncAck(pool_id=info.pool_id, up_to_height=stored.last_height)  # settled already; a late resend changes nothing
        try:
            verified = verify_batch(batch, self.config, self.mode, lambda a: self.records.get_device(conn, a), stored)
        except Refused as exc:
            raise _conflict(str(exc)) from None

        created = False
        if self.records.get_pool(conn, pool_id) is None:
            self.records.insert_pool(conn, pool_id, int(info.formed_ms), ["0x" + m.hex() for m in members])
            refused = self.records.lock_members(conn, pool_id, members)
            created = True
            for a in refused:
                self.records.insert_audit(conn, pool_id, "sync_event", now_ms, a, {"kind": "member_locked_elsewhere", "text": "member already locked to another pool"})
            for a in verified.revoked_members:
                self.records.insert_audit(conn, pool_id, "suspicious", now_ms, a, {"kind": "member_revoked", "text": "member is revoked now; revocation time unknown"})
        for block, h in zip(verified.new_blocks, verified.new_hashes):
            height = int(block.height)
            for d in block.decisions:
                body = d.tx.body
                if not self.records.insert_transaction_if_absent(
                        conn, bytes(tx_id(body)), "pool", pool_id, height, int(d.seq), "pending", d.encode_bytes(), now_ms):
                    self.records.insert_audit(conn, pool_id, "suspicious", now_ms, bytes(body.sender),
                                              {"kind": "tx_already_known", "text": f"transaction in block {height} was already stored"})
            self.records.insert_audit(conn, pool_id, BLOCK_KIND, int(block.time_ms), None, {"height": height, "hash": h.hex()})
        if verified.new_blocks:
            self.records.set_pool_height(conn, pool_id, int(verified.new_blocks[-1].height))
        self._store_audit(conn, batch, pool_id)
        if created or verified.new_blocks:
            self.records.insert_audit(conn, pool_id, "sync_event", now_ms, None,
                                      {"kind": "batch_accepted", "text": f"{len(verified.new_blocks)} new blocks from height {int(batch.from_height)}"})
        pool = self.records.get_pool(conn, pool_id)
        return SyncAck(pool_id=info.pool_id, up_to_height=pool.last_height)

    def _store_audit(self, conn, batch: SyncBatch, pool_id: bytes) -> None:
        """The pool's own audit records, deduplicated by (time, subject, detail)."""
        known = {(a.time_ms, a.subject, a.kind, a.detail.get("text")) for a in self.records.audit_for_pool(conn, pool_id)
                 if isinstance(a.detail, dict) and a.detail.get("kind") == "pool_audit"}
        for r in batch.audit:
            if bytes(r.pool_id) != pool_id:
                continue
            try:
                kind = AuditKind(int(r.kind)).name.lower()
            except ValueError:
                kind = f"kind_{int(r.kind)}"
            detail = {"kind": "pool_audit", "audit_kind": kind, "text": bytes(r.detail).decode("utf-8", "replace")}
            key = (int(r.time_ms), bytes(r.subject), kind, detail["text"])
            if key in known:
                continue
            known.add(key)
            self.records.insert_audit(conn, pool_id, kind, int(r.time_ms), bytes(r.subject), detail)

    def handle_sync_complete(self, conn, msg: SyncComplete, now_ms: int, sender: bytes | None = None) -> None:
        pool_id = bytes(msg.pool_id)
        pool = self.records.get_pool(conn, pool_id, for_update=True)
        if pool is None:
            raise _conflict("no pool with this id has uploaded anything")
        if sender is not None and ("0x" + bytes(sender).hex()) not in pool.members:
            raise CentralError(ErrorCode.UNAUTHORISED, "only a member of the pool may complete its sync")
        if int(msg.final_height) != pool.last_height:
            raise _conflict(f"final height {int(msg.final_height)} but central holds blocks up to {pool.last_height}")
        if pool.completed_ms is not None:
            return  # idempotent: the replay already ran
        self.records.insert_audit(conn, pool_id, "sync_event", now_ms, None, {"kind": "sync_complete", "text": f"final height {pool.last_height}"})
        if self.replay is not None:
            self.replay(conn, pool_id, now_ms)

    def handle_device_history(self, conn, hist: DeviceHistory, now_ms: int, sender: bytes | None = None) -> None:
        """A device's own transactions and decisions are compared with the chain central holds and recorded in the audit.
        They never add transactions or move money [OPEN-067]."""
        subject = None if sender is None else bytes(sender)
        for d in hist.decisions:
            pool_id = bytes(d.pool_id)
            row = self.records.get_transaction(conn, bytes(tx_id(d.tx.body)))
            same = row is not None and row.pool_id == pool_id and row.seq == int(d.seq) and row.bytes == d.encode_bytes()
            self.records.insert_audit(conn, pool_id, "sync_event", now_ms, subject, {
                "kind": "history_matches" if same else "history_unmatched", "text": f"decision {int(d.seq)}", "tx_id": "0x" + bytes(tx_id(d.tx.body)).hex()})
        for tx in hist.txs:
            row = self.records.get_transaction(conn, bytes(tx_id(tx.body)))
            if row is None:
                self.records.insert_audit(conn, None, "sync_event", now_ms, subject, {
                    "kind": "history_unmatched", "text": "transaction not in the chain", "tx_id": "0x" + bytes(tx_id(tx.body)).hex()})

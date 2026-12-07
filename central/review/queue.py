"""The review queue (master 8.5): flagged transactions wait here for an operator."""
from __future__ import annotations

from central.records.repo import Records


def open_review(conn, tx_id: bytes, reason: str, now_ms: int, records: Records | None = None) -> int:
    """A new `open` review for a flagged transaction; returns its id. (The plan's signature has no `now_ms`; the row needs a time.)"""
    return (records or Records()).insert_review(conn, bytes(tx_id), reason, now_ms)

"""Repository for the central database. Every method takes an open SQLAlchemy connection, so one request can do all
its writes in one database transaction (phase 3 constraint)."""
from __future__ import annotations

from dataclasses import dataclass
from typing import Any

from sqlalchemy import select, update
from sqlalchemy.engine import Connection

from . import schema


@dataclass(frozen=True)
class Account:
    address: bytes
    balance: int
    last_nonce: int
    pool_locked_pool_id: bytes | None


@dataclass(frozen=True)
class Device:
    address: bytes
    signing_key: bytes
    encryption_key: bytes
    attestation: int
    issued_ms: int
    expires_ms: int
    revoked: bool


@dataclass(frozen=True)
class TransactionRow:
    tx_id: bytes
    source: str
    pool_id: bytes | None
    height: int | None
    seq: int | None
    status: str
    bytes: bytes
    created_ms: int


@dataclass(frozen=True)
class AuditRow:
    id: int
    pool_id: bytes | None
    kind: str
    time_ms: int
    subject: bytes | None
    detail: Any


@dataclass(frozen=True)
class PoolRow:
    pool_id: bytes
    formed_ms: int
    members: list
    last_height: int
    completed_ms: int | None


@dataclass(frozen=True)
class ReviewRow:
    id: int
    tx_id: bytes
    reason: str
    state: str
    notes: str
    created_ms: int
    decided_by: str | None
    decided_ms: int | None


@dataclass(frozen=True)
class KeyRow:
    key_id: bytes
    kind: str
    public_key: bytes
    private_key_path: str
    valid_until_ms: int


def _account(row) -> Account:
    return Account(bytes(row.address), int(row.balance), int(row.last_nonce),
                   None if row.pool_locked_pool_id is None else bytes(row.pool_locked_pool_id))


class Records:
    # ------------------------------------------------------------ accounts
    def get_account(self, conn: Connection, address: bytes) -> Account | None:
        row = conn.execute(select(schema.accounts).where(schema.accounts.c.address == address)).first()
        return None if row is None else _account(row)

    def lock_account(self, conn: Connection, address: bytes) -> Account:
        """`SELECT ... FOR UPDATE`: holds the row until the transaction ends. Raises `KeyError` if unknown."""
        row = conn.execute(select(schema.accounts).where(schema.accounts.c.address == address).with_for_update()).first()
        if row is None:
            raise KeyError(address)
        return _account(row)

    def lock_account_if_any(self, conn: Connection, address: bytes) -> Account | None:
        """Like `lock_account` (row locked `FOR UPDATE`) but `None` for an unknown address."""
        row = conn.execute(select(schema.accounts).where(schema.accounts.c.address == address).with_for_update()).first()
        return None if row is None else _account(row)

    def upsert_account(self, conn: Connection, a: Account) -> None:
        from sqlalchemy.dialects.postgresql import insert

        stmt = insert(schema.accounts).values(
            address=a.address, balance=a.balance, last_nonce=a.last_nonce, pool_locked_pool_id=a.pool_locked_pool_id)
        conn.execute(stmt.on_conflict_do_update(
            index_elements=["address"],
            set_={"balance": stmt.excluded.balance, "last_nonce": stmt.excluded.last_nonce,
                  "pool_locked_pool_id": stmt.excluded.pool_locked_pool_id}))

    # ------------------------------------------------------------ devices
    def insert_device(self, conn: Connection, address: bytes, signing_key: bytes, encryption_key: bytes,
                      attestation: int, issued_ms: int, expires_ms: int) -> None:
        conn.execute(schema.devices.insert().values(
            address=address, signing_key=signing_key, encryption_key=encryption_key, attestation=attestation,
            issued_ms=issued_ms, expires_ms=expires_ms, revoked=False))

    def get_device(self, conn: Connection, address: bytes) -> Device | None:
        r = conn.execute(select(schema.devices).where(schema.devices.c.address == address)).first()
        if r is None:
            return None
        return Device(bytes(r.address), bytes(r.signing_key), bytes(r.encryption_key), int(r.attestation),
                      int(r.issued_ms), int(r.expires_ms), bool(r.revoked))

    def upsert_device(self, conn: Connection, address: bytes, signing_key: bytes, encryption_key: bytes, attestation: int,
                      issued_ms: int, expires_ms: int) -> None:
        """Insert a device, or refresh keys and validity of a known one. Never changes `revoked`."""
        from sqlalchemy.dialects.postgresql import insert

        stmt = insert(schema.devices).values(
            address=address, signing_key=signing_key, encryption_key=encryption_key, attestation=attestation,
            issued_ms=issued_ms, expires_ms=expires_ms, revoked=False)
        conn.execute(stmt.on_conflict_do_update(
            index_elements=["address"],
            set_={"signing_key": stmt.excluded.signing_key, "encryption_key": stmt.excluded.encryption_key,
                  "attestation": stmt.excluded.attestation, "issued_ms": stmt.excluded.issued_ms,
                  "expires_ms": stmt.excluded.expires_ms}))

    def ensure_account(self, conn: Connection, address: bytes) -> Account:
        """The account, created with balance 0 and nonce 0 if it does not exist (safe under concurrent calls)."""
        from sqlalchemy.dialects.postgresql import insert

        conn.execute(insert(schema.accounts).values(address=address, balance=0, last_nonce=0, pool_locked_pool_id=None)
                     .on_conflict_do_nothing(index_elements=["address"]))
        account = self.get_account(conn, address)
        assert account is not None
        return account

    def revoke_device(self, conn: Connection, address: bytes) -> None:
        conn.execute(update(schema.devices).where(schema.devices.c.address == address).values(revoked=True))

    def list_revoked(self, conn: Connection) -> list[bytes]:
        rows = conn.execute(select(schema.devices.c.address).where(schema.devices.c.revoked).order_by(schema.devices.c.address))
        return [bytes(r.address) for r in rows]

    # ------------------------------------------------------------ transactions
    def insert_transaction(self, conn: Connection, tx_id: bytes, source: str, pool_id: bytes | None, height: int | None,
                           seq: int | None, status: str, data: bytes, created_ms: int) -> None:
        conn.execute(schema.transactions.insert().values(
            tx_id=tx_id, source=source, pool_id=pool_id, height=height, seq=seq, status=status, bytes=data,
            created_ms=created_ms))

    def get_transaction(self, conn: Connection, tx_id: bytes) -> TransactionRow | None:
        r = conn.execute(select(schema.transactions).where(schema.transactions.c.tx_id == tx_id)).first()
        return None if r is None else self._tx(r)

    @staticmethod
    def _tx(r) -> TransactionRow:
        return TransactionRow(bytes(r.tx_id), r.source, None if r.pool_id is None else bytes(r.pool_id), r.height, r.seq,
                              r.status, bytes(r.bytes), int(r.created_ms))

    def list_transactions(self, conn: Connection, limit: int = 50, before: int | None = None) -> list[TransactionRow]:
        """Newest first. `before` is a `created_ms` cursor (rows strictly older); rows sharing one millisecond at a
        page boundary can be skipped, which is acceptable for the dashboard's use."""
        q = select(schema.transactions).order_by(schema.transactions.c.created_ms.desc(), schema.transactions.c.tx_id.desc())
        if before is not None:
            q = q.where(schema.transactions.c.created_ms < before)
        return [self._tx(r) for r in conn.execute(q.limit(limit))]

    # ------------------------------------------------------------ audit
    def insert_audit(self, conn: Connection, pool_id: bytes | None, kind: str, time_ms: int, subject: bytes | None,
                     detail: Any) -> int:
        res = conn.execute(schema.audit.insert().values(pool_id=pool_id, kind=kind, time_ms=time_ms, subject=subject, detail=detail)
                           .returning(schema.audit.c.id))
        return int(res.scalar_one())

    def list_audit(self, conn: Connection, limit: int = 50, before: int | None = None) -> list[AuditRow]:
        """Newest first; `before` is an audit `id` cursor."""
        q = select(schema.audit).order_by(schema.audit.c.id.desc())
        if before is not None:
            q = q.where(schema.audit.c.id < before)
        return [AuditRow(int(r.id), None if r.pool_id is None else bytes(r.pool_id), r.kind, int(r.time_ms),
                         None if r.subject is None else bytes(r.subject), r.detail) for r in conn.execute(q.limit(limit))]

    # ------------------------------------------------------------ pools and reviews (read)
    def list_pools(self, conn: Connection, limit: int = 50, before: int | None = None) -> list[PoolRow]:
        """Newest first; `before` is a `formed_ms` cursor."""
        q = select(schema.pools).order_by(schema.pools.c.formed_ms.desc())
        if before is not None:
            q = q.where(schema.pools.c.formed_ms < before)
        return [PoolRow(bytes(r.pool_id), int(r.formed_ms), r.members, int(r.last_height), r.completed_ms)
                for r in conn.execute(q.limit(limit))]

    def list_reviews(self, conn: Connection, limit: int = 50, before: int | None = None) -> list[ReviewRow]:
        """Newest first; `before` is a review `id` cursor."""
        q = select(schema.reviews).order_by(schema.reviews.c.id.desc())
        if before is not None:
            q = q.where(schema.reviews.c.id < before)
        return [ReviewRow(int(r.id), bytes(r.tx_id), r.reason, r.state, r.notes, int(r.created_ms), r.decided_by, r.decided_ms)
                for r in conn.execute(q.limit(limit))]

    def decide_review(self, conn: Connection, review_id: int, state: str, notes: str, decided_by: str,
                      decided_ms: int) -> str:
        """Record an operator decision on an open review. Returns "ok", "missing" or "decided" (already decided)."""
        r = conn.execute(select(schema.reviews.c.state).where(schema.reviews.c.id == review_id).with_for_update()).first()
        if r is None:
            return "missing"
        if r.state != "open":
            return "decided"
        conn.execute(schema.reviews.update().where(schema.reviews.c.id == review_id).values(
            state=state, notes=notes, decided_by=decided_by, decided_ms=decided_ms))
        return "ok"

    def lock_review(self, conn: Connection, review_id: int) -> ReviewRow | None:
        """The review with its row locked `FOR UPDATE` (`None` if unknown)."""
        r = conn.execute(select(schema.reviews).where(schema.reviews.c.id == review_id).with_for_update()).first()
        if r is None:
            return None
        return ReviewRow(int(r.id), bytes(r.tx_id), r.reason, r.state, r.notes, int(r.created_ms), r.decided_by, r.decided_ms)

    def get_review(self, conn: Connection, review_id: int) -> ReviewRow | None:
        r = conn.execute(select(schema.reviews).where(schema.reviews.c.id == review_id)).first()
        if r is None:
            return None
        return ReviewRow(int(r.id), bytes(r.tx_id), r.reason, r.state, r.notes, int(r.created_ms), r.decided_by, r.decided_ms)

    # ------------------------------------------------------------ pools (sync intake, phase 5)
    def get_pool(self, conn: Connection, pool_id: bytes, for_update: bool = False) -> PoolRow | None:
        q = select(schema.pools).where(schema.pools.c.pool_id == pool_id)
        if for_update:
            q = q.with_for_update()
        r = conn.execute(q).first()
        return None if r is None else PoolRow(bytes(r.pool_id), int(r.formed_ms), r.members, int(r.last_height), r.completed_ms)

    def insert_pool(self, conn: Connection, pool_id: bytes, formed_ms: int, members_hex: list[str]) -> None:
        conn.execute(schema.pools.insert().values(pool_id=pool_id, formed_ms=formed_ms, members=members_hex, last_height=0))

    def set_pool_height(self, conn: Connection, pool_id: bytes, last_height: int) -> None:
        conn.execute(update(schema.pools).where(schema.pools.c.pool_id == pool_id).values(last_height=last_height))

    def complete_pool(self, conn: Connection, pool_id: bytes, completed_ms: int) -> None:
        conn.execute(update(schema.pools).where(schema.pools.c.pool_id == pool_id).values(completed_ms=completed_ms))

    def lock_members(self, conn: Connection, pool_id: bytes, members: list[bytes]) -> list[bytes]:
        """Lock every listed account that is not locked yet; returns the addresses that were already locked to another pool."""
        refused: list[bytes] = []
        for a in sorted(members):
            row = conn.execute(select(schema.accounts).where(schema.accounts.c.address == a).with_for_update()).first()
            if row is None:
                continue
            if row.pool_locked_pool_id is None:
                conn.execute(update(schema.accounts).where(schema.accounts.c.address == a).values(pool_locked_pool_id=pool_id))
            elif bytes(row.pool_locked_pool_id) != pool_id:
                refused.append(a)
        return refused

    def unlock_members(self, conn: Connection, pool_id: bytes) -> int:
        res = conn.execute(update(schema.accounts).where(schema.accounts.c.pool_locked_pool_id == pool_id).values(pool_locked_pool_id=None))
        return int(res.rowcount)

    def insert_transaction_if_absent(self, conn: Connection, tx_id: bytes, source: str, pool_id: bytes | None, height: int | None,
                                     seq: int | None, status: str, data: bytes, created_ms: int) -> bool:
        from sqlalchemy.dialects.postgresql import insert

        res = conn.execute(insert(schema.transactions).values(
            tx_id=tx_id, source=source, pool_id=pool_id, height=height, seq=seq, status=status, bytes=data, created_ms=created_ms)
            .on_conflict_do_nothing(index_elements=["tx_id"]))
        return res.rowcount == 1

    def max_pool_seq(self, conn: Connection, pool_id: bytes) -> int:
        from sqlalchemy import func

        v = conn.execute(select(func.max(schema.transactions.c.seq)).where(schema.transactions.c.pool_id == pool_id)).scalar()
        return 0 if v is None else int(v)

    def audit_for_pool(self, conn: Connection, pool_id: bytes, kind: str | None = None) -> list[AuditRow]:
        q = select(schema.audit).where(schema.audit.c.pool_id == pool_id).order_by(schema.audit.c.id)
        if kind is not None:
            q = q.where(schema.audit.c.kind == kind)
        return [AuditRow(int(r.id), None if r.pool_id is None else bytes(r.pool_id), r.kind, int(r.time_ms),
                         None if r.subject is None else bytes(r.subject), r.detail) for r in conn.execute(q)]

    # ------------------------------------------------------------ replay, holds and reviews (phase 5)
    def list_pool_transactions(self, conn: Connection, pool_id: bytes, status: str | None = None) -> list[TransactionRow]:
        """In replay order: block height, then decision seq."""
        q = select(schema.transactions).where(schema.transactions.c.pool_id == pool_id).order_by(
            schema.transactions.c.height, schema.transactions.c.seq)
        if status is not None:
            q = q.where(schema.transactions.c.status == status)
        return [self._tx(r) for r in conn.execute(q)]

    def set_transaction_status(self, conn: Connection, tx_id: bytes, status: str) -> None:
        conn.execute(update(schema.transactions).where(schema.transactions.c.tx_id == tx_id).values(status=status))

    def insert_review(self, conn: Connection, tx_id: bytes, reason: str, created_ms: int) -> int:
        res = conn.execute(schema.reviews.insert().values(tx_id=tx_id, reason=reason, state="open", notes="", created_ms=created_ms)
                           .returning(schema.reviews.c.id))
        return int(res.scalar_one())

    def insert_hold(self, conn: Connection, address: bytes, amount: int, tx_id: bytes) -> int:
        res = conn.execute(schema.holds.insert().values(address=address, amount=amount, tx_id=tx_id, active=True).returning(schema.holds.c.id))
        return int(res.scalar_one())

    def release_holds(self, conn: Connection, tx_id: bytes) -> int:
        res = conn.execute(update(schema.holds).where((schema.holds.c.tx_id == tx_id) & schema.holds.c.active).values(active=False))
        return int(res.rowcount)

    def active_holds(self, conn: Connection, address: bytes) -> int:
        from sqlalchemy import func

        v = conn.execute(select(func.coalesce(func.sum(schema.holds.c.amount), 0)).where(
            (schema.holds.c.address == address) & schema.holds.c.active)).scalar()
        return int(v)

    def spendable(self, conn: Connection, address: bytes) -> int:
        """Balance minus the amounts on hold (never below zero)."""
        a = self.get_account(conn, address)
        return 0 if a is None else max(a.balance - self.active_holds(conn, address), 0)

    # ------------------------------------------------------------ keys
    def insert_key(self, conn: Connection, key_id: bytes, kind: str, public_key: bytes, private_key_path: str,
                   valid_until_ms: int) -> None:
        conn.execute(schema.keys.insert().values(
            key_id=key_id, kind=kind, public_key=public_key, private_key_path=private_key_path, valid_until_ms=valid_until_ms))

    def get_key(self, conn: Connection, key_id: bytes) -> KeyRow | None:
        r = conn.execute(select(schema.keys).where(schema.keys.c.key_id == key_id)).first()
        return None if r is None else self._key(r)

    @staticmethod
    def _key(r) -> KeyRow:
        return KeyRow(bytes(r.key_id), r.kind, bytes(r.public_key), r.private_key_path, int(r.valid_until_ms))

    def list_keys(self, conn: Connection, kind: str) -> list[KeyRow]:
        rows = conn.execute(select(schema.keys).where(schema.keys.c.kind == kind).order_by(schema.keys.c.valid_until_ms))
        return [self._key(r) for r in rows]

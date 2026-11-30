"""Phase 3, task 1: records schema and repository (master 10.2)."""
import threading

import pytest
from sqlalchemy import inspect
from sqlalchemy.exc import DBAPIError

from central.records import schema
from central.records.repo import Account, Records

A, B, C = b"\x01" * 20, b"\x02" * 20, b"\x03" * 20
POOL = b"\x09" * 32


def test_every_table_of_master_10_2_exists(db):
    names = set(inspect(db).get_table_names())
    assert names == {"accounts", "devices", "transactions", "pools", "reviews", "holds", "audit", "keys"}


def test_account_round_trip_and_upsert(db):
    r = Records()
    with db.begin() as conn:
        assert r.get_account(conn, A) is None
        r.upsert_account(conn, Account(A, 100, 0, None))
        r.upsert_account(conn, Account(A, 2**64 - 1, 7, POOL))
    with db.begin() as conn:
        assert r.get_account(conn, A) == Account(A, 2**64 - 1, 7, POOL)


def test_device_insert_get_revoke_list(db):
    r = Records()
    with db.begin() as conn:
        r.insert_device(conn, A, b"\x02" * 33, b"\x03" * 33, 0, 1000, 2000)
        r.insert_device(conn, B, b"\x02" * 33, b"\x03" * 33, 2, 1000, 2000)
        d = r.get_device(conn, A)
        assert (d.address, d.signing_key, d.encryption_key, d.attestation, d.issued_ms, d.expires_ms, d.revoked) == (
            A, b"\x02" * 33, b"\x03" * 33, 0, 1000, 2000, False)
        assert r.get_device(conn, C) is None
        assert r.list_revoked(conn) == []
        r.revoke_device(conn, B)
        assert r.list_revoked(conn) == [B]
        assert r.get_device(conn, B).revoked is True


def test_transactions_are_stored_and_paged_newest_first(db):
    r = Records()
    with db.begin() as conn:
        for i in range(5):
            r.insert_transaction(conn, bytes([i]) * 32, "central", None, None, None, "settled", b"tx%d" % i, 1000 + i)
        page = r.list_transactions(conn, limit=2)
        assert [t.created_ms for t in page] == [1004, 1003]
        older = r.list_transactions(conn, limit=10, before=1003)
        assert [t.created_ms for t in older] == [1002, 1001, 1000]
        assert page[0].source == "central" and page[0].status == "settled" and page[0].bytes == b"tx4"


def test_transaction_source_and_status_are_constrained(db):
    r = Records()
    with pytest.raises(DBAPIError):
        with db.begin() as conn:
            r.insert_transaction(conn, b"\x01" * 32, "elsewhere", None, None, None, "settled", b"", 1)
    with pytest.raises(DBAPIError):
        with db.begin() as conn:
            r.insert_transaction(conn, b"\x01" * 32, "central", None, None, None, "weird", b"", 1)


def test_transaction_id_is_unique(db):
    r = Records()
    with db.begin() as conn:
        r.insert_transaction(conn, b"\x01" * 32, "central", None, None, None, "settled", b"", 1)
    with pytest.raises(DBAPIError):
        with db.begin() as conn:
            r.insert_transaction(conn, b"\x01" * 32, "central", None, None, None, "settled", b"", 2)


def test_audit_round_trip_and_paging(db):
    r = Records()
    with db.begin() as conn:
        for i in range(4):
            r.insert_audit(conn, POOL if i % 2 else None, "credit", 100 + i, A, {"n": i})
        rows = r.list_audit(conn, limit=3)
        assert [a.time_ms for a in rows] == [103, 102, 101]
        assert rows[0].detail == {"n": 3} and rows[0].pool_id == POOL and rows[1].pool_id is None
        before = r.list_audit(conn, limit=10, before=rows[-1].id)
        assert [a.time_ms for a in before] == [100]


def test_pools_reviews_holds_keys_tables_accept_rows(db):
    r = Records()
    with db.begin() as conn:
        conn.execute(schema.pools.insert().values(pool_id=POOL, formed_ms=5, members=[A.hex(), B.hex()], last_height=0))
        conn.execute(schema.reviews.insert().values(tx_id=b"\x01" * 32, reason="bad_nonce", state="open", notes="", created_ms=9))
        conn.execute(schema.holds.insert().values(address=A, amount=5, tx_id=b"\x01" * 32, active=True))
        r.insert_key(conn, b"\x07" * 32, "root", b"\x02" * 33, "keys/root.pem", 0)
        assert r.list_pools(conn, limit=10)[0].pool_id == POOL
        assert r.list_reviews(conn, limit=10)[0].state == "open"
        assert r.get_key(conn, b"\x07" * 32).kind == "root"
        assert r.list_keys(conn, "issuer") == []
    with pytest.raises(DBAPIError):
        with db.begin() as conn:
            conn.execute(schema.reviews.insert().values(tx_id=b"\x01" * 32, reason="x", state="maybe", notes="", created_ms=1))


def test_lock_account_blocks_a_second_connection_until_commit(db):
    r = Records()
    with db.begin() as conn:
        r.upsert_account(conn, Account(A, 50, 0, None))
    first = db.connect()
    trans = first.begin()
    r.lock_account(first, A)
    # a second connection cannot lock the same row while the first holds it
    with db.connect() as second:
        with second.begin():
            second.exec_driver_sql("SET LOCAL lock_timeout = '300ms'")
            with pytest.raises(DBAPIError):
                r.lock_account(second, A)
    # once the first commits, it can
    got = {}

    def later():
        with db.begin() as conn:
            conn.exec_driver_sql("SET LOCAL lock_timeout = '5s'")
            got["acct"] = r.lock_account(conn, A)

    t = threading.Thread(target=later)
    t.start()
    trans.commit()
    first.close()
    t.join(10)
    assert got["acct"].balance == 50


def test_lock_account_of_an_unknown_address_raises(db):
    with db.begin() as conn:
        with pytest.raises(KeyError):
            Records().lock_account(conn, C)

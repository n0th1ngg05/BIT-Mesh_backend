"""Phase 5, task 2: central sync intake (master 8.5) against vectors produced by Rust (`sync-batches.json`)."""
import json
from pathlib import Path

import pytest

from bitmesh_contracts.codes import ErrorCode
from bitmesh_contracts.config import Mode, load_config
from bitmesh_contracts.ids import tx_id
from bitmesh_contracts.messages import DeviceHistory, SyncBatch, SyncComplete
from bitmesh_contracts.types import Address, ByteList, from_hex, from_json
from central.processing.errors import CentralError
from central.records.repo import Account, Records
from central.sync_intake.intake import SyncIntake

ROOT = Path(__file__).resolve().parents[2]
VECTORS = json.loads((ROOT / "contracts" / "test-vectors" / "sync-batches.json").read_text())
CASES = {c["name"]: c for c in VECTORS["cases"]}
POOL = from_hex(VECTORS["pool_id"])
NOW = VECTORS["formed_ms"] + 100_000


def batch(name: str) -> SyncBatch:
    return from_json(SyncBatch, CASES[name]["batch"])


@pytest.fixture
def env(db):
    config = load_config(ROOT / "config", Mode.TESTBENCH, None)
    rec = Records()
    intake = SyncIntake(rec, config, Mode.TESTBENCH)
    with db.begin() as conn:
        for m in VECTORS["members"]:
            rec.insert_device(conn, from_hex(m["address"]), from_hex(m["signing_key"]), from_hex(m["signing_key"]), 0, 0, NOW * 10)
            rec.upsert_account(conn, Account(from_hex(m["address"]), 1_000_000, 0, None))
    return intake, rec, db


def rows(rec, db):
    with db.connect() as conn:
        return {t.tx_id: t for t in rec.list_transactions(conn, 100)}


def test_the_vector_file_has_the_three_cases():
    assert set(CASES) == {"sync/valid_chain", "sync/broken_merkle_root", "sync/forged_vote"}
    assert {n: c["expect"] for n, c in CASES.items()} == {
        "sync/valid_chain": "ok", "sync/broken_merkle_root": "BadMerkleRoot", "sync/forged_vote": "BadVoteSignature"}


def test_a_valid_chain_is_stored_pending_and_acknowledged(env):
    intake, rec, db = env
    b = batch("sync/valid_chain")
    with db.begin() as conn:
        ack = intake.handle_sync_batch(conn, b, NOW)
    assert (bytes(ack.pool_id), int(ack.up_to_height)) == (POOL, 3)
    stored = rows(rec, db)
    assert len(stored) == 6
    assert {t.status for t in stored.values()} == {"pending"}
    assert {t.source for t in stored.values()} == {"pool"} and {t.pool_id for t in stored.values()} == {POOL}
    first = stored[bytes(tx_id(b.blocks[0].decisions[0].tx.body))]
    assert (first.height, first.seq) == (1, 1)
    with db.connect() as conn:
        pool = rec.list_pools(conn)[0]
        assert (pool.pool_id, pool.last_height, pool.completed_ms) == (POOL, 3, None)
        assert len(pool.members) == 7
        # members are locked to the pool from the first batch on
        assert {rec.get_account(conn, from_hex(m["address"])).pool_locked_pool_id for m in VECTORS["members"]} == {POOL}
        audit = [a for a in rec.list_audit(conn, 100) if a.kind != "sync_block"]
        assert len(audit) >= 2


@pytest.mark.parametrize("name,why", [("sync/broken_merkle_root", "BadMerkleRoot"), ("sync/forged_vote", "BadVoteSignature")])
def test_an_invalid_batch_is_refused_with_conflict_and_stores_nothing(env, name, why):
    intake, rec, db = env
    with pytest.raises(CentralError) as e:
        with db.begin() as conn:
            intake.handle_sync_batch(conn, batch(name), NOW)
    assert e.value.code is ErrorCode.CONFLICT and why in e.value.detail
    assert rows(rec, db) == {}
    with db.connect() as conn:
        assert rec.list_pools(conn) == []
        assert rec.get_account(conn, from_hex(VECTORS["members"][0]["address"])).pool_locked_pool_id is None


def test_the_same_batch_twice_changes_nothing(env):
    intake, rec, db = env
    b = batch("sync/valid_chain")
    with db.begin() as conn:
        first = intake.handle_sync_batch(conn, b, NOW)
    before = rows(rec, db)
    with db.connect() as conn:
        audit_before = len(rec.list_audit(conn, 1000))
    with db.begin() as conn:
        second = intake.handle_sync_batch(conn, b, NOW + 5)
    assert int(second.up_to_height) == int(first.up_to_height) == 3
    assert rows(rec, db) == before
    with db.connect() as conn:
        assert len(rec.list_audit(conn, 1000)) == audit_before


def test_a_batch_that_resumes_after_the_acknowledged_height_is_accepted(env):
    intake, rec, db = env
    full = batch("sync/valid_chain")
    first = from_json(SyncBatch, CASES["sync/valid_chain"]["batch"])
    first.blocks = type(full.blocks)(*list(full.blocks)[:2])
    with db.begin() as conn:
        assert int(intake.handle_sync_batch(conn, first, NOW).up_to_height) == 2
    rest = from_json(SyncBatch, CASES["sync/valid_chain"]["batch"])
    rest.from_height = 3
    rest.blocks = type(full.blocks)(*list(full.blocks)[2:])
    with db.begin() as conn:
        assert int(intake.handle_sync_batch(conn, rest, NOW + 1).up_to_height) == 3
    assert len(rows(rec, db)) == 6


def test_a_batch_that_leaves_a_gap_is_refused(env):
    intake, rec, db = env
    full = batch("sync/valid_chain")
    gap = from_json(SyncBatch, CASES["sync/valid_chain"]["batch"])
    gap.from_height = 3
    gap.blocks = type(full.blocks)(*list(full.blocks)[2:])
    with pytest.raises(CentralError) as e:
        with db.begin() as conn:
            intake.handle_sync_batch(conn, gap, NOW)
    assert e.value.code is ErrorCode.CONFLICT and "height" in e.value.detail


def test_a_member_that_never_enrolled_refuses_the_batch(env):
    intake, rec, db = env
    with db.begin() as conn:
        from sqlalchemy import text
        conn.execute(text("DELETE FROM devices WHERE address = :a"), {"a": from_hex(VECTORS["members"][6]["address"])})
    with pytest.raises(CentralError) as e:
        with db.begin() as conn:
            intake.handle_sync_batch(conn, batch("sync/valid_chain"), NOW)
    assert e.value.code is ErrorCode.CONFLICT and "enrolled" in e.value.detail


def test_too_few_ballots_refuse_the_batch(env):
    intake, rec, db = env
    b = batch("sync/valid_chain")
    b.pool_info.ballots = type(b.pool_info.ballots)(*list(b.pool_info.ballots)[:3])  # 3 of 7 is not more than 50%
    with pytest.raises(CentralError) as e:
        with db.begin() as conn:
            intake.handle_sync_batch(conn, b, NOW)
    assert e.value.code is ErrorCode.CONFLICT and "ballot" in e.value.detail


def test_a_wrong_pool_id_refuses_the_batch(env):
    intake, rec, db = env
    b = batch("sync/valid_chain")
    b.pool_info.pool_id = b.pool_info.roles.pool_id.__class__(b"\x01" * 32)
    with pytest.raises(CentralError) as e:
        with db.begin() as conn:
            intake.handle_sync_batch(conn, b, NOW)
    assert e.value.code is ErrorCode.CONFLICT


def test_a_role_change_signed_by_an_outsider_refuses_the_batch(env):
    intake, rec, db = env
    b = batch("sync/valid_chain")
    from bitmesh_contracts.envelope import Envelope, decode_frame, encode_frame
    env0 = decode_frame(bytes(b.pool_info.role_changes[0]))
    env0.sender = Address(from_hex(VECTORS["members"][6]["address"]))  # not the primary or a backup, and not its signature
    b.pool_info.role_changes[0] = ByteList[1024](encode_frame(env0))
    with pytest.raises(CentralError) as e:
        with db.begin() as conn:
            intake.handle_sync_batch(conn, b, NOW)
    assert e.value.code is ErrorCode.CONFLICT and "role change" in e.value.detail


def test_sync_complete_needs_the_final_height_and_then_calls_the_replay_once(env):
    intake, rec, db = env
    calls = []
    intake.replay = lambda conn, pool_id, now_ms: calls.append((bytes(pool_id), now_ms))
    with db.begin() as conn:
        intake.handle_sync_batch(conn, batch("sync/valid_chain"), NOW)
    with pytest.raises(CentralError) as e:
        with db.begin() as conn:
            intake.handle_sync_complete(conn, SyncComplete(pool_id=POOL, final_height=2), NOW)
    assert e.value.code is ErrorCode.CONFLICT and calls == []
    with db.begin() as conn:
        intake.handle_sync_complete(conn, SyncComplete(pool_id=POOL, final_height=3), NOW + 1)
    assert calls == [(POOL, NOW + 1)]


def test_sync_complete_for_an_unknown_pool_is_refused(env):
    intake, rec, db = env
    with pytest.raises(CentralError) as e:
        with db.begin() as conn:
            intake.handle_sync_complete(conn, SyncComplete(pool_id=POOL, final_height=1), NOW)
    assert e.value.code is ErrorCode.CONFLICT


def test_device_history_that_matches_the_chain_is_recorded_and_one_that_does_not_is_flagged_in_the_audit(env):
    intake, rec, db = env
    b = batch("sync/valid_chain")
    with db.begin() as conn:
        intake.handle_sync_batch(conn, b, NOW)
    d = b.blocks[0].decisions[0]
    good = DeviceHistory(txs=[d.tx], decisions=[d])
    with db.begin() as conn:
        intake.handle_device_history(conn, good, NOW + 1, sender=bytes(d.tx.body.sender))
    with db.connect() as conn:
        kinds = [a.detail.get("kind") if isinstance(a.detail, dict) else None for a in rec.list_audit(conn, 100)]
    assert "history_matches" in kinds and "history_unmatched" not in kinds
    foreign = from_json(SyncBatch, CASES["sync/valid_chain"]["batch"]).blocks[0].decisions[0]
    foreign.tx.body.amount = 7  # not what the chain holds
    with db.begin() as conn:
        intake.handle_device_history(conn, DeviceHistory(txs=[], decisions=[foreign]), NOW + 2, sender=bytes(d.tx.body.sender))
    with db.connect() as conn:
        kinds = [a.detail.get("kind") for a in rec.list_audit(conn, 100) if isinstance(a.detail, dict)]
    assert "history_unmatched" in kinds
    assert len(rows(rec, db)) == 6  # history never adds transactions

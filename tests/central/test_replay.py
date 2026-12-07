"""Phase 5, task 3: replay and settlement of an uploaded pool (master 8.5, N-02, P-15)."""
import json
import random
from pathlib import Path

import pytest
from sqlalchemy import text

from bitmesh_contracts.codes import ErrorCode
from bitmesh_contracts.config import Mode, load_config
from bitmesh_contracts.ids import tx_id
from bitmesh_contracts.messages import Decision, SignedTx, SyncBatch, SyncComplete, TxBody
from bitmesh_contracts.types import Address, Hash32, SignatureBytes, from_hex, from_json
from central.processing.errors import CentralError
from central.processing.transactions import TransactionService
from central.records.repo import Account, Records
from central.revalidation.replay import replay_pool
from central.sync_intake.intake import SyncIntake

ROOT = Path(__file__).resolve().parents[2]
CONFIG = load_config(ROOT / "config", Mode.TESTBENCH, None)
CAP = int(CONFIG.get("ledger.offline_cap"))
POOL = b"\x42" * 32
NOW = 1_800_000_000_000


def addr(i: int) -> bytes:
    return bytes([i]) * 20


def make_decision(seq: int, sender: int, receiver: int, nonce: int, amount: int, approved: bool = True) -> Decision:
    body = TxBody(nonce=nonce, timestamp_ms=NOW + seq, sender=Address(addr(sender)), receiver=Address(addr(receiver)), amount=amount)
    tx = SignedTx(body=body, h2=Hash32(b"\x00" * 32), h3=SignatureBytes(b"\x00" * 64))
    return Decision(seq=seq, pool_id=Hash32(POOL), tx=tx, approved=approved, votes=Decision.fields()["votes"]())


@pytest.fixture
def world(db):
    rec = Records()

    def build(balances: dict[int, int], nonces: dict[int, int] | None = None, decisions: list[tuple[Decision, int]] = ()):
        with db.begin() as conn:
            for i, bal in balances.items():
                rec.upsert_account(conn, Account(addr(i), bal, (nonces or {}).get(i, 0), POOL))
            rec.insert_pool(conn, POOL, NOW, ["0x" + addr(i).hex() for i in balances])
            for d, height in decisions:
                rec.insert_transaction_if_absent(conn, bytes(tx_id(d.tx.body)), "pool", POOL, height, int(d.seq), "pending", d.encode_bytes(), NOW)
            rec.set_pool_height(conn, POOL, max([h for _, h in decisions] or [0]))
        return rec

    return rec, build, db


def run(db, rec, now=NOW + 1):
    with db.begin() as conn:
        return replay_pool(conn, POOL, now, CONFIG, rec)


def status_of(db, rec, d: Decision) -> str:
    with db.connect() as conn:
        return rec.get_transaction(conn, bytes(tx_id(d.tx.body))).status


def account(db, rec, i: int) -> Account:
    with db.connect() as conn:
        return rec.get_account(conn, addr(i))


def reviews(db, rec):
    with db.connect() as conn:
        return rec.list_reviews(conn, 100)


def test_a_pool_that_follows_the_rules_settles_completely_and_is_unlocked(world):
    rec, build, db = world
    ds = [make_decision(1, 1, 2, 1, 100), make_decision(2, 1, 3, 2, 200), make_decision(3, 2, 1, 1, 50)]
    build({1: 1000, 2: 1000, 3: 1000}, decisions=[(ds[0], 1), (ds[1], 1), (ds[2], 2)])
    report = run(db, rec)
    assert (report.settled, report.flagged, report.rejected) == (3, 0, 0)
    assert [status_of(db, rec, d) for d in ds] == ["settled"] * 3
    assert (account(db, rec, 1).balance, account(db, rec, 1).last_nonce) == (1000 - 300 + 50, 2)
    assert (account(db, rec, 2).balance, account(db, rec, 3).balance) == (1000 + 100 - 50, 1200)
    assert all(account(db, rec, i).pool_locked_pool_id is None for i in (1, 2, 3))
    with db.connect() as conn:
        assert rec.get_pool(conn, POOL).completed_ms == NOW + 1
    assert reviews(db, rec) == []


def test_a_rejected_decision_moves_nothing(world):
    rec, build, db = world
    d = make_decision(1, 1, 2, 1, 100, approved=False)
    build({1: 1000, 2: 0}, decisions=[(d, 1)])
    report = run(db, rec)
    assert (report.settled, report.rejected) == (0, 1)
    assert status_of(db, rec, d) == "rejected"
    assert (account(db, rec, 1).balance, account(db, rec, 1).last_nonce, account(db, rec, 2).balance) == (1000, 0, 0)


def test_a_nonce_that_central_already_used_is_flagged_with_a_review(world):
    """P-15: the same nonce spent in another pool or at central; the later replay loses."""
    rec, build, db = world
    d = make_decision(1, 1, 2, 1, 100)
    build({1: 1000, 2: 0}, nonces={1: 1}, decisions=[(d, 1)])
    report = run(db, rec)
    assert (report.settled, report.flagged) == (0, 1)
    assert status_of(db, rec, d) == "flagged"
    (r,) = reviews(db, rec)
    assert (r.tx_id, r.state) == (bytes(tx_id(d.tx.body)), "open") and "nonce" in r.reason
    assert (account(db, rec, 1).balance, account(db, rec, 2).balance) == (1000, 0)


def test_the_dependants_of_a_failed_transaction_are_flagged_too(world):
    rec, build, db = world
    # seq 1 asks for more than account 1 has at central; nonces 2 and 3 then no longer follow; account 2 spends money that never arrived
    ds = [make_decision(1, 1, 2, 1, 5000), make_decision(2, 1, 2, 2, 100), make_decision(3, 1, 3, 3, 100), make_decision(4, 2, 3, 1, 10)]
    build({1: 1000, 2: 0, 3: 0}, decisions=[(d, 1) for d in ds])
    report = run(db, rec)
    assert [status_of(db, rec, d) for d in ds] == ["flagged"] * 4
    assert (report.flagged, report.settled) == (4, 0)
    assert len(reviews(db, rec)) == 4
    assert (account(db, rec, 1).balance, account(db, rec, 1).last_nonce) == (1000, 0)


def test_insufficient_balance_and_unknown_account_are_flagged(world):
    rec, build, db = world
    poor, unknown = make_decision(1, 1, 2, 1, 5000), make_decision(2, 3, 9, 1, 1)
    build({1: 100, 2: 0, 3: 100}, decisions=[(poor, 1), (unknown, 1)])
    run(db, rec)
    assert (status_of(db, rec, poor), status_of(db, rec, unknown)) == ("flagged", "flagged")
    reasons = " ".join(r.reason for r in reviews(db, rec))
    assert "balance" in reasons and "unknown" in reasons


def test_the_offline_cap_is_enforced_per_sender_across_the_pool_session(world):
    rec, build, db = world
    ds = [make_decision(i + 1, 1, 2, i + 1, CAP // 2 + 1) for i in range(2)]  # the second pushes the session over the cap
    build({1: CAP * 10, 2: 0}, decisions=[(d, 1) for d in ds])
    run(db, rec)
    assert [status_of(db, rec, d) for d in ds] == ["settled", "flagged"]
    assert "cap" in reviews(db, rec)[0].reason


def test_a_hold_is_placed_on_the_receiver_who_spent_the_money_inside_the_pool_and_it_limits_central_spending(world):
    rec, build, db = world
    lost = make_decision(1, 1, 2, 1, 400)  # fails: nonce 1 was used elsewhere
    spent = make_decision(2, 2, 3, 1, 300)  # the receiver spent it inside the pool (it passes: account 2 has its own money)
    build({1: 1000, 2: 500, 3: 0}, nonces={1: 1}, decisions=[(lost, 1), (spent, 1)])
    report = run(db, rec)
    assert (report.flagged, report.settled, report.holds) == (1, 1, 1)
    with db.connect() as conn:
        holds = [dict(r._mapping) for r in conn.execute(text("SELECT address, amount, tx_id, active FROM holds"))]
    assert [(bytes(h["address"]), int(h["amount"]), bytes(h["tx_id"]), h["active"]) for h in holds] == [(addr(2), 400, bytes(tx_id(lost.tx.body)), True)]
    # account 2 now holds 500 - 300 = 200 and 400 is on hold: it cannot spend at central
    with db.connect() as conn:
        assert rec.spendable(conn, addr(2)) == 0  # max(balance - holds, 0)


def test_replaying_twice_changes_nothing(world):
    rec, build, db = world
    d = make_decision(1, 1, 2, 1, 100)
    build({1: 1000, 2: 0}, decisions=[(d, 1)])
    run(db, rec)
    again = run(db, rec, NOW + 9)
    assert (again.settled, again.flagged, again.rejected) == (0, 0, 0)
    assert account(db, rec, 1).balance == 900


def test_the_vector_pool_settles_through_sync_complete(db):
    """Intake and replay together: the Rust-made chain has five approved decisions and one rejected one."""
    vectors = json.loads((ROOT / "contracts" / "test-vectors" / "sync-batches.json").read_text())
    batch = from_json(SyncBatch, next(c for c in vectors["cases"] if c["name"] == "sync/valid_chain")["batch"])
    rec = Records()
    intake = SyncIntake(rec, CONFIG, Mode.TESTBENCH, replay=lambda conn, pool_id, now: replay_pool(conn, pool_id, now, CONFIG, rec))
    with db.begin() as conn:
        for m in vectors["members"]:
            rec.insert_device(conn, from_hex(m["address"]), from_hex(m["signing_key"]), from_hex(m["signing_key"]), 0, 0, NOW * 2)
            rec.upsert_account(conn, Account(from_hex(m["address"]), 1_000_000, 0, None))
    with db.begin() as conn:
        intake.handle_sync_batch(conn, batch, NOW)
    with db.begin() as conn:
        intake.handle_sync_complete(conn, SyncComplete(pool_id=from_hex(vectors["pool_id"]), final_height=3), NOW + 1)
    with db.connect() as conn:
        statuses = sorted(t.status for t in rec.list_transactions(conn, 100))
        assert statuses == ["rejected"] + ["settled"] * 5
        m = [from_hex(x["address"]) for x in vectors["members"]]
        assert rec.get_account(conn, m[6]).balance == 1_000_000 - 100 - 200 - 300 + 50 + 20
        assert rec.get_account(conn, m[6]).pool_locked_pool_id is None
        assert rec.get_pool(conn, from_hex(vectors["pool_id"])).completed_ms == NOW + 1
    # the resend of SyncComplete after settlement is harmless
    with db.begin() as conn:
        intake.handle_sync_complete(conn, SyncComplete(pool_id=from_hex(vectors["pool_id"]), final_height=3), NOW + 2)


@pytest.mark.parametrize("seed", range(30))
def test_random_pools_never_make_a_balance_negative_and_always_settle_every_decision(world, seed):
    rng = random.Random(seed)
    rec, build, db = world
    accounts = list(range(1, 7))
    balances = {i: rng.choice([0, 50, 500, 5000]) for i in accounts}
    nonces = {i: rng.choice([0, 0, 0, 1, 2]) for i in accounts}
    next_nonce = {i: rng.choice([1, 1, 2, 3]) for i in accounts}  # the pool may have started from an out-of-date nonce
    decisions = []
    for seq in range(1, rng.randint(5, 25) + 1):
        s, r = rng.sample(accounts + [9], 2) if rng.random() < 0.05 else rng.sample(accounts, 2)
        if s == 9:
            s = 1
        decisions.append((make_decision(seq, s, r, next_nonce[s], rng.choice([1, 20, 300, 4000, CAP // 3]), approved=rng.random() > 0.15), 1 + seq // 5))
        if rng.random() < 0.9:
            next_nonce[s] += 1
    total_before = sum(balances.values())
    build(balances, nonces, decisions)
    report = run(db, rec)
    with db.connect() as conn:
        rows = rec.list_transactions(conn, 1000)
        final = {i: rec.get_account(conn, addr(i)) for i in accounts}
        open_reviews = rec.list_reviews(conn, 1000)
    assert {t.status for t in rows} <= {"settled", "flagged", "rejected"}
    assert report.settled + report.flagged + report.rejected == len(decisions)
    assert all(a.balance >= 0 and a.pool_locked_pool_id is None for a in final.values())
    assert sum(a.balance for a in final.values()) == total_before  # nothing is created or destroyed
    assert len(open_reviews) == report.flagged == sum(t.status == "flagged" for t in rows)
    for i in accounts:  # applied nonces continue the central nonce without a gap
        applied = sorted(t.seq for t in rows if t.status == "settled" and Decision.decode_bytes(t.bytes).tx.body.sender == addr(i))
        assert final[i].last_nonce == nonces[i] + len(applied)

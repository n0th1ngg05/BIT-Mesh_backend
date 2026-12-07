"""Phase 5, task 4: the review queue and the operator's actions on flagged transactions (master 8.5, 11.1)."""
from pathlib import Path

import pytest
from fastapi.testclient import TestClient

from bitmesh_contracts.config import Mode, load_config
from bitmesh_contracts.ids import tx_id
from central.app import create_app
from central.records.keys import KeyManager
from central.records.repo import Account, Records
from central.review.actions import CannotApply, Insufficient, ReviewClosed, ReviewMissing, decide
from central.review.queue import open_review
from central.revalidation.replay import replay_pool

from test_replay import CONFIG, NOW, POOL, addr, make_decision  # noqa: F401  (shared helpers of the replay tests)

ROOT = Path(__file__).resolve().parents[2]


@pytest.fixture
def flagged(db):
    """Account 1 (balance 100) asks for 400 in the pool; account 2 spent in the pool afterwards, so a hold is placed."""
    rec = Records()
    lost = make_decision(1, 1, 2, 1, 400)
    spent = make_decision(2, 2, 3, 1, 30)
    with db.begin() as conn:
        for i, bal in {1: 100, 2: 500, 3: 0}.items():
            rec.upsert_account(conn, Account(addr(i), bal, 0, POOL))
        rec.insert_pool(conn, POOL, NOW, ["0x" + addr(i).hex() for i in (1, 2, 3)])
        for d in (lost, spent):
            rec.insert_transaction_if_absent(conn, bytes(tx_id(d.tx.body)), "pool", POOL, 1, int(d.seq), "pending", d.encode_bytes(), NOW)
        rec.set_pool_height(conn, POOL, 1)
    with db.begin() as conn:
        report = replay_pool(conn, POOL, NOW + 1, CONFIG, rec)
    assert (report.flagged, report.settled, report.holds) == (1, 1, 1)
    with db.connect() as conn:
        review = rec.list_reviews(conn)[0]
    return rec, db, review, lost


def tx_status(rec, db, d):
    with db.connect() as conn:
        return rec.get_transaction(conn, bytes(tx_id(d.tx.body))).status


def balance(rec, db, i):
    with db.connect() as conn:
        return rec.get_account(conn, addr(i)).balance


def test_open_review_creates_one_open_review(db):
    rec = Records()
    with db.begin() as conn:
        rid = open_review(conn, b"\x07" * 32, "insufficient balance", NOW, rec)
    with db.connect() as conn:
        r = rec.get_review(conn, rid)
    assert (r.tx_id, r.reason, r.state, r.created_ms, r.decided_by) == (b"\x07" * 32, "insufficient balance", "open", NOW, None)


def test_approve_applies_the_transfer_once_balances_allow_and_releases_the_hold(flagged):
    rec, db, review, lost = flagged
    with db.begin() as conn:  # money arrives at central meanwhile
        rec.upsert_account(conn, Account(addr(1), 1000, 0, None))
    with db.begin() as conn:
        done = decide(conn, review.id, "approve", "ops", "both users confirmed by phone", NOW + 5, rec)
    assert (done.state, done.decided_by, done.decided_ms, done.notes) == ("approved", "ops", NOW + 5, "both users confirmed by phone")
    assert tx_status(rec, db, lost) == "settled"
    assert (balance(rec, db, 1), balance(rec, db, 2)) == (600, 500 - 30 + 400)
    with db.connect() as conn:
        assert rec.active_holds(conn, addr(2)) == 0
        assert rec.get_account(conn, addr(1)).last_nonce == 1
        entry = next(a for a in rec.list_audit(conn) if a.kind == "review_decision")
    assert entry.time_ms == NOW + 5 and entry.detail["operator"] == "ops" and entry.detail["action"] == "approve"


def test_approve_without_enough_balance_is_refused_and_changes_nothing(flagged):
    rec, db, review, lost = flagged
    with pytest.raises(Insufficient):
        with db.begin() as conn:
            decide(conn, review.id, "approve", "ops", "", NOW + 5, rec)
    assert tx_status(rec, db, lost) == "flagged" and balance(rec, db, 1) == 100
    with db.connect() as conn:
        assert rec.get_review(conn, review.id).state == "open"
        assert rec.active_holds(conn, addr(2)) == 400


def test_reject_releases_the_hold_and_moves_nothing(flagged):
    rec, db, review, lost = flagged
    with db.begin() as conn:
        done = decide(conn, review.id, "reject", "ops", "user denies it", NOW + 5, rec)
    assert done.state == "rejected" and tx_status(rec, db, lost) == "rejected"
    assert (balance(rec, db, 1), balance(rec, db, 2)) == (100, 470)
    with db.connect() as conn:
        assert rec.active_holds(conn, addr(2)) == 0


def test_hold_keeps_the_transaction_and_the_hold(flagged):
    rec, db, review, lost = flagged
    with db.begin() as conn:
        done = decide(conn, review.id, "hold", "ops", "waiting for the user", NOW + 5, rec)
    assert done.state == "held" and tx_status(rec, db, lost) == "held"
    with db.connect() as conn:
        assert rec.active_holds(conn, addr(2)) == 400


@pytest.mark.parametrize("action", ["approve", "reject", "hold"])
def test_a_closed_review_cannot_be_decided_again(flagged, action):
    rec, db, review, _ = flagged
    with db.begin() as conn:
        decide(conn, review.id, "hold", "ops", "", NOW + 5, rec)
    with pytest.raises(ReviewClosed):
        with db.begin() as conn:
            decide(conn, review.id, action, "ops", "", NOW + 6, rec)


def test_an_unknown_review_and_a_bad_action(db):
    rec = Records()
    with pytest.raises(ReviewMissing):
        with db.begin() as conn:
            decide(conn, 999, "approve", "ops", "", NOW, rec)
    with db.begin() as conn:
        rid = open_review(conn, b"\x09" * 32, "x", NOW, rec)
    with pytest.raises(ValueError):
        with db.begin() as conn:
            decide(conn, rid, "maybe", "ops", "", NOW, rec)
    with pytest.raises(CannotApply):  # approving needs the transaction
        with db.begin() as conn:
            decide(conn, rid, "approve", "ops", "", NOW, rec)


def test_the_http_api_applies_the_decision_and_answers_409_when_closed_and_422_when_the_money_is_missing(flagged, tmp_path):
    rec, db, review, lost = flagged
    config = load_config(ROOT / "config", Mode.TESTBENCH, None)
    app = create_app(config, Mode.TESTBENCH, rec, KeyManager(tmp_path, rec, Mode.TESTBENCH, config, db), db, admin_token="t", clock=lambda: NOW + 9)
    client, auth = TestClient(app), {"Authorization": "Bearer t"}
    body = {"action": "approved", "notes": "ok", "operator": "ops"}
    assert client.post(f"/api/reviews/{review.id}/decision", headers=auth, json=body).status_code == 422
    with db.begin() as conn:
        rec.upsert_account(conn, Account(addr(1), 1000, 0, None))
    r = client.post(f"/api/reviews/{review.id}/decision", headers=auth, json={**body, "action": "approve"})  # both spellings are accepted
    assert r.status_code == 200 and r.json()["state"] == "approved" and r.json()["decided_ms"] == NOW + 9
    assert client.post(f"/api/reviews/{review.id}/decision", headers=auth, json=body).status_code == 409
    assert tx_status(rec, db, lost) == "settled" and balance(rec, db, 1) == 600

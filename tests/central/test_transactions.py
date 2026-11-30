"""Phase 3, task 5: normal-mode transactions at the central server (master 8.5, 11.2)."""
import threading
from pathlib import Path

import pytest
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import ec

from bitmesh_contracts import crypto
from bitmesh_contracts.codes import ErrorCode, MsgType
from bitmesh_contracts.config import Mode, load_config
from bitmesh_contracts.ids import address_from_key, tx_id
from bitmesh_contracts.messages import (BalanceCertRequest, BalanceCertResponse, CentralTxReceipt, CentralTxSubmit,
                                         SignedTx, TxBody)
from bitmesh_contracts.types import Hash32
from central.processing.errors import CentralError
from central.processing.transactions import TransactionService
from central.records.keys import KeyManager
from central.records.repo import Account, Records

CONFIG_DIR = Path(__file__).resolve().parents[2] / "config"
NOW = 1_800_000_000_000


def pub(key) -> bytes:
    return key.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.CompressedPoint)


class Party:
    def __init__(self):
        self.key = ec.generate_private_key(ec.SECP256R1())
        self.signing = pub(self.key)
        self.address = bytes(address_from_key(self.signing))


@pytest.fixture
def env(tmp_path, db):
    config = load_config(CONFIG_DIR, Mode.TESTBENCH, None)
    rec = Records()
    keys = KeyManager(tmp_path, rec, Mode.TESTBENCH, config, db)
    svc = TransactionService(keys, rec, config)
    alice, bob = Party(), Party()
    with db.begin() as conn:
        for p, bal in ((alice, 1000), (bob, 5)):
            rec.insert_device(conn, p.address, p.signing, p.signing, 0, NOW, NOW + 10**9)
            rec.upsert_account(conn, Account(p.address, bal, 0, None))
    return svc, rec, db, alice, bob


def make_tx(sender: Party, receiver_addr: bytes, nonce=1, amount=10, sign_with=None, ts=NOW) -> CentralTxSubmit:
    body = TxBody(nonce=nonce, timestamp_ms=ts, sender=sender.address, receiver=receiver_addr, amount=amount)
    sig = crypto.sign(sign_with or sender.key, "tx", body.encode_bytes())
    return CentralTxSubmit(tx=SignedTx(body=body, h2=Hash32(b"\x00" * 32), h3=sig))


def submit(env, tx, now=NOW):
    svc, rec, db, *_ = env
    with db.begin() as conn:
        return svc.handle_central_tx(conn, tx, now)


def account(env, p: Party) -> Account:
    _, rec, db, *_ = env
    with db.begin() as conn:
        return rec.get_account(conn, p.address)


def test_a_valid_transaction_settles_and_returns_a_fresh_certificate(env):
    _, rec, db, alice, bob = env
    tx = make_tx(alice, bob.address)
    receipt = submit(env, tx)
    assert receipt.approved and receipt.reason == 0
    assert bytes(receipt.tx_id) == bytes(tx_id(tx.tx.body))
    assert (account(env, alice).balance, account(env, alice).last_nonce) == (990, 1)
    assert account(env, bob).balance == 15
    cert = receipt.balance_cert
    assert (int(cert.balance), int(cert.last_nonce), bool(cert.in_pool)) == (990, 1, False)
    with db.begin() as conn:
        row = rec.get_transaction(conn, bytes(receipt.tx_id))
        assert (row.source, row.status, row.pool_id) == ("central", "settled", None)
        assert any(a.kind == "central_tx" for a in rec.list_audit(conn))


@pytest.mark.parametrize("name,kwargs,reason", [
    ("bad nonce", dict(nonce=2), 4),
    ("insufficient balance", dict(amount=1001), 6),
    ("zero amount", dict(amount=0), 12),
])
def test_rejections_leave_balances_untouched(env, name, kwargs, reason):
    _, _, _, alice, bob = env
    receipt = submit(env, make_tx(alice, bob.address, **kwargs))
    assert not receipt.approved and receipt.reason == reason
    assert (account(env, alice).balance, account(env, alice).last_nonce) == (1000, 0)
    assert account(env, bob).balance == 5
    assert int(receipt.balance_cert.balance) == 1000


def test_unknown_receiver_and_self_payment(env):
    _, _, _, alice, bob = env
    assert submit(env, make_tx(alice, b"\x77" * 20)).reason == 9
    assert submit(env, make_tx(alice, alice.address)).reason == 11


def test_bad_h3_is_reason_1(env):
    _, _, _, alice, bob = env
    receipt = submit(env, make_tx(alice, bob.address, sign_with=bob.key))
    assert not receipt.approved and receipt.reason == 1
    assert account(env, bob).balance == 5


def test_unknown_or_revoked_sender_device_is_unauthorised(env):
    svc, rec, db, alice, bob = env
    stranger = Party()
    with pytest.raises(CentralError) as exc:
        submit(env, make_tx(stranger, bob.address))
    assert exc.value.code == ErrorCode.UNAUTHORISED
    with db.begin() as conn:
        rec.revoke_device(conn, alice.address)
    with pytest.raises(CentralError) as exc:
        submit(env, make_tx(alice, bob.address))
    assert exc.value.code == ErrorCode.UNAUTHORISED


def test_a_pool_locked_sender_is_refused_and_balances_stay(env):
    _, rec, db, alice, bob = env
    with db.begin() as conn:
        rec.upsert_account(conn, Account(alice.address, 1000, 0, b"\x05" * 32))
    receipt = submit(env, make_tx(alice, bob.address))
    assert not receipt.approved and receipt.reason == 10
    assert bool(receipt.balance_cert.in_pool)
    assert account(env, alice).balance == 1000 and account(env, bob).balance == 5


def test_resubmitting_the_same_transaction_is_bad_nonce(env):
    _, _, _, alice, bob = env
    tx = make_tx(alice, bob.address)
    assert submit(env, tx).approved
    again = submit(env, tx)
    assert not again.approved and again.reason == 4
    assert account(env, bob).balance == 15


def test_concurrent_double_submit_exactly_one_succeeds(env):
    svc, rec, db, alice, bob = env
    results, barrier = [], threading.Barrier(2)

    def run(amount):
        tx = make_tx(alice, bob.address, nonce=1, amount=amount)
        barrier.wait()
        with db.begin() as conn:
            results.append(svc.handle_central_tx(conn, tx, NOW))

    threads = [threading.Thread(target=run, args=(a,)) for a in (10, 20)]
    [t.start() for t in threads]
    [t.join() for t in threads]
    assert sorted(r.approved for r in results) == [False, True]
    assert [r.reason for r in results if not r.approved] == [4]
    a, b = account(env, alice), account(env, bob)
    assert a.last_nonce == 1 and a.balance + b.balance == 1005


def test_opposite_direction_transfers_do_not_deadlock(env):
    svc, rec, db, alice, bob = env
    with db.begin() as conn:
        rec.upsert_account(conn, Account(bob.address, 500, 0, None))
    barrier = threading.Barrier(2)
    out = []

    def run(a, b):
        tx = make_tx(a, b.address)
        barrier.wait()
        with db.begin() as conn:
            out.append(svc.handle_central_tx(conn, tx, NOW).approved)

    ts = [threading.Thread(target=run, args=(alice, bob)), threading.Thread(target=run, args=(bob, alice))]
    [t.start() for t in ts]
    [t.join(timeout=20) for t in ts]
    assert out == [True, True]
    assert account(env, alice).balance + account(env, bob).balance == 1500


def test_balance_request_returns_a_verifiable_certificate(env):
    svc, rec, db, alice, bob = env
    with db.begin() as conn:
        resp = svc.handle_balance_request(conn, alice.address, BalanceCertRequest(address=alice.address), NOW)
    assert isinstance(resp, BalanceCertResponse)
    assert int(resp.balance_cert.balance) == 1000
    from types import SimpleNamespace
    crypto.verify_balance(svc.keys.root_public(), resp.issuer_cert, resp.balance_cert, SimpleNamespace(address=alice.address))


def test_balance_request_for_another_or_unknown_address_is_refused(env):
    svc, rec, db, alice, bob = env
    with db.begin() as conn:
        with pytest.raises(CentralError) as exc:
            svc.handle_balance_request(conn, alice.address, BalanceCertRequest(address=bob.address), NOW)
    assert exc.value.code == ErrorCode.UNAUTHORISED

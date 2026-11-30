"""Phase 2, task 8: Python must agree with the vectors generated from Rust (contracts/test-vectors/phase2.json)."""
import json
from pathlib import Path

import pytest

from bitmesh_contracts import crypto, messages
from bitmesh_contracts.types import from_hex, from_json

VECTORS = json.loads((Path(__file__).resolve().parents[1] / "contracts" / "test-vectors" / "phase2.json").read_text())
CASES = VECTORS["cases"]


def _of(kind):
    return [c for c in CASES if c["kind"] == kind]


def _run(fn):
    """'ok' or the error code."""
    try:
        fn()
    except crypto.CodedError as exc:
        return exc.code
    return "ok"


def test_vector_file():
    assert VECTORS["version"] == 1
    assert len(CASES) > 150


@pytest.mark.parametrize("case", _of("sign"), ids=lambda c: c["name"])
def test_signatures(case):
    i = case["input"]
    ok = crypto.verify(from_hex(i["public_key"]), i["domain"], from_hex(i["ssz_hex"]), from_hex(i["signature"]))
    assert ("valid" if ok else "invalid") == case["expect"]


@pytest.mark.parametrize("case", _of("cert"), ids=lambda c: c["name"])
def test_certificates(case):
    i = case["input"]
    root = from_hex(i["root_key"])
    issuer = from_json(messages.IssuerCertificate, i["issuer_cert"])
    if i["fn"] == "verify_issuer":
        result = _run(lambda: crypto.verify_issuer(root, issuer, i["now_ms"]))
    elif i["fn"] == "verify_device":
        device = from_json(messages.DeviceCertificate, i["device_cert"])
        revoked = [from_hex(a) for a in i["revoked"]]
        result = _run(lambda: crypto.verify_device(root, issuer, device, revoked, i["now_ms"]))
    else:
        balance = from_json(messages.BalanceCertificate, i["balance_cert"])
        device = from_json(messages.DeviceCertificate, i["device_cert"])
        result = _run(lambda: crypto.verify_balance(root, issuer, balance, device))
    assert result == case["expect"]


@pytest.mark.parametrize("case", _of("h2"), ids=lambda c: c["name"])
def test_h2(case):
    i = case["input"]
    body = from_json(messages.TxBody, i["body"])
    ok = crypto.check_h2(
        from_hex(i["pool_key"]), from_hex(i["pool_id"]), body, from_hex(i["h2"]), i["now_ms"], i["rotation_s"], i["tolerance"]
    )
    assert ("valid" if ok else "invalid") == case["expect"]


def test_h2_made_by_python_equals_the_rust_one():
    case = next(c for c in _of("h2") if c["name"] == "h2/epoch+0/first_ms")
    i = case["input"]
    body = from_json(messages.TxBody, i["body"])
    made = crypto.make_h2(from_hex(i["pool_key"]), from_hex(i["pool_id"]), body, i["rotation_s"])
    assert made == from_hex(i["h2"])


@pytest.mark.parametrize("case", _of("h3"), ids=lambda c: c["name"])
def test_h3(case):
    i = case["input"]
    ok = crypto.check_h3(from_hex(i["public_key"]), from_json(messages.TxBody, i["body"]), from_hex(i["signature"]))
    assert ("valid" if ok else "invalid") == case["expect"]


@pytest.mark.parametrize("case", _of("role_sizes"), ids=lambda c: c["name"])
def test_role_sizes(case):
    p = case["input"]["params"]
    params = crypto.RoleParams(
        p["validator_percent"], p["relayer_percent"], p["backup_percent"], p["min_validators"],
        p["approval_exceed_percent"], p["testbench_small"],
    )
    s = crypto.role_sizes(case["input"]["n"], params)
    assert {"v": s.v, "r": s.r, "b": s.b, "approvals": s.approvals} == case["expect"]


@pytest.mark.parametrize("case", _of("vote_certificate"), ids=lambda c: c["name"])
def test_vote_certificates(case):
    i = case["input"]
    decision = from_json(messages.Decision, i["decision"])
    roles = from_json(messages.RoleList, i["roles"])
    keys = {from_hex(k["address"]): from_hex(k["public_key"]) for k in i["keys"]}
    try:
        actual = {"ok": crypto.verify_vote_certificate(decision, roles, keys, i["approvals"])}
    except crypto.ConsensusError as exc:
        actual = {"error": exc.code}
    assert actual == case["expect"]


@pytest.mark.parametrize("case", _of("block"), ids=lambda c: c["name"])
def test_blocks(case):
    i = case["input"]
    block = from_json(messages.Block, i["block"])
    assert _run(lambda: crypto.verify_block(block, from_hex(i["prev_hash"]), from_hex(i["primary_key"]))) == case["expect"]


def test_python_signatures_verify_and_are_low_s():
    from cryptography.hazmat.primitives import serialization
    from cryptography.hazmat.primitives.asymmetric import ec

    key = ec.generate_private_key(ec.SECP256R1())
    pk = key.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.CompressedPoint)
    for n in range(20):
        sig = crypto.sign(key, "tx", f"message {n}".encode())
        assert crypto.verify(pk, "tx", f"message {n}".encode(), sig)
        assert int.from_bytes(sig[32:], "big") <= crypto._HALF_N
        assert not crypto.verify(pk, "vote", f"message {n}".encode(), sig)


def test_high_s_is_rejected_in_python():
    case = next(c for c in _of("sign") if c["name"] == "sign/high_s")
    i = case["input"]
    sig = from_hex(i["signature"])
    assert int.from_bytes(sig[32:], "big") > crypto._HALF_N  # it really is the high twin
    assert not crypto.verify(from_hex(i["public_key"]), i["domain"], from_hex(i["ssz_hex"]), sig)

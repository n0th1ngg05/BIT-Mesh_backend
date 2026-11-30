"""Phase 1, task 5: Python must agree with the vectors generated from Rust (contracts/test-vectors/phase1.json)."""
import json
from pathlib import Path

import pytest

from bitmesh_contracts import envelope, ids, messages
from bitmesh_contracts.types import Address, ByteVector, from_hex, from_json, to_json

VECTORS = json.loads((Path(__file__).resolve().parents[1] / "contracts" / "test-vectors" / "phase1.json").read_text())
CASES = VECTORS["cases"]


def _cls(name):
    return envelope.Envelope if name == "Envelope" else getattr(messages, name)


def _ids(kind):
    return [c for c in CASES if c["kind"] == kind]


def test_vector_file_version():
    assert VECTORS["version"] == 1
    assert len(CASES) > 80


@pytest.mark.parametrize("case", _ids("container"), ids=lambda c: c["name"])
def test_container_encoding_matches_rust(case):
    cls = _cls(case["name"])
    obj = from_json(cls, case["input"])
    assert obj.encode_bytes().hex() == case["ssz_hex"]
    assert to_json(obj) == case["input"]
    again = cls.decode_bytes(bytes.fromhex(case["ssz_hex"]))
    assert again.encode_bytes().hex() == case["ssz_hex"]


@pytest.mark.parametrize("case", _ids("frame"), ids=lambda c: c["name"])
def test_frame_decodes_to_same_envelope(case):
    env = envelope.decode_frame(bytes.fromhex(case["frame_hex"]))
    assert env.encode_bytes().hex() == case["ssz_hex"]
    assert to_json(env) == case["input"]
    # the payload is the matching message container
    message = envelope.message_class(int(env.msg_type)).decode_bytes(bytes(env.payload))
    assert type(message).__name__ == case["message"]


@pytest.mark.parametrize("case", _ids("frame"), ids=lambda c: c["name"])
def test_python_frame_round_trips(case):
    env = from_json(envelope.Envelope, case["input"])
    assert envelope.decode_frame(envelope.encode_frame(env)).encode_bytes().hex() == case["ssz_hex"]


@pytest.mark.parametrize("case", _ids("id"), ids=lambda c: c["name"])
def test_id_functions_match_rust(case):
    inp = case["input"]
    fn = inp["fn"]
    if fn == "address_from_key":
        out = ids.address_from_key(from_json(ByteVector[33], inp["public_key"]))
    elif fn == "tx_id":
        out = ids.tx_id(from_json(messages.TxBody, inp["body"]))
    elif fn == "pool_id":
        out = ids.pool_id([bytes(from_json(Address, m)) for m in inp["members"]])
    elif fn == "container_hash":
        out = ids.container_hash(from_json(getattr(messages, inp["container"]), inp["value"]))
    elif fn == "signing_bytes":
        out = envelope.signing_bytes(inp["domain"], bytes.fromhex(inp["ssz_hex"]))
    else:
        pytest.fail(f"unknown id function {fn}")
    assert bytes(out).hex() == case["output_hex"]


@pytest.mark.parametrize("case", _ids("merkle"), ids=lambda c: c["name"])
def test_merkle_roots_match_rust(case):
    leaves = [from_hex(x) for x in case["input"]["leaves"]]
    assert bytes(ids.merkle_root(leaves)).hex() == case["output_hex"]


def test_every_message_type_has_a_frame_vector():
    from bitmesh_contracts.codes import MsgType

    frames = {c["message"] for c in _ids("frame")}
    assert frames == {t.name for t in MsgType}

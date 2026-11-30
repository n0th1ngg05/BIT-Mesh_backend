"""Phase 1, task 5: Python contract behaviour (same rules as contracts/rust/tests/contracts.rs)."""
import pytest

from bitmesh_contracts import codes, envelope, ids, messages
from bitmesh_contracts.types import (
    Address, ByteList, ByteVector, ContractError, address_from_hex, address_to_hex, decode, from_hex,
)


def _env(**changes):
    values = dict(msg_type=17, version=1, sender=Address(bytes(range(20))), sent_ms=5, payload=ByteList[1048576](b"hello"),
                  signature=ByteVector[64](bytes(64)))
    values.update(changes)
    return envelope.Envelope(**values)


def test_frame_round_trip():
    env = _env()
    assert envelope.decode_frame(envelope.encode_frame(env)) == env


def test_decode_frame_rejects_bad_snappy():
    with pytest.raises(ContractError) as err:
        envelope.decode_frame(b"this is not a snappy frame")
    assert err.value.code == 1


def test_decode_frame_rejects_version_other_than_1():
    with pytest.raises(ContractError) as err:
        envelope.decode_frame(envelope.encode_frame(_env(version=2)))
    assert err.value.code == 1 and "version" in str(err.value)


@pytest.mark.parametrize("code", [0, 12, 35, 255])
def test_decode_frame_rejects_unknown_and_reserved_type(code):
    with pytest.raises(ContractError):
        envelope.decode_frame(envelope.encode_frame(_env(msg_type=code)))


def test_oversize_payload_is_refused_not_truncated():
    with pytest.raises(Exception):
        ByteList[1048576](bytes(1_048_577))
    big = _env(payload=ByteList[1048576](bytes(1_048_576)))
    assert envelope.decode_frame(envelope.encode_frame(big)) == big
    raw = bytearray(big.encode_bytes())
    raw.insert(len(raw) - 64, 9)  # payload one byte too long
    with pytest.raises(ContractError):
        decode(envelope.Envelope, bytes(raw))


def _announce_bytes(count: int, item: bytes) -> bytes:
    out = bytearray((4).to_bytes(4, "little"))
    for i in range(count):
        out += (count * 4 + i * len(item)).to_bytes(4, "little")
    out += item * count
    return bytes(out)


def test_oversize_list_decoding_fails():
    item = messages.SignedReport(envelope_bytes=ByteList[16384](b"abc")).encode_bytes()
    with pytest.raises(ContractError):
        decode(messages.MemberSetAnnounce, _announce_bytes(65, item))
    assert len(decode(messages.MemberSetAnnounce, _announce_bytes(64, item)).reports) == 64


def test_pool_id_is_order_independent():
    a, b, c = (Address(bytes([i]) * 20) for i in (1, 2, 3))
    assert ids.pool_id([a, b, c]) == ids.pool_id([c, a, b])
    assert ids.pool_id([a, b, c]) != ids.pool_id([a, b])


def test_merkle_root_rules():
    assert ids.merkle_root([]) is None
    a, b, c = (bytes([i]) * 32 for i in (1, 2, 3))
    assert bytes(ids.merkle_root([a])) == a
    assert bytes(ids.merkle_root([a, b])) == bytes(ids.sha256(a + b))
    left, right = bytes(ids.sha256(a + b)), bytes(ids.sha256(c + c))
    assert bytes(ids.merkle_root([a, b, c])) == bytes(ids.sha256(left + right))


def test_signing_bytes_prefix():
    assert envelope.signing_bytes("tx", b"x") == b"BITMESH/v1/tx\x00x"


def test_address_hex():
    text = "0x" + "ab" * 20
    assert address_to_hex(address_from_hex(text)) == text
    for bad in ["ab" * 20, "0x" + "ab" * 19, "0x" + "zz" * 20, "0xabc"]:
        with pytest.raises(ContractError):
            address_from_hex(bad)
    with pytest.raises(ContractError):
        from_hex("0x0g")


def test_address_comes_from_key_hash():
    import hashlib

    key = ByteVector[33](bytes(range(33)))
    assert bytes(ids.address_from_key(key)) == hashlib.sha256(bytes(key)).digest()[:20]


def test_enumerations():
    assert codes.MsgType(14) is codes.MsgType.Block
    with pytest.raises(ValueError):
        codes.MsgType(12)
    assert codes.Reason(12) is codes.Reason.ZERO_AMOUNT
    assert codes.ErrorCode(6) is codes.ErrorCode.CONFLICT
    assert len(codes.AuditKind) == 10

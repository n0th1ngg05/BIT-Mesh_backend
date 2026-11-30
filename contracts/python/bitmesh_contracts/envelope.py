"""Wire frame: Snappy-framed SSZ envelope (master blueprint 6.1) and signing bytes (master 5)."""

import cramjam
from remerkleable.basic import uint8, uint64
from remerkleable.byte_arrays import ByteList
from remerkleable.complex import Container

from . import messages
from .codes import MsgType
from .types import Address, ContractError, SignatureBytes, decode

ENVELOPE_VERSION = 1
MAX_ENVELOPE_BYTES = 98 + 1_048_576


class Envelope(Container):
    msg_type: uint8
    version: uint8
    sender: Address
    sent_ms: uint64
    payload: ByteList[1048576]
    signature: SignatureBytes


class EnvelopeUnsigned(Container):
    """``Envelope`` without the signature: signed with domain ``envelope``."""

    msg_type: uint8
    version: uint8
    sender: Address
    sent_ms: uint64
    payload: ByteList[1048576]


def unsigned(env: Envelope) -> EnvelopeUnsigned:
    return EnvelopeUnsigned(
        msg_type=env.msg_type, version=env.version, sender=env.sender, sent_ms=env.sent_ms, payload=env.payload
    )


def message_class(msg_type: int) -> type:
    """The container class that a given message type code carries."""
    try:
        return getattr(messages, MsgType(msg_type).name)
    except ValueError:
        raise ContractError(f"unknown message type {msg_type}") from None


def signing_bytes(domain: str, ssz: bytes) -> bytes:
    """``b"BITMESH/v1/" + domain + b"\\x00" + ssz`` (master 5)."""
    return b"BITMESH/v1/" + domain.encode() + b"\x00" + bytes(ssz)


def encode_frame(env: Envelope) -> bytes:
    return bytes(cramjam.snappy.compress(env.encode_bytes()))


def decode_frame(data: bytes) -> Envelope:
    """Fails (ContractError, code 1) on bad Snappy, oversize data, bad SSZ, version != 1 or unknown type."""
    try:
        raw = bytes(cramjam.snappy.decompress(bytes(data)))
    except Exception as exc:
        raise ContractError(f"bad snappy frame: {exc}") from exc
    if len(raw) > MAX_ENVELOPE_BYTES:
        raise ContractError(f"frame too large: {len(raw)} bytes")
    env = decode(Envelope, raw)
    if int(env.version) != ENVELOPE_VERSION:
        raise ContractError(f"unsupported envelope version {int(env.version)}")
    message_class(int(env.msg_type))
    return env

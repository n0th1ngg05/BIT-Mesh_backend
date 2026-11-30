"""Fixed-size byte types, bounded lists, hex helpers and JSON conversion (master blueprint 5, 6).

Python mirror of ``contracts/rust/src/types.rs``.
"""
from __future__ import annotations

from typing import Any

from remerkleable.basic import boolean, uint
from remerkleable.byte_arrays import ByteList, ByteVector
from remerkleable.complex import Container, List

__all__ = [
    "Address", "Hash32", "PublicKeyBytes", "SignatureBytes", "Mac6", "ByteList", "ByteVector", "List",
    "Container", "ContractError", "to_hex", "from_hex", "address_to_hex", "address_from_hex",
    "decode", "from_json", "to_json",
]

Address = ByteVector[20]
Hash32 = ByteVector[32]
PublicKeyBytes = ByteVector[33]
SignatureBytes = ByteVector[64]
Mac6 = ByteVector[6]


class ContractError(Exception):
    """A value could not be decoded or validated. Wire error code 1 (``malformed``)."""

    code = 1


def to_hex(data: bytes) -> str:
    """``0x`` followed by lowercase hex."""
    return "0x" + bytes(data).hex()


def from_hex(text: str) -> bytes:
    """Strict: needs the ``0x`` prefix and an even number of hex digits."""
    if not isinstance(text, str) or not text.startswith("0x"):
        raise ContractError("hex value must start with 0x")
    body = text[2:]
    if len(body) % 2:
        raise ContractError("odd number of hex digits")
    try:
        return bytes.fromhex(body)
    except ValueError as exc:
        raise ContractError(f"not hex: {exc}") from exc


def address_to_hex(address: bytes) -> str:
    return to_hex(address)


def address_from_hex(text: str) -> Address:
    raw = from_hex(text)
    if len(raw) != 20:
        raise ContractError(f"address must be 20 bytes, got {len(raw)}")
    return Address(raw)


def decode(cls: type, data: bytes) -> Any:
    """SSZ-decode ``data`` as ``cls``; any failure (including a list over its limit) is a ContractError."""
    try:
        return cls.decode_bytes(bytes(data))
    except Exception as exc:  # remerkleable raises plain Exception / ValueError / AssertionError
        raise ContractError(f"bad SSZ for {cls.__name__}: {exc}") from exc


def from_json(cls: type, data: Any) -> Any:
    """Build a container (or value) of type ``cls`` from the JSON form used in the test vectors."""
    if issubclass(cls, Container):
        return cls(**{name: from_json(t, data[name]) for name, t in cls.fields().items()})
    if issubclass(cls, ByteVector):
        raw = from_hex(data)
        if len(raw) != cls.type_byte_length():
            raise ContractError(f"expected {cls.type_byte_length()} bytes, got {len(raw)}")
        return cls(raw)
    if issubclass(cls, ByteList):
        raw = from_hex(data)
        if len(raw) > cls.limit():
            raise ContractError(f"{len(raw)} bytes exceeds limit {cls.limit()}")
        return cls(raw)
    if issubclass(cls, List):
        if len(data) > cls.limit():
            raise ContractError(f"{len(data)} items exceeds limit {cls.limit()}")
        element = cls.element_cls()
        return cls(*[from_json(element, item) for item in data])
    if issubclass(cls, boolean):
        return cls(bool(data))
    if issubclass(cls, uint):
        return cls(int(data))
    raise TypeError(f"unsupported type {cls}")


def to_json(value: Any) -> Any:
    """Inverse of :func:`from_json`."""
    if isinstance(value, Container):
        return {name: to_json(getattr(value, name)) for name in type(value).fields()}
    if isinstance(value, (ByteVector, ByteList)):
        return to_hex(bytes(value))
    if isinstance(value, List):
        return [to_json(item) for item in value]
    if isinstance(value, boolean):
        return bool(value)
    if isinstance(value, uint):
        return int(value)
    raise TypeError(f"unsupported value {type(value)}")

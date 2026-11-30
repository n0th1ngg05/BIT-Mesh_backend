"""Identifiers and hashing helpers (master blueprint section 5). Mirror of ``ids.rs``."""
from __future__ import annotations

import hashlib
from typing import Sequence

from .messages import TxBody
from .types import Address, Hash32, PublicKeyBytes


def sha256(data: bytes) -> Hash32:
    return Hash32(hashlib.sha256(bytes(data)).digest())


def address_from_key(key: PublicKeyBytes) -> Address:
    """First 20 bytes of SHA-256(signing public key) [P-29]."""
    return Address(hashlib.sha256(bytes(key)).digest()[:20])


def container_hash(value) -> Hash32:
    """SHA-256 of the SSZ encoding of any container."""
    return sha256(value.encode_bytes())


def tx_id(body: TxBody) -> Hash32:
    return container_hash(body)


def pool_id(members: Sequence[bytes]) -> Hash32:
    """SHA-256 of the sorted member addresses concatenated [P-05]."""
    return sha256(b"".join(sorted(bytes(m) for m in members)))


def merkle_root(leaves: Sequence[bytes]) -> Hash32 | None:
    """Binary SHA-256 tree; odd level duplicates its last node; one leaf is its own root; empty -> None."""
    if not leaves:
        return None
    level = [bytes(leaf) for leaf in leaves]
    while len(level) > 1:
        if len(level) % 2:
            level.append(level[-1])
        level = [hashlib.sha256(level[i] + level[i + 1]).digest() for i in range(0, len(level), 2)]
    return Hash32(level[0])

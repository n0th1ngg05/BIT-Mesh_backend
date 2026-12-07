"""Verification of an uploaded pool chain (master 8.5, 05-sync-reconciliation task 2). No database access: the caller hands
in `device_of(address) -> Device | None` and what central already stored about the pool.

Readings where the master is silent are marked [OPEN-065] ... [OPEN-067] and listed in docs/open-items.md.
"""
from __future__ import annotations

from dataclasses import dataclass, field
from typing import Callable

from bitmesh_contracts import crypto
from bitmesh_contracts.codes import MsgType
from bitmesh_contracts.config import Config, Mode
from bitmesh_contracts.envelope import decode_frame, unsigned
from bitmesh_contracts.ids import address_from_key, container_hash, pool_id as compute_pool_id
from bitmesh_contracts.messages import Block, PoolInfo, RoleBallot, RoleChange, RoleList, SyncBatch
from bitmesh_contracts.types import Address, ContractError, List, decode

ZERO = b"\x00" * 32
ROLE_VALIDATOR, ROLE_PRIMARY = 1, 3  # RoleChange.role (master 6.2, whiteboard crate)


class Refused(Exception):
    """The batch is not acceptable; the text goes to the sender in `ErrorMsg{CONFLICT}`."""


def role_params(config: Config, mode: Mode) -> crypto.RoleParams:
    return crypto.RoleParams(
        validator_percent=int(config.get("roles.validator_percent")),
        relayer_percent=int(config.get("roles.relayer_percent")),
        backup_percent=int(config.get("roles.backup_percent")),
        min_validators=int(config.get("roles.min_validators")),
        approval_exceed_percent=int(config.get("consensus.approval_must_exceed_percent")),
        testbench_small=mode is Mode.TESTBENCH,
    )


@dataclass
class Stored:
    """What central already holds of this pool (all zero for a pool it has not seen)."""

    last_height: int = 0
    last_seq: int = 0
    hashes: dict[int, bytes] = field(default_factory=dict)  # height -> block hash


@dataclass
class Verified:
    new_blocks: list[Block]
    new_hashes: list[bytes]
    revoked_members: list[bytes]


def _envelope(raw: bytes, expected: MsgType, members: set[bytes], device_of, what: str):
    try:
        env = decode_frame(bytes(raw))
    except ContractError as exc:
        raise Refused(f"{what} is not a valid envelope: {exc}") from None
    if int(env.msg_type) != int(expected):
        raise Refused(f"{what} has the wrong message type")
    sender = bytes(env.sender)
    if sender not in members:
        raise Refused(f"{what} was signed by a node that is not a pool member")
    device = device_of(sender)
    if device is None or bytes(address_from_key(device.signing_key)) != sender:
        raise Refused(f"{what} was signed by a node that is not enrolled")
    if not crypto.verify(device.signing_key, "envelope", unsigned(env).encode_bytes(), bytes(env.signature)):
        raise Refused(f"{what} has a bad signature")
    return env


def verify_pool_info(info: PoolInfo, config: Config, device_of: Callable) -> tuple[list[RoleList], list[list[bytes]], list[bytes]]:
    """Returns (validator-set versions as RoleLists, primary versions as address lists, revoked members).

    Version 0 is the elected role list; every accepted role change adds a version [OPEN-065]."""
    members = [bytes(a) for a in info.members]
    member_set = set(members)
    if len(member_set) != len(members) or not members:
        raise Refused("members are empty or repeated")
    if bytes(compute_pool_id([Address(m) for m in members])) != bytes(info.pool_id):
        raise Refused("pool id is not the hash of the member list")
    revoked: list[bytes] = []
    for m in members:
        d = device_of(m)
        if d is None:
            raise Refused(f"member {m.hex()} is not enrolled")
        if d.revoked:
            revoked.append(m)  # [OPEN-066] no revocation time is stored, so a revoked member is accepted and audited
    roles = info.roles
    if bytes(roles.pool_id) != bytes(info.pool_id):
        raise Refused("role list belongs to another pool")
    named = {bytes(a) for a in roles.validators} | {bytes(a) for a in roles.relayers} | {bytes(a) for a in roles.backups} | {bytes(roles.primary)}
    if not named <= member_set:
        raise Refused("role list names a node that is not a pool member")

    # ballots: more than election.agreement_percent % of the members signed the same hash of the role list
    want = bytes(container_hash(roles))
    signers: set[bytes] = set()
    for raw in info.ballots:
        env = _envelope(raw, MsgType.RoleBallot, member_set, device_of, "a ballot")
        try:
            ballot = decode(RoleBallot, bytes(env.payload))
        except ContractError:
            raise Refused("a ballot has a bad payload") from None
        if bytes(ballot.pool_id) == bytes(info.pool_id) and bytes(ballot.role_list_hash) == want:
            signers.add(bytes(env.sender))
    if len(signers) * 100 <= int(config.get("election.agreement_percent")) * len(members):
        raise Refused(f"role ballots: {len(signers)} of {len(members)} members signed this role list, not enough")

    # role changes in seq order, each signed by the primary or a backup in force at that point
    versions = [roles]
    primaries = [[bytes(roles.primary)]]
    validators = [bytes(a) for a in roles.validators]
    primary = bytes(roles.primary)
    backups = [bytes(a) for a in roles.backups]
    last_seq = 0
    for raw in info.role_changes:
        env = _envelope(raw, MsgType.RoleChange, member_set, device_of, "a role change")
        try:
            rc = decode(RoleChange, bytes(env.payload))
        except ContractError:
            raise Refused("a role change has a bad payload") from None
        if bytes(rc.pool_id) != bytes(info.pool_id) or int(rc.seq) <= last_seq:
            raise Refused("role changes are not in seq order for this pool")
        last_seq = int(rc.seq)
        if bytes(env.sender) != primary and bytes(env.sender) not in backups:
            raise Refused("a role change was not signed by the primary or a backup acting at the time")
        if bytes(rc.replacement) not in member_set:
            raise Refused("a role change names a replacement that is not a member")
        if int(rc.role) == ROLE_VALIDATOR:
            if bytes(rc.failed) not in validators:
                raise Refused("a role change replaces a validator that is not in force")
            validators = [bytes(rc.replacement) if v == bytes(rc.failed) else v for v in validators]
        elif int(rc.role) == ROLE_PRIMARY:
            if bytes(rc.failed) != primary:
                raise Refused("a role change replaces a primary that is not in force")
            primary = bytes(rc.replacement)
            backups = [b for b in backups if b != primary]
        else:
            raise Refused("a role change has an unknown role")
        version = RoleList(
            pool_id=roles.pool_id, validators=List[Address, 64](*[Address(v) for v in validators]), relayers=roles.relayers,
            primary=Address(primary), backups=List[Address, 64](*[Address(b) for b in backups]))
        versions.append(version)
        primaries.append([primary])
    return versions, primaries, revoked


def verify_batch(batch: SyncBatch, config: Config, mode: Mode, device_of: Callable, stored: Stored) -> Verified:
    versions, primaries, revoked = verify_pool_info(batch.pool_info, config, device_of)
    members = [bytes(a) for a in batch.pool_info.members]
    from_height = int(batch.from_height)
    if from_height < 1:
        raise Refused("from_height must be at least 1")
    if from_height > stored.last_height + 1:
        raise Refused(f"height gap: central holds blocks up to {stored.last_height}, the batch starts at {from_height}")
    if from_height - 1 > 0 and from_height - 1 not in stored.hashes:
        raise Refused(f"height gap: central has no hash for block {from_height - 1}")
    prev = ZERO if from_height == 1 else stored.hashes[from_height - 1]
    approvals = crypto.role_sizes(len(members), role_params(config, mode)).approvals
    keys: dict[bytes, bytes] = {}
    for v in versions:
        for a in v.validators:
            d = device_of(bytes(a))
            if d is not None:
                keys[bytes(a)] = d.signing_key

    new_blocks: list[Block] = []
    new_hashes: list[bytes] = []
    kp = kv = 0  # versions only move forward along the chain [OPEN-065]
    seq = stored.last_seq
    for i, block in enumerate(batch.blocks):
        height = from_height + i
        if int(block.height) != height:
            raise Refused(f"height {int(block.height)} where {height} was expected")
        if bytes(block.pool_id) != bytes(batch.pool_info.pool_id):
            raise Refused(f"block {height} belongs to another pool")
        # block signature, prev hash, Merkle root: the signer is the primary in force
        last_error: crypto.BlockError | None = None
        for j in range(kp, len(primaries)):
            device = device_of(primaries[j][0])
            if device is None:
                continue
            try:
                crypto.verify_block(block, prev, device.signing_key)
                kp, last_error = j, None
                break
            except crypto.BlockError as exc:
                last_error = exc
                if exc.code != "BadBlockSignature":
                    break
        if last_error is not None:
            raise Refused(f"block {height}: {last_error.code}")
        # vote certificates against the validator set in force
        is_new = height > stored.last_height
        for d in block.decisions:
            if bytes(d.pool_id) != bytes(batch.pool_info.pool_id):
                raise Refused(f"block {height} holds a decision of another pool")
            ok = False
            err = "NoValidatorSet"
            for j in range(kv, len(versions)):
                try:
                    crypto.verify_vote_certificate(d, versions[j], keys, approvals)
                    kv, ok = j, True
                    break
                except crypto.CodedError as exc:
                    err = exc.code
            if not ok:
                raise Refused(f"block {height}: decision {int(d.seq)}: {err}")
            if is_new:
                if int(d.seq) <= seq:
                    raise Refused(f"block {height}: decision {int(d.seq)} is not after decision {seq}")
                seq = int(d.seq)
        h = bytes(container_hash(block))
        if not is_new:
            if stored.hashes.get(height) != h:
                raise Refused(f"block {height} differs from the block central already holds")
        else:
            new_blocks.append(block)
            new_hashes.append(h)
        prev = h
    return Verified(new_blocks, new_hashes, revoked)

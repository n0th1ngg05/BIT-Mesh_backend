"""Verification rules shared with the Rust nodes (master blueprint 5, 7, 8): signatures, certificates,
proofs H2/H3, blocks, vote certificates and role sizes. Python mirror of ``bitmesh-auth``, ``bitmesh-consensus``
and the block part of ``bitmesh-ledger``; the shared vectors in ``contracts/test-vectors/phase2.json`` prove
the two agree.

Error codes are the Rust enum variant names (``BadSignature``, ``OutcomeMismatch`` ...).
"""
import hashlib
import hmac as _hmac
from dataclasses import dataclass
from typing import Iterable, Mapping

from cryptography.hazmat.primitives import hashes
from cryptography.hazmat.primitives.asymmetric import ec, utils
from cryptography.hazmat.primitives.kdf.hkdf import HKDF
from remerkleable.basic import boolean, uint8, uint64
from remerkleable.complex import Container, List

from .envelope import signing_bytes
from .ids import address_from_key, container_hash, merkle_root
from .messages import (
    BalanceCertificate, Block, Decision, DeviceCertificate, IssuerCertificate, RoleList, SignedVote, TxBody,
)
from .types import Address, Hash32, PublicKeyBytes, SignatureBytes

# order of the P-256 group
_N = 0xFFFFFFFF00000000FFFFFFFFFFFFFFFFBCE6FAADA7179E84F3B9CAC2FC632551
_HALF_N = _N // 2


class CodedError(Exception):
    """An error with a stable ``code`` equal to the Rust variant name."""

    def __init__(self, code: str, detail: str = ""):
        super().__init__(code if not detail else f"{code}: {detail}")
        self.code = code


class CertError(CodedError):
    pass


class BlockError(CodedError):
    pass


class ConsensusError(CodedError):
    pass


# ---------------------------------------------------------------- signatures


def verify(pk: bytes, domain: str, ssz: bytes, sig: bytes) -> bool:
    """True only for a valid, low-S signature over ``signing_bytes(domain, ssz)``; anything malformed is False."""
    pk, sig = bytes(pk), bytes(sig)
    if len(pk) != 33 or pk[0] not in (2, 3) or len(sig) != 64:
        return False
    r, s = int.from_bytes(sig[:32], "big"), int.from_bytes(sig[32:], "big")
    if not (0 < r < _N and 0 < s < _N) or s > _HALF_N:
        return False  # out of range, or the malleable high-S twin
    try:
        key = ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP256R1(), pk)
        key.verify(utils.encode_dss_signature(r, s), signing_bytes(domain, ssz), ec.ECDSA(hashes.SHA256()))
    except Exception:  # noqa: BLE001 - invalid point or bad signature
        return False
    return True


def is_valid_public_key(pk: bytes) -> bool:
    """A canonical compressed P-256 point: 33 bytes, tag 2 or 3, on the curve (same rule as the Rust nodes)."""
    pk = bytes(pk)
    if len(pk) != 33 or pk[0] not in (2, 3):
        return False
    try:
        ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP256R1(), pk)
    except Exception:  # noqa: BLE001
        return False
    return True


def sign(private_key: ec.EllipticCurvePrivateKey, domain: str, ssz: bytes) -> bytes:
    """64-byte ``r‖s`` in low-S form."""
    r, s = utils.decode_dss_signature(private_key.sign(signing_bytes(domain, ssz), ec.ECDSA(hashes.SHA256())))
    if s > _HALF_N:
        s = _N - s
    return r.to_bytes(32, "big") + s.to_bytes(32, "big")


# ---------------------------------------------------------------- certificates (master 7.4)


class IssuerCertificateBody(Container):
    key_id: Hash32
    public_key: PublicKeyBytes
    valid_from_ms: uint64
    valid_until_ms: uint64


class DeviceCertificateBody(Container):
    address: Address
    signing_key: PublicKeyBytes
    encryption_key: PublicKeyBytes
    attestation: uint8
    issued_ms: uint64
    expires_ms: uint64
    issuer_key_id: Hash32


class BalanceCertificateBody(Container):
    address: Address
    balance: uint64
    last_nonce: uint64
    issued_ms: uint64
    in_pool: boolean
    revoked: List[Address, 1024]
    issuer_key_id: Hash32


def _body(body_cls, cert):
    return body_cls(**{name: getattr(cert, name) for name in body_cls.fields()})


def _window(start: int, end: int, at: int) -> None:
    if at < start:
        raise CertError("NotYetValid")
    if at > end:
        raise CertError("Expired")


def _check_issuer_signature(root_key: bytes, cert: IssuerCertificate) -> None:
    if not verify(root_key, "issuer-cert", _body(IssuerCertificateBody, cert).encode_bytes(), cert.root_signature):
        raise CertError("BadSignature")


def verify_issuer(root_key: bytes, cert: IssuerCertificate, now_ms: int) -> None:
    """Root signature, then the validity window at ``now_ms`` (both ends inclusive)."""
    _check_issuer_signature(root_key, cert)
    _window(int(cert.valid_from_ms), int(cert.valid_until_ms), now_ms)


def _check_issuer_for_leaf(root_key: bytes, issuer: IssuerCertificate, leaf_issuer_id: bytes, leaf_issued_ms: int) -> None:
    # the issuer window is checked at the moment the leaf was issued (phase 2 ruling), not at now
    _check_issuer_signature(root_key, issuer)
    _window(int(issuer.valid_from_ms), int(issuer.valid_until_ms), leaf_issued_ms)
    if bytes(issuer.key_id) != bytes(leaf_issuer_id):
        raise CertError("WrongIssuer")


def verify_device(
    root_key: bytes, issuer: IssuerCertificate, device: DeviceCertificate, revoked: Iterable[bytes], now_ms: int
) -> None:
    """Order: issuer chain, issuer id, signature, address, validity window at now, revocation."""
    _check_issuer_for_leaf(root_key, issuer, device.issuer_key_id, int(device.issued_ms))
    if not verify(issuer.public_key, "device-cert", _body(DeviceCertificateBody, device).encode_bytes(), device.signature):
        raise CertError("BadSignature")
    if bytes(address_from_key(device.signing_key)) != bytes(device.address):
        raise CertError("AddressMismatch")
    _window(int(device.issued_ms), int(device.expires_ms), now_ms)
    if bytes(device.address) in {bytes(a) for a in revoked}:
        raise CertError("Revoked")


def verify_balance(
    root_key: bytes, issuer: IssuerCertificate, balance: BalanceCertificate, device: DeviceCertificate
) -> None:
    _check_issuer_for_leaf(root_key, issuer, balance.issuer_key_id, int(balance.issued_ms))
    if not verify(issuer.public_key, "balance-cert", _body(BalanceCertificateBody, balance).encode_bytes(), balance.signature):
        raise CertError("BadSignature")
    if bytes(balance.address) != bytes(device.address):
        raise CertError("AddressMismatch")


# ---------------------------------------------------------------- proofs H2 and H3 (master 7.1)


def epoch_of(time_ms: int, rotation_s: int) -> int:
    return time_ms // (rotation_s * 1000)


def epoch_key(pool_key: bytes, pool_id: bytes, epoch: int) -> bytes:
    info = b"BITMESH/v1/epoch" + epoch.to_bytes(8, "little")
    return HKDF(algorithm=hashes.SHA256(), length=32, salt=bytes(pool_id), info=info).derive(bytes(pool_key))


def make_h2(pool_key: bytes, pool_id: bytes, body: TxBody, rotation_s: int) -> bytes:
    key = epoch_key(pool_key, pool_id, epoch_of(int(body.timestamp_ms), rotation_s))
    return _hmac.new(key, body.encode_bytes(), hashlib.sha256).digest()


def check_h2(
    pool_key: bytes, pool_id: bytes, body: TxBody, h2: bytes, now_ms: int, rotation_s: int, tolerance: int
) -> bool:
    tx_epoch = epoch_of(int(body.timestamp_ms), rotation_s)
    if abs(tx_epoch - epoch_of(now_ms, rotation_s)) > tolerance:
        return False
    expected = _hmac.new(epoch_key(pool_key, pool_id, tx_epoch), body.encode_bytes(), hashlib.sha256).digest()
    return _hmac.compare_digest(expected, bytes(h2))


def check_h3(sender_key: bytes, body: TxBody, sig: bytes) -> bool:
    return verify(sender_key, "tx", body.encode_bytes(), sig)


# ---------------------------------------------------------------- blocks (master 6.2, 5)


class BlockBody(Container):
    pool_id: Hash32
    height: uint64
    prev_hash: Hash32
    time_ms: uint64
    merkle_root: Hash32
    decisions: List[Decision, 128]


def _decision_root(decisions) -> bytes | None:
    return merkle_root([container_hash(d) for d in decisions])


def verify_block(block: Block, prev_hash: bytes, primary_key: bytes) -> None:
    """Empty block, wrong prev_hash, wrong Merkle root, bad signature, in that order."""
    if len(block.decisions) == 0:
        raise BlockError("EmptyBlock")
    if bytes(block.prev_hash) != bytes(prev_hash):
        raise BlockError("BadPrevHash")
    root = _decision_root(block.decisions)
    if root is None or bytes(root) != bytes(block.merkle_root):
        raise BlockError("BadMerkleRoot")
    if not verify(primary_key, "block", _body(BlockBody, block).encode_bytes(), block.signature):
        raise BlockError("BadBlockSignature")


# ---------------------------------------------------------------- consensus (master 8.2, 8.3)


@dataclass(frozen=True)
class RoleParams:
    validator_percent: int
    relayer_percent: int
    backup_percent: int
    min_validators: int
    approval_exceed_percent: int
    testbench_small: bool = False


@dataclass(frozen=True)
class RoleSizes:
    v: int
    r: int
    b: int
    approvals: int


def _ceil_percent(percent: int, n: int) -> int:
    return -(-(percent * n) // 100)


def role_sizes(n: int, p: RoleParams) -> RoleSizes:
    by_percent = _ceil_percent(p.validator_percent, n)
    if p.testbench_small:
        v, r = max(by_percent, 1), max(_ceil_percent(p.relayer_percent, n), 1)
    else:
        v, r = max(by_percent, p.min_validators), _ceil_percent(p.relayer_percent, n)
    b = min(_ceil_percent(p.backup_percent, n), max(r - 1, 0))
    return RoleSizes(v, r, b, (p.approval_exceed_percent * v) // 100 + 1)


def verify_vote_certificate(
    decision: Decision, roles: RoleList, keys: Mapping[bytes, bytes], approvals: int
) -> bool:
    """Ignore non-validator and repeat votes, check the rest, recompute the outcome; it must equal the flag."""
    if bytes(roles.pool_id) != bytes(decision.pool_id):
        raise ConsensusError("PoolMismatch")
    tx = bytes(container_hash(decision.tx.body))
    validators = {bytes(a) for a in roles.validators}
    seen: set[bytes] = set()
    yes = 0
    for sv in decision.votes:
        v = sv.vote
        who = bytes(v.validator)
        if who not in validators or who in seen:
            continue
        seen.add(who)
        if bytes(v.tx_id) != tx or bytes(v.pool_id) != bytes(decision.pool_id):
            raise ConsensusError("VoteMismatch")
        key = keys.get(who)
        if key is None:
            raise ConsensusError("UnknownValidatorKey")
        if bytes(address_from_key(PublicKeyBytes(key))) != who or not verify(key, "vote", v.encode_bytes(), sv.signature):
            raise ConsensusError("BadVoteSignature")
        if bool(v.approve):
            yes += 1
    outcome = yes >= approvals
    if outcome != bool(decision.approved):
        raise ConsensusError("OutcomeMismatch")
    return outcome

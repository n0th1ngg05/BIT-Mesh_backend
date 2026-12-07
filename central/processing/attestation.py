"""Android Key Attestation verification for production enrolment (master 8.5, blueprint 09-attestation.md) [P-20, P-28].

`EnrolRequest.evidence` is the SSZ of `AttestationEvidence` (decision 0007): the certificate chains of the signing key and
of the encryption key, DER, leaf first. Each chain is checked for: structure (2 to 8 certificates), validity period at the
time of the request, signatures from the leaf up to a **pinned root**, revocation (Google's status list, refreshed by the
operator), and the Key Description extension of the leaf (OID 1.3.6.1.4.1.11129.2.1.17): the challenge central issued, a
security level of TEE or StrongBox (never Software), the key's purpose (sign for the signing key, key agreement for the
encryption key), algorithm EC, curve P-256. The leaf's public key must be the key in the request. The level of the result is
the lower of the two chains and must equal the level the request claims.

The pinned roots are PEM files in `central/processing/attestation_roots/` (an operator task, see that folder's README).
The folder can be replaced with `BITMESH_ATTESTATION_ROOTS` in testbench mode only. DER is read by the small reader below,
so no ASN.1 library is needed [OPEN-105].
"""
from __future__ import annotations

import json
import time
from dataclasses import dataclass
from pathlib import Path

from cryptography import x509
from cryptography.exceptions import InvalidSignature
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import ec

from bitmesh_contracts.messages import AttestationEvidence, EnrolRequest

from .errors import Malformed, Unauthorised

KEY_DESCRIPTION_OID = x509.ObjectIdentifier("1.3.6.1.4.1.11129.2.1.17")
MIN_CHAIN, MAX_CHAIN = 2, 8
SOFTWARE, TEE, STRONGBOX = 0, 1, 2
PURPOSE_SIGN, PURPOSE_AGREE_KEY = 2, 6
ALGORITHM_EC, CURVE_P256 = 3, 1
TAG_PURPOSE, TAG_ALGORITHM, TAG_EC_CURVE = 1, 2, 10
DEFAULT_ROOTS = Path(__file__).resolve().parent / "attestation_roots"


@dataclass(frozen=True)
class AttestationResult:
    level: int  # 1 TEE, 2 StrongBox


def _refuse(why: str) -> Unauthorised:
    return Unauthorised(f"attestation_failed: {why}")


# ---------------------------------------------------------------------------------------------------- minimal DER reader
@dataclass(frozen=True)
class _Tlv:
    cls: int  # 0 universal, 1 application, 2 context, 3 private
    constructed: bool
    number: int
    value: bytes


def _read(data: bytes, pos: int = 0) -> tuple[_Tlv, int]:
    if pos >= len(data):
        raise ValueError("DER ends too early")
    first = data[pos]
    pos += 1
    number = first & 0x1F
    if number == 0x1F:  # high tag number: base-128 digits, high bit set on all but the last
        number = 0
        while True:
            if pos >= len(data):
                raise ValueError("DER tag ends too early")
            b = data[pos]
            pos += 1
            number = (number << 7) | (b & 0x7F)
            if not b & 0x80:
                break
    if pos >= len(data):
        raise ValueError("DER length missing")
    length = data[pos]
    pos += 1
    if length & 0x80:
        count = length & 0x7F
        if count == 0 or count > 4 or pos + count > len(data):
            raise ValueError("bad DER length")
        length = int.from_bytes(data[pos:pos + count], "big")
        pos += count
    end = pos + length
    if end > len(data):
        raise ValueError("DER value runs past the end")
    return _Tlv(first >> 6, bool(first & 0x20), number, data[pos:end]), end


def _children(value: bytes) -> list[_Tlv]:
    out, pos = [], 0
    while pos < len(value):
        item, pos = _read(value, pos)
        out.append(item)
    return out


def _int(item: _Tlv) -> int:
    if item.cls != 0 or item.number not in (2, 10) or not item.value:
        raise ValueError("expected INTEGER or ENUMERATED")
    return int.from_bytes(item.value, "big", signed=True)


@dataclass(frozen=True)
class _AuthList:
    purposes: frozenset[int]
    algorithm: int | None
    curve: int | None


def _auth_list(item: _Tlv) -> _AuthList:
    if item.cls != 0 or item.number != 16:
        raise ValueError("authorization list is not a SEQUENCE")
    purposes: set[int] = set()
    algorithm = curve = None
    for entry in _children(item.value):
        if entry.cls != 2:
            continue
        if entry.number == TAG_PURPOSE:
            inner, _ = _read(entry.value)
            purposes = {_int(x) for x in _children(inner.value)}
        elif entry.number == TAG_ALGORITHM:
            algorithm = _int(_read(entry.value)[0])
        elif entry.number == TAG_EC_CURVE:
            curve = _int(_read(entry.value)[0])
    return _AuthList(frozenset(purposes), algorithm, curve)


@dataclass(frozen=True)
class _KeyDescription:
    attestation_level: int
    keymaster_level: int
    challenge: bytes
    tee: _AuthList


def _key_description(cert: x509.Certificate) -> _KeyDescription:
    try:
        ext = cert.extensions.get_extension_for_oid(KEY_DESCRIPTION_OID)
    except x509.ExtensionNotFound:
        raise _refuse("the leaf certificate has no key description") from None
    try:
        seq, end = _read(ext.value.value)
        if seq.cls != 0 or seq.number != 16 or end != len(ext.value.value):
            raise ValueError("key description is not one SEQUENCE")
        items = _children(seq.value)
        if len(items) < 8 or items[4].cls != 0 or items[4].number != 4:
            raise ValueError("key description has too few fields")
        return _KeyDescription(_int(items[1]), _int(items[3]), items[4].value, _auth_list(items[7]))
    except ValueError as exc:
        raise _refuse(f"the key description is not valid: {exc}") from None


# ------------------------------------------------------------------------------------------------------------ verifier
def load_roots(folder: Path | None) -> list[bytes]:
    """The pinned roots (DER) from the `*.pem` files of a folder; a missing folder gives none."""
    if folder is None or not Path(folder).is_dir():
        return []
    roots = []
    for path in sorted(Path(folder).glob("*.pem")):
        for cert in x509.load_pem_x509_certificates(path.read_bytes()):
            roots.append(cert.public_bytes(serialization.Encoding.DER))
    return roots


def load_revoked(path: Path | None) -> set[str]:
    """Serial numbers (lowercase hex, no leading zeros) with a status in Google's list (`{"entries": {serial: {...}}}`)."""
    if path is None or not Path(path).is_file():
        return set()
    entries = json.loads(Path(path).read_text()).get("entries", {})
    return {str(k).lower().lstrip("0") for k in entries}


class AttestationVerifier:
    def __init__(self, roots: list[bytes], revoked: set[str], revocation_file: Path | None = None) -> None:
        self._roots = list(roots)
        self._revoked = set(revoked)
        self._revocation_file = revocation_file

    @classmethod
    def from_files(cls, roots_dir: Path | None, revocation_file: Path | None) -> "AttestationVerifier":
        return cls(load_roots(roots_dir), load_revoked(revocation_file), revocation_file)

    def root_count(self) -> int:
        return len(self._roots)

    def revocation_age_s(self, now_ms: int) -> int | None:
        """Age of the revocation list file, or None when there is none (shown by central's `/health`)."""
        if self._revocation_file is None or not Path(self._revocation_file).is_file():
            return None
        return max(0, int(now_ms / 1000 - Path(self._revocation_file).stat().st_mtime))

    def verify(self, req: EnrolRequest, challenge: bytes, now_ms: int) -> AttestationResult:
        try:
            evidence = AttestationEvidence.decode_bytes(bytes(req.evidence))
        except Exception as exc:  # remerkleable raises several error types for bad SSZ
            raise Malformed(f"evidence is not an AttestationEvidence: {exc}") from None
        sign_level = self._check_chain([bytes(c) for c in evidence.sign_chain], "signing_key", bytes(req.signing_key),
                                       PURPOSE_SIGN, challenge, now_ms)
        enc_level = self._check_chain([bytes(c) for c in evidence.enc_chain], "encryption_key", bytes(req.encryption_key),
                                      PURPOSE_AGREE_KEY, challenge, now_ms)
        level = min(sign_level, enc_level)
        if int(req.attestation) != level:
            raise _refuse(f"the request claims attestation {int(req.attestation)} but the chains prove {level}")
        return AttestationResult(level=level)

    def _check_chain(self, ders: list[bytes], which: str, request_key: bytes, purpose: int, challenge: bytes, now_ms: int) -> int:
        if not MIN_CHAIN <= len(ders) <= MAX_CHAIN:
            raise _refuse(f"the {which} chain must have {MIN_CHAIN} to {MAX_CHAIN} certificates, it has {len(ders)}")
        try:
            certs = [x509.load_der_x509_certificate(d) for d in ders]
        except ValueError as exc:
            raise Malformed(f"the {which} chain holds a certificate that cannot be read: {exc}") from None
        if not self._roots:
            raise _refuse("no pinned attestation roots are installed on this server")
        now = _utc(now_ms)
        for cert in certs:
            if not cert.not_valid_before_utc <= now <= cert.not_valid_after_utc:
                raise _refuse(f"a certificate of the {which} chain is not valid at this time")
            if format(cert.serial_number, "x") in self._revoked:
                raise _refuse(f"a certificate of the {which} chain is revoked")
        for child, parent in zip(certs, certs[1:]):
            try:
                child.verify_directly_issued_by(parent)
            except (InvalidSignature, ValueError, TypeError):
                raise _refuse(f"a signature in the {which} chain does not verify") from None
        if not self._anchored(certs[-1]):
            raise _refuse(f"the {which} chain does not end in a pinned root")
        desc = _key_description(certs[0])
        if desc.challenge != challenge:
            raise _refuse(f"the attestation challenge of the {which} is not the one issued")
        level = min(desc.attestation_level, desc.keymaster_level)
        if level < TEE or level > STRONGBOX:
            raise _refuse(f"the {which} is software-backed (security level {level})")
        if purpose not in desc.tee.purposes:
            raise _refuse(f"the {which} lacks the required purpose {purpose} in the hardware-enforced list")
        if desc.tee.algorithm != ALGORITHM_EC:
            raise _refuse(f"the {which} algorithm is not EC")
        if desc.tee.curve is not None and desc.tee.curve != CURVE_P256:
            raise _refuse(f"the {which} curve is not P-256")
        public = certs[0].public_key()
        if not isinstance(public, ec.EllipticCurvePublicKey) or not isinstance(public.curve, ec.SECP256R1):
            raise _refuse(f"the {which} leaf key is not a P-256 key")
        compressed = public.public_bytes(serialization.Encoding.X962, serialization.PublicFormat.CompressedPoint)
        if compressed != request_key:
            raise _refuse(f"the leaf key of the chain is not the request's {which}")
        return level

    def _anchored(self, last: x509.Certificate) -> bool:
        if last.public_bytes(serialization.Encoding.DER) in self._roots:
            return True
        for der in self._roots:  # the root may be left out of the chain: the last certificate then names it as issuer
            try:
                last.verify_directly_issued_by(x509.load_der_x509_certificate(der))
                return True
            except (InvalidSignature, ValueError, TypeError):
                continue
        return False


def _utc(ms: int):
    import datetime as dt

    return dt.datetime.fromtimestamp(ms / 1000, dt.timezone.utc)

"""Builds synthetic Android Key Attestation chains for the verifier tests (no real device chains exist in this repository).

The DER here is written by a small encoder of its own, not by `central.processing.attestation`, so a mistake in one
cannot hide a mistake in the other."""
from __future__ import annotations

import datetime as dt
from dataclasses import dataclass

from cryptography import x509
from cryptography.hazmat.primitives import hashes, serialization
from cryptography.hazmat.primitives.asymmetric import ec
from cryptography.x509.oid import NameOID

KEY_DESCRIPTION_OID = x509.ObjectIdentifier("1.3.6.1.4.1.11129.2.1.17")
SOFTWARE, TEE, STRONGBOX = 0, 1, 2
PURPOSE_SIGN, PURPOSE_AGREE = 2, 6


def _len(n: int) -> bytes:
    if n < 0x80:
        return bytes([n])
    body = n.to_bytes((n.bit_length() + 7) // 8, "big")
    return bytes([0x80 | len(body)]) + body


def tlv(tag: bytes, content: bytes) -> bytes:
    return tag + _len(len(content)) + content


def integer(v: int) -> bytes:
    body = v.to_bytes(max(1, (v.bit_length() + 8) // 8), "big")
    return tlv(b"\x02", body)


def enum(v: int) -> bytes:
    return tlv(b"\x0a", bytes([v]))


def octets(b: bytes) -> bytes:
    return tlv(b"\x04", b)


def sequence(*parts: bytes) -> bytes:
    return tlv(b"\x30", b"".join(parts))


def explicit(number: int, content: bytes) -> bytes:
    """[number] EXPLICIT, with the high-tag-number form from 31 up (Android uses tags such as 503 and 702)."""
    if number < 31:
        tag = bytes([0xA0 | number])
    else:
        groups = []
        n = number
        while n:
            groups.append(n & 0x7F)
            n >>= 7
        groups.reverse()
        tag = bytes([0xBF]) + bytes([g | 0x80 for g in groups[:-1]] + [groups[-1]])
    return tlv(tag, content)


def authorization_list(purposes=(PURPOSE_SIGN,), algorithm: int | None = 3, curve: int | None = 1, key_size: int | None = 256) -> bytes:
    parts = []
    if purposes is not None:
        parts.append(explicit(1, tlv(b"\x31", b"".join(integer(p) for p in purposes))))
    if algorithm is not None:
        parts.append(explicit(2, integer(algorithm)))
    if key_size is not None:
        parts.append(explicit(3, integer(key_size)))
    if curve is not None:
        parts.append(explicit(10, integer(curve)))
    parts.append(explicit(503, tlv(b"\x05", b"")))  # noAuthRequired [503] NULL, as on a real device
    parts.append(explicit(702, integer(0)))  # origin generated
    return sequence(*parts)


def key_description(challenge: bytes, attestation_level=TEE, keymaster_level=None, tee=None, software=None) -> bytes:
    keymaster_level = attestation_level if keymaster_level is None else keymaster_level
    return sequence(
        integer(300), enum(attestation_level), integer(300), enum(keymaster_level), octets(challenge), octets(b""),
        software if software is not None else sequence(),
        tee if tee is not None else authorization_list(),
    )


def _name(common_name: str) -> x509.Name:
    return x509.Name([x509.NameAttribute(NameOID.COMMON_NAME, common_name)])


@dataclass
class Chain:
    der: list[bytes]  # leaf first, root last
    root_der: bytes
    leaf_key: ec.EllipticCurvePrivateKey
    certs: list[x509.Certificate]


def compressed(public) -> bytes:
    return public.public_bytes(serialization.Encoding.X962, serialization.PublicFormat.CompressedPoint)


def make_root(name="Test Root"):
    key = ec.generate_private_key(ec.SECP256R1())
    now = dt.datetime.now(dt.timezone.utc)
    cert = (
        x509.CertificateBuilder().subject_name(_name(name)).issuer_name(_name(name)).public_key(key.public_key())
        .serial_number(x509.random_serial_number()).not_valid_before(now - dt.timedelta(days=3650))
        .not_valid_after(now + dt.timedelta(days=3650))
        .add_extension(x509.BasicConstraints(ca=True, path_length=None), critical=True)
        .sign(key, hashes.SHA256())
    )
    return key, cert


def make_chain(root, challenge: bytes, leaf_key=None, description: bytes | None = None, intermediates=1, leaf_days=(-1, 365),
               sign_leaf_with=None, drop_root=False, **description_kwargs) -> Chain:
    root_key, root_cert = root
    now = dt.datetime.now(dt.timezone.utc)
    leaf_key = leaf_key or ec.generate_private_key(ec.SECP256R1())
    parents = [(root_key, root_cert)]
    for i in range(intermediates):
        k = ec.generate_private_key(ec.SECP256R1())
        issuer_key, issuer_cert = parents[-1]
        c = (
            x509.CertificateBuilder().subject_name(_name(f"Intermediate {i}")).issuer_name(issuer_cert.subject).public_key(k.public_key())
            .serial_number(x509.random_serial_number()).not_valid_before(now - dt.timedelta(days=100))
            .not_valid_after(now + dt.timedelta(days=1000))
            .add_extension(x509.BasicConstraints(ca=True, path_length=None), critical=True)
            .sign(issuer_key, hashes.SHA256())
        )
        parents.append((k, c))
    issuer_key, issuer_cert = parents[-1]
    desc = description if description is not None else key_description(challenge, **description_kwargs)
    leaf = (
        x509.CertificateBuilder().subject_name(_name("Android Keystore Key")).issuer_name(issuer_cert.subject).public_key(leaf_key.public_key())
        .serial_number(x509.random_serial_number()).not_valid_before(now + dt.timedelta(days=leaf_days[0]))
        .not_valid_after(now + dt.timedelta(days=leaf_days[1]))
        .add_extension(x509.UnrecognizedExtension(KEY_DESCRIPTION_OID, desc), critical=False)
        .sign(sign_leaf_with or issuer_key, hashes.SHA256())
    )
    certs = [leaf] + [c for _, c in reversed(parents[1:])] + ([] if drop_root else [root_cert])
    der = [c.public_bytes(serialization.Encoding.DER) for c in certs]
    return Chain(der=der, root_der=root_cert.public_bytes(serialization.Encoding.DER), leaf_key=leaf_key, certs=certs)

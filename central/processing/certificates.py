"""Issuing device and balance certificates (master 7.4, 8.5) [P-19, P-28]."""
from __future__ import annotations

from bitmesh_contracts import crypto
from bitmesh_contracts.config import Config
from bitmesh_contracts.ids import address_from_key
from bitmesh_contracts.messages import BalanceCertificate, DeviceCertificate, IssuerCertificate
from bitmesh_contracts.types import Address, Hash32, List, PublicKeyBytes, SignatureBytes
from remerkleable.basic import boolean, uint8, uint64

from central.records.keys import DAY_MS, KeyManager
from central.records.repo import Records

REVOKED_LIMIT = 1024  # `BalanceCertificate.revoked` is List[Address, 1024]


def issue_device_cert(
    keys: KeyManager, config: Config, signing_key: bytes, encryption_key: bytes, attestation: int, now_ms: int
) -> tuple[DeviceCertificate, IssuerCertificate]:
    """Device certificate valid from `now_ms` for `certs.device_valid_days`, with the issuer certificate that signed it."""
    issuer, private = keys.current_issuer(now_ms)
    fields = dict(
        address=Address(bytes(address_from_key(PublicKeyBytes(signing_key)))),
        signing_key=PublicKeyBytes(signing_key),
        encryption_key=PublicKeyBytes(encryption_key),
        attestation=uint8(attestation),
        issued_ms=uint64(now_ms),
        expires_ms=uint64(now_ms + int(config.get("certs.device_valid_days")) * DAY_MS),
        issuer_key_id=Hash32(bytes(issuer.key_id)),
    )
    signature = crypto.sign(private, "device-cert", crypto.DeviceCertificateBody(**fields).encode_bytes())
    return DeviceCertificate(**fields, signature=SignatureBytes(signature)), issuer


def issue_balance_cert(
    keys: KeyManager, records: Records, conn, address: bytes, now_ms: int
) -> tuple[BalanceCertificate, IssuerCertificate]:
    """Balance certificate for the account's current balance, nonce and pool flag, with the revocation list.
    Raises `KeyError` for an unknown account. At most 1024 revoked addresses fit the contract; beyond that the list
    holds the first 1024 by address (known limit, see central.md)."""
    account = records.get_account(conn, address)
    if account is None:
        raise KeyError(address)
    issuer, private = keys.current_issuer(now_ms)
    revoked = records.list_revoked(conn)[:REVOKED_LIMIT]
    fields = dict(
        address=Address(address),
        balance=uint64(account.balance),
        last_nonce=uint64(account.last_nonce),
        issued_ms=uint64(now_ms),
        in_pool=boolean(account.pool_locked_pool_id is not None),
        revoked=List[Address, 1024](*[Address(a) for a in revoked]),
        issuer_key_id=Hash32(bytes(issuer.key_id)),
    )
    signature = crypto.sign(private, "balance-cert", crypto.BalanceCertificateBody(**fields).encode_bytes())
    return BalanceCertificate(**fields, signature=SignatureBytes(signature)), issuer

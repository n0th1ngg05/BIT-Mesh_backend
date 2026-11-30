#!/usr/bin/env python3
"""Writes contracts/test-vectors/central-certs.json: certificates issued by the real central key manager, checked by
Python (tests/central/test_certificates.py) and by Rust (node/crates/app/tests/central_certs.rs).

Needs PostgreSQL:  tools/with-postgres.sh python tools/gen_central_certs.py
Signatures differ on every run (Python signing is randomised), so the file is regenerated only when the certificate
format changes; both test suites check validity, not bytes.
"""
import json
import os
import tempfile
import uuid
from pathlib import Path

from sqlalchemy import create_engine, text
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import ec

from bitmesh_contracts.config import Mode, load_config
from central.processing import certificates
from central.records import schema
from central.records.keys import DAY_MS, KeyManager
from central.records.repo import Account, Records

BACKEND = Path(__file__).resolve().parents[1]
NOW = 1_800_000_000_000


def pub(key) -> bytes:
    return key.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.CompressedPoint)


def hx(b: bytes) -> str:
    return "0x" + bytes(b).hex()


def main() -> None:
    url = os.environ["BITMESH_TEST_DB_URL"]
    name = "gen_" + uuid.uuid4().hex[:10]
    admin = create_engine(url, isolation_level="AUTOCOMMIT")
    with admin.connect() as c:
        c.execute(text(f'CREATE SCHEMA "{name}"'))
    engine = create_engine(url, connect_args={"options": f"-csearch_path={name}"})
    schema.metadata.create_all(engine)
    try:
        config = load_config(BACKEND / "config", Mode.TESTBENCH, None)
        rec = Records()
        with tempfile.TemporaryDirectory() as tmp:
            km = KeyManager(tmp, rec, Mode.TESTBENCH, config, engine)
            root = km.root_public()
            signing = pub(ec.generate_private_key(ec.SECP256R1()))
            enc = pub(ec.generate_private_key(ec.SECP256R1()))
            device, issuer1 = certificates.issue_device_cert(km, config, signing, enc, 0, NOW)
            address = bytes(device.address)
            later = NOW + 31 * DAY_MS
            with engine.begin() as conn:
                rec.upsert_account(conn, Account(address, 5000, 3, b"\x09" * 32))
                rec.insert_device(conn, b"\x77" * 20, b"\x02" * 33, b"\x03" * 33, 0, 1, 2)
                rec.revoke_device(conn, b"\x77" * 20)
                balance1, bal_issuer1 = certificates.issue_balance_cert(km, rec, conn, address, NOW + 10)
                balance2, bal_issuer2 = certificates.issue_balance_cert(km, rec, conn, address, later)
            issuer2 = bal_issuer2
            assert bytes(issuer2.key_id) != bytes(issuer1.key_id)

            def case(name, fn, issuer, now, expect, device_cert=None, balance=None, revoked=()):
                out = {"name": name, "fn": fn, "root_key": hx(root), "issuer_cert_ssz": issuer.encode_bytes().hex(),
                       "device_cert_ssz": (device_cert or device).encode_bytes().hex(), "revoked": [hx(a) for a in revoked],
                       "now_ms": now, "expect": expect}
                if balance is not None:
                    out["balance_cert_ssz"] = balance.encode_bytes().hex()
                return out

            cases = [
                case("issuer/valid", "verify_issuer", issuer1, NOW + 1, "ok"),
                case("issuer/expired_after_rollover", "verify_issuer", issuer1, later, "Expired"),
                case("issuer/second_issuer_valid", "verify_issuer", issuer2, later, "ok"),
                case("device/valid", "verify_device", issuer1, NOW + 1, "ok"),
                case("device/valid_after_issuer_rollover", "verify_device", issuer1, later, "ok"),
                case("device/revoked", "verify_device", issuer1, NOW + 1, "Revoked", revoked=[address]),
                case("balance/valid", "verify_balance", bal_issuer1, NOW + 10, "ok", balance=balance1),
                case("balance/valid_second_issuer", "verify_balance", issuer2, later, "ok", balance=balance2),
            ]
        out = BACKEND / "contracts" / "test-vectors" / "central-certs.json"
        out.write_text(json.dumps({"version": 1, "cases": cases}, indent=2) + "\n")
        print("wrote", out)
    finally:
        engine.dispose()
        with admin.connect() as c:
            c.execute(text(f'DROP SCHEMA "{name}" CASCADE'))


if __name__ == "__main__":
    main()

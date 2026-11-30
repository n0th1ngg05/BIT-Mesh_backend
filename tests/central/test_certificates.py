"""Phase 3, task 2: keys and certificate issuance (master 7.4, 8.5)."""
import json
from pathlib import Path

import pytest
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import ec

from bitmesh_contracts import crypto, ids
from bitmesh_contracts.config import Mode, load_config
from bitmesh_contracts.messages import BalanceCertificate, DeviceCertificate, IssuerCertificate
from bitmesh_contracts.types import from_hex
from central.processing import certificates
from central.records.keys import KeyManager, KeyManagerError
from central.records.repo import Account, Records

CONFIG_DIR = Path(__file__).resolve().parents[2] / "config"
VECTORS = Path(__file__).resolve().parents[2] / "contracts" / "test-vectors" / "central-certs.json"
DAY = 86_400_000
NOW = 1_800_000_000_000
ADDR = b"\x11" * 20


def config(mode=Mode.TESTBENCH):
    return load_config(CONFIG_DIR, mode, None)


def pub_of(private_key) -> bytes:
    return private_key.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.CompressedPoint)


def device_keys():
    return pub_of(ec.generate_private_key(ec.SECP256R1())), pub_of(ec.generate_private_key(ec.SECP256R1()))


def manager(tmp_path, db, mode=Mode.TESTBENCH):
    return KeyManager(tmp_path, Records(), mode, config(mode), db)


def test_testbench_generates_a_root_key_once_and_reuses_it(tmp_path, db):
    first = manager(tmp_path, db)
    root = first.root_public()
    assert len(root) == 33 and root[0] in (2, 3)
    assert (tmp_path / "keys" / "root.pem").exists()
    assert manager(tmp_path, db).root_public() == root


def test_production_without_a_root_file_fails_startup(tmp_path, db):
    with pytest.raises(KeyManagerError, match="root.pem"):
        manager(tmp_path, db, Mode.PRODUCTION)
    assert not (tmp_path / "keys" / "root.pem").exists(), "production never invents a root key"


def test_production_loads_the_root_from_its_file(tmp_path, db):
    key = ec.generate_private_key(ec.SECP256R1())
    (tmp_path / "keys").mkdir()
    (tmp_path / "keys" / "root.pem").write_bytes(
        key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
    assert manager(tmp_path, db, Mode.PRODUCTION).root_public() == pub_of(key)


def test_issuer_certificate_chain_and_validity(tmp_path, db):
    km = manager(tmp_path, db)
    cert, _ = km.current_issuer(NOW)
    assert int(cert.valid_from_ms) == NOW and int(cert.valid_until_ms) == NOW + 30 * DAY  # certs.issuer_valid_days
    assert bytes(cert.key_id) == bytes(ids.sha256(bytes(cert.public_key)))
    crypto.verify_issuer(km.root_public(), cert, NOW)
    # the same issuer is used while it is valid, also by a restarted manager
    assert bytes(km.current_issuer(NOW + DAY)[0].key_id) == bytes(cert.key_id)
    assert bytes(manager(tmp_path, db).current_issuer(NOW + 2 * DAY)[0].key_id) == bytes(cert.key_id)


def test_issuer_rollover_keeps_old_certificates_verifiable(tmp_path, db):
    km = manager(tmp_path, db)
    signing, enc = device_keys()
    dev, issuer1 = certificates.issue_device_cert(km, config(), signing, enc, 0, NOW)
    later = NOW + 31 * DAY  # past issuer 1's valid_until
    issuer2, _ = km.current_issuer(later)
    assert bytes(issuer2.key_id) != bytes(issuer1.key_id)
    with pytest.raises(crypto.CertError) as exc:
        crypto.verify_issuer(km.root_public(), issuer1, later)
    assert exc.value.code == "Expired"
    crypto.verify_issuer(km.root_public(), issuer2, later)
    # the device certificate issued under issuer 1 still verifies (leaf checked at its issue time)
    crypto.verify_device(km.root_public(), issuer1, dev, [], later)
    assert bytes(km.issuer_cert_for(bytes(issuer1.key_id)).key_id) == bytes(issuer1.key_id)
    # a certificate signed after the rollover names the new issuer
    dev2, issuer_used = certificates.issue_device_cert(km, config(), signing, enc, 0, later)
    assert bytes(dev2.issuer_key_id) == bytes(issuer2.key_id) == bytes(issuer_used.key_id)


def test_device_certificate_fields_and_verification(tmp_path, db):
    km = manager(tmp_path, db)
    signing, enc = device_keys()
    dev, issuer = certificates.issue_device_cert(km, config(), signing, enc, 2, NOW)
    assert bytes(dev.address) == bytes(ids.address_from_key(signing)) and bytes(dev.signing_key) == signing
    assert (int(dev.attestation), int(dev.issued_ms), int(dev.expires_ms)) == (2, NOW, NOW + 365 * DAY)
    crypto.verify_device(km.root_public(), issuer, dev, [], NOW)
    with pytest.raises(crypto.CertError) as exc:
        crypto.verify_device(km.root_public(), issuer, dev, [bytes(dev.address)], NOW)
    assert exc.value.code == "Revoked"


def test_balance_certificate_carries_balance_pool_flag_and_revocations(tmp_path, db):
    km, rec = manager(tmp_path, db), Records()
    signing, enc = device_keys()
    dev, issuer = certificates.issue_device_cert(km, config(), signing, enc, 0, NOW)
    addr = bytes(dev.address)
    with db.begin() as conn:
        rec.upsert_account(conn, Account(addr, 1234, 6, None))
        rec.insert_device(conn, b"\x77" * 20, b"\x02" * 33, b"\x03" * 33, 0, 1, 2)
        rec.revoke_device(conn, b"\x77" * 20)
        bal, issuer_b = certificates.issue_balance_cert(km, rec, conn, addr, NOW + 5)
    assert isinstance(bal, BalanceCertificate)
    assert (int(bal.balance), int(bal.last_nonce), int(bal.issued_ms), bool(bal.in_pool)) == (1234, 6, NOW + 5, False)
    assert [bytes(a) for a in bal.revoked] == [b"\x77" * 20]
    crypto.verify_balance(km.root_public(), issuer_b, bal, dev)
    with db.begin() as conn:
        rec.upsert_account(conn, Account(addr, 1234, 6, b"\x09" * 32))
        locked, _ = certificates.issue_balance_cert(km, rec, conn, addr, NOW + 6)
    assert bool(locked.in_pool) is True


def test_balance_certificate_for_an_unknown_account_raises(tmp_path, db):
    with db.begin() as conn:
        with pytest.raises(KeyError):
            certificates.issue_balance_cert(manager(tmp_path, db), Records(), conn, ADDR, NOW)


def test_revocation_list_is_capped_at_the_contract_limit(tmp_path, db):
    km, rec = manager(tmp_path, db), Records()
    with db.begin() as conn:
        rec.upsert_account(conn, Account(ADDR, 1, 0, None))
        for i in range(1030):
            a = i.to_bytes(20, "big")
            rec.insert_device(conn, a, b"\x02" * 33, b"\x03" * 33, 0, 1, 2)
            rec.revoke_device(conn, a)
        bal, _ = certificates.issue_balance_cert(km, rec, conn, ADDR, NOW)
    assert len(bal.revoked) == 1024


def test_committed_central_vectors_verify_in_python():
    doc = json.loads(VECTORS.read_text())
    assert doc["version"] == 1 and len(doc["cases"]) >= 6
    for case in doc["cases"]:
        root = from_hex(case["root_key"])
        issuer = IssuerCertificate.decode_bytes(bytes.fromhex(case["issuer_cert_ssz"]))
        try:
            if case["fn"] == "verify_issuer":
                crypto.verify_issuer(root, issuer, case["now_ms"])
            elif case["fn"] == "verify_device":
                dev = DeviceCertificate.decode_bytes(bytes.fromhex(case["device_cert_ssz"]))
                crypto.verify_device(root, issuer, dev, [from_hex(a) for a in case["revoked"]], case["now_ms"])
            else:
                bal = BalanceCertificate.decode_bytes(bytes.fromhex(case["balance_cert_ssz"]))
                dev = DeviceCertificate.decode_bytes(bytes.fromhex(case["device_cert_ssz"]))
                crypto.verify_balance(root, issuer, bal, dev)
            result = "ok"
        except crypto.CertError as exc:
            result = exc.code
        assert result == case["expect"], case["name"]

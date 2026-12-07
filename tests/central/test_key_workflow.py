"""Phase 9, task 4: the offline root key workflow (`bitmesh-central keys create-root / issue`) and a production
central that holds no root private key, only the root public key and an installed issuer."""
import stat
from pathlib import Path

import pytest

from bitmesh_contracts import crypto
from bitmesh_contracts.config import Mode, load_config
from bitmesh_contracts.messages import IssuerCertificate
from central.processing import certificates
from central.records.keys import KeyManager, KeyManagerError, create_root, issue_issuer, keys_cli
from central.records.repo import Records

CONFIG_DIR = Path(__file__).resolve().parents[2] / "config"
DAY = 86_400_000
NOW = 1_800_000_000_000


def prod_config():
    return load_config(CONFIG_DIR, Mode.PRODUCTION, None)


def test_create_root_writes_a_private_key_and_its_public_key(tmp_path):
    pub = create_root(tmp_path / "offline")
    pem = tmp_path / "offline" / "root.pem"
    assert stat.S_IMODE(pem.stat().st_mode) == 0o600
    text = (tmp_path / "offline" / "root.pub").read_text().strip()
    assert bytes.fromhex(text) == pub and len(pub) == 33


def test_create_root_never_overwrites_a_root_key(tmp_path):
    create_root(tmp_path)
    before = (tmp_path / "root.pem").read_bytes()
    with pytest.raises(KeyManagerError, match="already"):
        create_root(tmp_path)
    assert (tmp_path / "root.pem").read_bytes() == before


def test_issue_writes_an_issuer_the_root_signed(tmp_path):
    pub = create_root(tmp_path / "root")
    key_id = issue_issuer(tmp_path / "root", tmp_path / "out", 30, NOW)
    cert = IssuerCertificate.decode_bytes((tmp_path / "out" / f"issuer-{key_id.hex()[:16]}.cert").read_bytes())
    assert (tmp_path / "out" / f"issuer-{key_id.hex()[:16]}.pem").exists()
    crypto.verify_issuer(pub, cert, NOW)
    assert (int(cert.valid_from_ms), int(cert.valid_until_ms)) == (NOW, NOW + 30 * DAY)
    with pytest.raises(crypto.CertError):
        crypto.verify_issuer(pub, cert, NOW + 31 * DAY)


def test_issue_without_a_root_key_fails(tmp_path):
    with pytest.raises(KeyManagerError, match="root.pem"):
        issue_issuer(tmp_path, tmp_path / "out", 30, NOW)


def _install(tmp_path, db, valid_days=30, now=NOW):
    """What the operator does: root and issuer made offline, only root.pub and the issuer files copied to the server."""
    pub = create_root(tmp_path / "offline")
    issue_issuer(tmp_path / "offline", tmp_path / "offline" / "issued", valid_days, now)
    server_keys = tmp_path / "server" / "keys"
    server_keys.mkdir(parents=True)
    (server_keys / "root.pub").write_text((tmp_path / "offline" / "root.pub").read_text())
    for f in (tmp_path / "offline" / "issued").iterdir():
        (server_keys / f.name).write_bytes(f.read_bytes())
    return pub, KeyManager(tmp_path / "server", Records(), Mode.PRODUCTION, prod_config(), db)


def test_production_runs_with_only_the_root_public_key_and_an_installed_issuer(tmp_path, db):
    pub, km = _install(tmp_path, db)
    assert km.root_public() == pub
    assert not (tmp_path / "server" / "keys" / "root.pem").exists()
    cert, _key = km.current_issuer(NOW + 1000)
    crypto.verify_issuer(pub, cert, NOW + 1000)
    dev, issuer = certificates.issue_device_cert(km, prod_config(), b"\x02" * 33, b"\x03" * 33, 2, NOW + 1000)
    crypto.verify_device(pub, issuer, dev, [], NOW + 1000)


def test_production_without_a_valid_issuer_says_to_make_one_offline(tmp_path, db):
    _pub, km = _install(tmp_path, db, valid_days=1)
    with pytest.raises(KeyManagerError, match="keys issue"):
        km.current_issuer(NOW + 5 * DAY)


def test_an_issuer_signed_by_another_root_is_not_installed(tmp_path, db):
    _pub, km = _install(tmp_path, db)
    other = tmp_path / "other"
    create_root(other)
    issue_issuer(other, tmp_path / "server" / "keys", 30, NOW + 7)  # an issuer from a foreign root, copied in by mistake
    cert, _ = km.current_issuer(NOW + 10)
    assert int(cert.valid_from_ms) == NOW, "only the issuer the pinned root signed is used"


def test_cli_create_root_and_issue(tmp_path, capsys):
    assert keys_cli(["create-root", "--out", str(tmp_path / "r")], now_ms=NOW) == 0
    pub = (tmp_path / "r" / "root.pub").read_text().strip()
    assert pub in capsys.readouterr().out
    assert keys_cli(["issue", "--root", str(tmp_path / "r"), "--out", str(tmp_path / "o"), "--valid-days", "7"], now_ms=NOW) == 0
    assert len(list((tmp_path / "o").glob("issuer-*.cert"))) == 1


def test_cli_rejects_bad_use(tmp_path, capsys):
    assert keys_cli([], now_ms=NOW) == 2
    assert keys_cli(["frobnicate"], now_ms=NOW) == 2
    assert keys_cli(["issue", "--root", str(tmp_path), "--out", str(tmp_path / "o")], now_ms=NOW) == 1  # no root.pem there
    assert "root.pem" in capsys.readouterr().err

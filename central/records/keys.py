"""Root and issuer keys of the central server (master 7.4, 10.2 `keys`).

Files under `<data_dir>/keys/`: `root.pem` (PKCS#8, no password), and per issuer `issuer-<id>.pem` plus
`issuer-<id>.cert` (the SSZ of its `IssuerCertificate`). The `keys` table records every key with its public key, the
private key file path (relative to `data_dir`) and `valid_until_ms`.

Production never creates a root key: `root.pem` must exist (it is kept offline and copied in), otherwise startup fails.
Testbench generates one on first run.
"""
from __future__ import annotations

import os
import threading
from pathlib import Path

from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import ec

from bitmesh_contracts import crypto
from bitmesh_contracts.config import Config, Mode
from bitmesh_contracts.ids import sha256
from bitmesh_contracts.messages import IssuerCertificate
from bitmesh_contracts.types import Hash32, PublicKeyBytes, SignatureBytes

from .repo import Records

DAY_MS = 86_400_000


class KeyManagerError(Exception):
    pass


def _public_bytes(key: ec.EllipticCurvePrivateKey) -> bytes:
    return key.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.CompressedPoint)


def _write_private(path: Path, key: ec.EllipticCurvePrivateKey) -> None:
    data = key.private_bytes(serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption())
    fd = os.open(path, os.O_WRONLY | os.O_CREAT | os.O_EXCL, 0o600)
    with os.fdopen(fd, "wb") as f:
        f.write(data)


def _load_private(path: Path) -> ec.EllipticCurvePrivateKey:
    key = serialization.load_pem_private_key(path.read_bytes(), password=None)
    if not isinstance(key, ec.EllipticCurvePrivateKey) or not isinstance(key.curve, ec.SECP256R1):
        raise KeyManagerError(f"{path} is not a P-256 private key")
    return key


class KeyManager:
    def __init__(self, data_dir, records: Records, mode: Mode, config: Config, engine) -> None:
        self._data_dir = Path(data_dir)
        self._dir = self._data_dir / "keys"
        self._records, self._config, self._engine = records, config, engine
        self._lock = threading.Lock()
        self._issuers: dict[bytes, tuple[IssuerCertificate, ec.EllipticCurvePrivateKey]] = {}
        root_path = self._dir / "root.pem"
        if root_path.exists():
            self._root = _load_private(root_path)
        elif mode is Mode.TESTBENCH:
            self._dir.mkdir(parents=True, exist_ok=True)
            self._root = ec.generate_private_key(ec.SECP256R1())
            _write_private(root_path, self._root)
        else:
            raise KeyManagerError(f"production needs the root key file {root_path}; it is never generated in production")
        self._root_pub = _public_bytes(self._root)
        root_id = bytes(sha256(self._root_pub))
        with self._engine.begin() as conn:
            if self._records.get_key(conn, root_id) is None:
                self._records.insert_key(conn, root_id, "root", self._root_pub, "keys/root.pem", 2**62)

    def root_public(self) -> bytes:
        return self._root_pub

    # ------------------------------------------------------------------ issuers
    def _load_issuer(self, row) -> tuple[IssuerCertificate, ec.EllipticCurvePrivateKey]:
        cached = self._issuers.get(row.key_id)
        if cached is None:
            path = self._data_dir / row.private_key_path
            cert_path = path.with_suffix(".cert")
            try:
                cert = IssuerCertificate.decode_bytes(cert_path.read_bytes())
                cached = (cert, _load_private(path))
            except OSError as exc:
                raise KeyManagerError(f"issuer key files missing for {row.key_id.hex()}: {exc}") from exc
            self._issuers[row.key_id] = cached
        return cached

    def current_issuer(self, now_ms: int) -> tuple[IssuerCertificate, ec.EllipticCurvePrivateKey]:
        """The newest issuer valid at `now_ms`; creates and records a new one (30 days by `certs.issuer_valid_days`) if none is."""
        with self._lock:
            with self._engine.begin() as conn:
                rows = self._records.list_keys(conn, "issuer")
            best = None
            for row in rows:
                cert, key = self._load_issuer(row)
                if int(cert.valid_from_ms) <= now_ms <= int(cert.valid_until_ms):
                    if best is None or int(cert.valid_until_ms) > int(best[0].valid_until_ms):
                        best = (cert, key)
            return best if best is not None else self._create_issuer(now_ms)

    def _create_issuer(self, now_ms: int) -> tuple[IssuerCertificate, ec.EllipticCurvePrivateKey]:
        key = ec.generate_private_key(ec.SECP256R1())
        public = _public_bytes(key)
        key_id = bytes(sha256(public))
        until = now_ms + int(self._config.get("certs.issuer_valid_days")) * DAY_MS
        body = crypto.IssuerCertificateBody(
            key_id=Hash32(key_id), public_key=PublicKeyBytes(public), valid_from_ms=now_ms, valid_until_ms=until)
        signature = crypto.sign(self._root, "issuer-cert", body.encode_bytes())
        cert = IssuerCertificate(
            key_id=Hash32(key_id), public_key=PublicKeyBytes(public), valid_from_ms=now_ms, valid_until_ms=until,
            root_signature=SignatureBytes(signature))
        name = f"issuer-{key_id.hex()[:16]}"
        self._dir.mkdir(parents=True, exist_ok=True)
        _write_private(self._dir / f"{name}.pem", key)
        (self._dir / f"{name}.cert").write_bytes(cert.encode_bytes())
        with self._engine.begin() as conn:
            self._records.insert_key(conn, key_id, "issuer", public, f"keys/{name}.pem", until)
        self._issuers[key_id] = (cert, key)
        return cert, key

    def issuer_cert_for(self, key_id: bytes) -> IssuerCertificate | None:
        """The issuer certificate with this id (current or expired), or None."""
        with self._lock:
            with self._engine.begin() as conn:
                row = self._records.get_key(conn, bytes(key_id))
            if row is None or row.kind != "issuer":
                return None
            return self._load_issuer(row)[0]

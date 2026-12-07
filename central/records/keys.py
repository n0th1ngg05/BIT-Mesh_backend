"""Root and issuer keys of the central server (master 7.4, 10.2 `keys`).

Files under `<data_dir>/keys/`: `root.pem` (PKCS#8, no password), and per issuer `issuer-<id>.pem` plus
`issuer-<id>.cert` (the SSZ of its `IssuerCertificate`). The `keys` table records every key with its public key, the
private key file path (relative to `data_dir`) and `valid_until_ms`.

Production never creates a root key. The root private key stays on an offline machine (`bitmesh-central keys
create-root`); the server needs only `root.pub` and the issuer files made offline with `keys issue`. A production server
that does have `root.pem` uses it as before (it can then make issuers itself). With neither file, startup fails.
Testbench generates a root key on first run.
"""
from __future__ import annotations

import argparse
import logging
import os
import sys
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
log = logging.getLogger(__name__)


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
        pub_path = self._dir / "root.pub"
        self._root: ec.EllipticCurvePrivateKey | None
        if root_path.exists():
            self._root = _load_private(root_path)
            self._root_pub = _public_bytes(self._root)
            root_file = "keys/root.pem"
        elif mode is Mode.TESTBENCH:
            self._dir.mkdir(parents=True, exist_ok=True)
            self._root = ec.generate_private_key(ec.SECP256R1())
            _write_private(root_path, self._root)
            self._root_pub = _public_bytes(self._root)
            root_file = "keys/root.pem"
        elif pub_path.exists():
            self._root = None  # the root private key stays offline
            self._root_pub = _read_public(pub_path)
            root_file = "keys/root.pub"
        else:
            raise KeyManagerError(
                f"production needs the root public key file {pub_path} (made offline with `bitmesh-central keys create-root`) "
                f"or the root key file {root_path}; a root key is never generated in production")
        root_id = bytes(sha256(self._root_pub))
        with self._engine.begin() as conn:
            if self._records.get_key(conn, root_id) is None:
                self._records.insert_key(conn, root_id, "root", self._root_pub, root_file, 2**62)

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
            if self._root is None:
                self._install_issuers_from_files()
            with self._engine.begin() as conn:
                rows = self._records.list_keys(conn, "issuer")
            best = None
            for row in rows:
                cert, key = self._load_issuer(row)
                if int(cert.valid_from_ms) <= now_ms <= int(cert.valid_until_ms):
                    if best is None or int(cert.valid_until_ms) > int(best[0].valid_until_ms):
                        best = (cert, key)
            return best if best is not None else self._create_issuer(now_ms)

    def _install_issuers_from_files(self) -> None:
        """Production without a root key: records the issuer files copied in (`issuer-*.cert` with its `.pem`) that the pinned root signed."""
        for cert_path in sorted(self._dir.glob("issuer-*.cert")):
            try:
                cert = IssuerCertificate.decode_bytes(cert_path.read_bytes())
                key_id = bytes(cert.key_id)
                with self._engine.begin() as conn:
                    if self._records.get_key(conn, key_id) is not None:
                        continue
                crypto.verify_issuer(self._root_pub, cert, int(cert.valid_from_ms))  # the root's signature (the window is checked at use)
                pem = cert_path.with_suffix(".pem")
                if _public_bytes(_load_private(pem)) != bytes(cert.public_key):
                    raise KeyManagerError("the private key does not belong to the certificate")
                with self._engine.begin() as conn:
                    self._records.insert_key(conn, key_id, "issuer", bytes(cert.public_key), f"keys/{pem.name}", int(cert.valid_until_ms))
            except Exception as exc:  # a bad or foreign file is skipped, never fatal
                log.warning("ignoring issuer file %s: %s", cert_path.name, exc)

    def _create_issuer(self, now_ms: int) -> tuple[IssuerCertificate, ec.EllipticCurvePrivateKey]:
        if self._root is None:
            raise KeyManagerError(
                "no issuer certificate is valid and this server holds no root key: make one on the offline machine with "
                "`bitmesh-central keys issue --root <dir>` and copy the issuer-*.pem and issuer-*.cert files into " + str(self._dir))
        until = now_ms + int(self._config.get("certs.issuer_valid_days")) * DAY_MS
        key, cert = _make_issuer(self._root, now_ms, until)
        key_id, public = bytes(cert.key_id), bytes(cert.public_key)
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


# ---------------------------------------------------------------------- offline workflow (phase 9 task 4)
def _read_public(path: Path) -> bytes:
    try:
        raw = bytes.fromhex(path.read_text().strip().removeprefix("0x"))
    except ValueError as exc:
        raise KeyManagerError(f"{path} is not hex") from exc
    if len(raw) != 33 or raw[0] not in (2, 3):
        raise KeyManagerError(f"{path} must hold a compressed P-256 public key (33 bytes in hex)")
    ec.EllipticCurvePublicKey.from_encoded_point(ec.SECP256R1(), raw)  # raises on a point that is not on the curve
    return raw


def _make_issuer(root: ec.EllipticCurvePrivateKey, valid_from_ms: int, valid_until_ms: int) -> tuple[ec.EllipticCurvePrivateKey, IssuerCertificate]:
    key = ec.generate_private_key(ec.SECP256R1())
    public = _public_bytes(key)
    key_id = bytes(sha256(public))
    body = crypto.IssuerCertificateBody(
        key_id=Hash32(key_id), public_key=PublicKeyBytes(public), valid_from_ms=valid_from_ms, valid_until_ms=valid_until_ms)
    signature = crypto.sign(root, "issuer-cert", body.encode_bytes())
    cert = IssuerCertificate(
        key_id=Hash32(key_id), public_key=PublicKeyBytes(public), valid_from_ms=valid_from_ms, valid_until_ms=valid_until_ms,
        root_signature=SignatureBytes(signature))
    return key, cert


def create_root(out_dir) -> bytes:
    """Makes `root.pem` (private, mode 0600) and `root.pub` (the 33-byte public key in hex) in `out_dir`. Run on an offline
    machine. Refuses to touch an existing root key. Returns the public key."""
    out = Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)
    pem = out / "root.pem"
    if pem.exists():
        raise KeyManagerError(f"{pem} already exists; a root key is never replaced")
    key = ec.generate_private_key(ec.SECP256R1())
    _write_private(pem, key)
    pub = _public_bytes(key)
    (out / "root.pub").write_text(pub.hex() + "\n")
    return pub


def issue_issuer(root_dir, out_dir, valid_days: int, now_ms: int) -> bytes:
    """Makes an issuer key and its certificate (signed by the root in `root_dir/root.pem`) in `out_dir` as
    `issuer-<id>.pem` and `issuer-<id>.cert`, ready to copy into `<data_dir>/keys/` on the server. Returns the key id."""
    root_pem = Path(root_dir) / "root.pem"
    if not root_pem.exists():
        raise KeyManagerError(f"no root key: {root_pem} does not exist (run `keys create-root` first)")
    if valid_days < 1:
        raise KeyManagerError("--valid-days must be at least 1")
    key, cert = _make_issuer(_load_private(root_pem), now_ms, now_ms + valid_days * DAY_MS)
    out = Path(out_dir)
    out.mkdir(parents=True, exist_ok=True)
    name = f"issuer-{bytes(cert.key_id).hex()[:16]}"
    _write_private(out / f"{name}.pem", key)
    (out / f"{name}.cert").write_bytes(cert.encode_bytes())
    return bytes(cert.key_id)


def keys_cli(argv: list[str], now_ms: int | None = None) -> int:
    """`bitmesh-central keys create-root --out <dir>` and `keys issue --root <dir> [--out <dir>] [--valid-days N]`.
    Returns the exit code: 0 done, 1 refused, 2 bad usage."""
    import time

    parser = argparse.ArgumentParser(prog="bitmesh-central keys")
    sub = parser.add_subparsers(dest="command", required=True)
    c = sub.add_parser("create-root", help="make the root key pair (offline machine)")
    c.add_argument("--out", required=True)
    i = sub.add_parser("issue", help="make an issuer key and certificate signed by the root")
    i.add_argument("--root", required=True, help="the folder holding root.pem")
    i.add_argument("--out", default="issued", help="where to write the issuer files (default ./issued)")
    i.add_argument("--valid-days", type=int, default=None, help="default: certs.issuer_valid_days from the configuration")
    try:
        args = parser.parse_args(argv)
    except SystemExit:
        return 2
    now = int(time.time() * 1000) if now_ms is None else now_ms
    try:
        if args.command == "create-root":
            pub = create_root(args.out)
            print(f"root key written to {args.out}/root.pem (keep it offline)\nroot public key (BITMESH_CENTRAL_ROOT_PUB): {pub.hex()}")
        else:
            days = args.valid_days
            if days is None:
                from bitmesh_contracts.config import load_config

                config_dir = Path(os.environ.get("BITMESH_CONFIG_DIR", Path(__file__).resolve().parents[2] / "config"))
                days = int(load_config(config_dir, Mode.PRODUCTION, None).get("certs.issuer_valid_days"))
            key_id = issue_issuer(args.root, args.out, days, now)
            print(f"issuer {key_id.hex()[:16]} valid for {days} days written to {args.out}; copy the issuer-*.pem and issuer-*.cert files into <data_dir>/keys/ on the server")
    except KeyManagerError as exc:
        print(f"bitmesh-central keys: {exc}", file=sys.stderr)
        return 1
    return 0

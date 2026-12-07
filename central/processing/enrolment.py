"""Enrolment of devices (master 8.5, 11.2) [P-19, P-28, P-37].

A device asks `GET /enrol/challenge`, has its key attest the challenge, and sends an `EnrolRequest`. Challenges are
random 32 bytes, single use and valid for 5 minutes (master 11.2). They live in memory (master 10.2 has no table for
them), so a restart of the central server invalidates open challenges and the device simply asks again.
"""
from __future__ import annotations

import secrets
import threading

from bitmesh_contracts.codes import ErrorCode
from bitmesh_contracts.config import Config, Mode
from bitmesh_contracts.crypto import is_valid_public_key
from bitmesh_contracts.ids import address_from_key
from bitmesh_contracts.messages import EnrolRequest, EnrolResponse
from bitmesh_contracts.types import PublicKeyBytes

from central.records.keys import KeyManager
from central.records.repo import Records

from . import certificates
from .attestation import DEFAULT_ROOTS, AttestationVerifier
from .errors import CentralError, Malformed, NotTestbench, Unauthorised

CHALLENGE_TTL_MS = 300_000  # 5 minutes, master 11.2


class EnrolmentService:
    def __init__(self, keys: KeyManager, records: Records, config: Config, mode: Mode,
                 attestation: AttestationVerifier | None = None) -> None:
        self._keys, self._records, self._config, self._mode = keys, records, config, mode
        # hardware attestation (phase 9): by default the roots pinned in `attestation_roots/` and no revocation list
        self.attestation = attestation if attestation is not None else AttestationVerifier.from_files(DEFAULT_ROOTS, None)
        self._challenges: dict[bytes, int] = {}  # challenge -> expires_ms
        self._lock = threading.Lock()

    def issue_challenge(self, now_ms: int) -> tuple[bytes, int]:
        challenge = secrets.token_bytes(32)
        expires = now_ms + CHALLENGE_TTL_MS
        with self._lock:
            self._challenges = {c: e for c, e in self._challenges.items() if e >= now_ms}
            self._challenges[challenge] = expires
        return challenge, expires

    def pending_challenges(self) -> int:
        with self._lock:
            return len(self._challenges)

    def _consume(self, challenge: bytes, now_ms: int) -> bool:
        with self._lock:
            expires = self._challenges.pop(bytes(challenge), None)
        return expires is not None and now_ms <= expires

    def enrol(self, conn, req: EnrolRequest, now_ms: int) -> EnrolResponse:
        if not self._consume(bytes(req.challenge), now_ms):
            raise Unauthorised("bad_challenge: unknown, used or expired")
        attestation = int(req.attestation)
        if attestation not in (0, 1, 2):
            raise Malformed("attestation must be 0, 1 or 2")
        signing, encryption = bytes(req.signing_key), bytes(req.encryption_key)
        if not is_valid_public_key(signing) or not is_valid_public_key(encryption):
            raise Malformed("invalid public key")
        if attestation == 0:
            if self._mode is not Mode.TESTBENCH:
                raise NotTestbench("simulated attestation is accepted only in testbench mode")
        else:
            # production and testbench alike verify real evidence; the level recorded is the one the chains prove
            attestation = self.attestation.verify(req, bytes(req.challenge), now_ms).level
        address = bytes(address_from_key(PublicKeyBytes(signing)))
        known = self._records.get_device(conn, address)
        if known is not None and known.revoked:
            raise Unauthorised("revoked device")
        device, issuer = certificates.issue_device_cert(self._keys, self._config, signing, encryption, attestation, now_ms)
        self._records.ensure_account(conn, address)
        self._records.upsert_device(conn, address, signing, encryption, attestation, int(device.issued_ms), int(device.expires_ms))
        balance, _ = certificates.issue_balance_cert(self._keys, self._records, conn, address, now_ms)
        self._records.insert_audit(conn, None, "enrolled", now_ms, address,
                                   {"attestation": attestation, "re_enrolled": known is not None})
        return EnrolResponse(device_cert=device, issuer_cert=issuer, balance_cert=balance)

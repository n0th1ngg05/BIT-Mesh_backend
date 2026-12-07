"""Phase 3, task 3: enrolment (master 8.5, 11.2) [P-19, P-28, P-37]."""
from pathlib import Path

import pytest
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import ec

from bitmesh_contracts import crypto
from bitmesh_contracts.codes import ErrorCode
from bitmesh_contracts.config import Mode, load_config
from bitmesh_contracts.messages import EnrolRequest
from bitmesh_contracts.types import from_json
from central.processing.enrolment import CHALLENGE_TTL_MS, EnrolmentService
from central.processing.attestation import AttestationVerifier
from central.processing.errors import CentralError
from central.records.keys import KeyManager
from central.records.repo import Records

CONFIG_DIR = Path(__file__).resolve().parents[2] / "config"
NOW = 1_800_000_000_000


def pub(key) -> bytes:
    return key.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.CompressedPoint)


class Device:
    def __init__(self):
        self.signing = pub(ec.generate_private_key(ec.SECP256R1()))
        self.encryption = pub(ec.generate_private_key(ec.SECP256R1()))

    def request(self, challenge: bytes, attestation: int = 0, signing=None, encryption=None) -> EnrolRequest:
        return from_json(EnrolRequest, {
            "challenge": "0x" + challenge.hex(), "signing_key": "0x" + (signing or self.signing).hex(),
            "encryption_key": "0x" + (encryption or self.encryption).hex(), "attestation": attestation, "evidence": "0x"})


@pytest.fixture
def service(tmp_path, db):
    def make(mode=Mode.TESTBENCH, verifier=None):
        config = load_config(CONFIG_DIR, mode, None)
        root = tmp_path / "keys"
        if mode is Mode.PRODUCTION and not (root / "root.pem").exists():
            root.mkdir(exist_ok=True)
            key = ec.generate_private_key(ec.SECP256R1())
            (root / "root.pem").write_bytes(key.private_bytes(
                serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
        km = KeyManager(tmp_path, Records(), mode, config, db)
        return EnrolmentService(km, Records(), config, mode, attestation=verifier), km
    return make


def test_testbench_enrolment_returns_verifiable_certificates_and_a_zero_account(service, db):
    svc, km = service()
    dev = Device()
    challenge, expires = svc.issue_challenge(NOW)
    assert len(challenge) == 32 and expires == NOW + CHALLENGE_TTL_MS == NOW + 300_000
    with db.begin() as conn:
        resp = svc.enrol(conn, dev.request(challenge), NOW + 1000)
    root = km.root_public()
    crypto.verify_device(root, resp.issuer_cert, resp.device_cert, [], NOW + 1000)
    crypto.verify_balance(root, resp.issuer_cert, resp.balance_cert, resp.device_cert)
    assert (int(resp.balance_cert.balance), int(resp.balance_cert.last_nonce), bool(resp.balance_cert.in_pool)) == (0, 0, False)
    address = bytes(resp.device_cert.address)
    with db.begin() as conn:
        rec = Records()
        acct = rec.get_account(conn, address)
        assert (acct.balance, acct.last_nonce, acct.pool_locked_pool_id) == (0, 0, None)
        d = rec.get_device(conn, address)
        assert (d.signing_key, d.encryption_key, d.attestation, d.revoked) == (dev.signing, dev.encryption, 0, False)
        assert [a.kind for a in rec.list_audit(conn, 5)] == ["enrolled"]


def test_a_challenge_can_be_used_only_once(service, db):
    svc, _ = service()
    challenge, _ = svc.issue_challenge(NOW)
    with db.begin() as conn:
        svc.enrol(conn, Device().request(challenge), NOW + 1)
    with db.begin() as conn:
        with pytest.raises(CentralError) as exc:
            svc.enrol(conn, Device().request(challenge), NOW + 2)
    assert exc.value.code == ErrorCode.UNAUTHORISED and "challenge" in exc.value.detail


def test_an_expired_or_unknown_challenge_is_rejected_and_the_edge_is_inclusive(service, db):
    svc, _ = service()
    challenge, expires = svc.issue_challenge(NOW)
    with db.begin() as conn:
        with pytest.raises(CentralError):
            svc.enrol(conn, Device().request(challenge), expires + 1)
    with db.begin() as conn:
        with pytest.raises(CentralError):
            svc.enrol(conn, Device().request(b"\x00" * 32), NOW)
    fresh, expires = svc.issue_challenge(NOW)
    with db.begin() as conn:
        svc.enrol(conn, Device().request(fresh), expires)  # still valid at the last millisecond


def test_challenges_are_random_and_expired_ones_are_forgotten(service):
    svc, _ = service()
    seen = {svc.issue_challenge(NOW)[0] for _ in range(50)}
    assert len(seen) == 50
    svc.issue_challenge(NOW + 10 * CHALLENGE_TTL_MS)
    assert svc.pending_challenges() == 1


def test_production_refuses_a_simulated_attestation(service, db):
    svc, _ = service(Mode.PRODUCTION)
    challenge, _ = svc.issue_challenge(NOW)
    with db.begin() as conn:
        with pytest.raises(CentralError) as exc:
            svc.enrol(conn, Device().request(challenge, attestation=0), NOW + 1)
    assert exc.value.code == ErrorCode.NOT_TESTBENCH
    with db.begin() as conn:
        assert Records().list_audit(conn, 5) == []


def _hardware_request(chain_root, challenge, level):
    """A request with real-looking evidence: two synthetic chains for fresh device keys (phase 9)."""
    import attestation_chains as ac
    from bitmesh_contracts.messages import AttestationEvidence
    from bitmesh_contracts.types import ByteList, List

    sign = ac.make_chain(chain_root, challenge, attestation_level=level, tee=ac.authorization_list(purposes=(ac.PURPOSE_SIGN,)))
    enc = ac.make_chain(chain_root, challenge, attestation_level=level, tee=ac.authorization_list(purposes=(ac.PURPOSE_AGREE,)))
    ev = AttestationEvidence(sign_chain=List[ByteList[4096], 8](*[ByteList[4096](d) for d in sign.der]),
                             enc_chain=List[ByteList[4096], 8](*[ByteList[4096](d) for d in enc.der]))
    return from_json(EnrolRequest, {
        "challenge": "0x" + challenge.hex(), "signing_key": "0x" + ac.compressed(sign.leaf_key.public_key()).hex(),
        "encryption_key": "0x" + ac.compressed(enc.leaf_key.public_key()).hex(), "attestation": level,
        "evidence": "0x" + ev.encode_bytes().hex()})


@pytest.mark.parametrize("mode", [Mode.TESTBENCH, Mode.PRODUCTION])
@pytest.mark.parametrize("level", [1, 2])
def test_hardware_attestation_with_valid_evidence_enrols_and_records_the_verified_level(service, db, mode, level):
    import time

    import attestation_chains as ac
    from cryptography.hazmat.primitives.serialization import Encoding

    root = ac.make_root()
    verifier = AttestationVerifier([root[1].public_bytes(Encoding.DER)], set())
    svc, _ = service(mode, verifier)
    now = int(time.time() * 1000)
    challenge, _ = svc.issue_challenge(now)
    req = _hardware_request(root, challenge, level)
    with db.begin() as conn:
        resp = svc.enrol(conn, req, now + 1)
    assert int(resp.device_cert.attestation) == level
    with db.begin() as conn:
        assert Records().get_device(conn, bytes(resp.device_cert.address)).attestation == level


@pytest.mark.parametrize("mode", [Mode.TESTBENCH, Mode.PRODUCTION])
def test_hardware_attestation_without_pinned_roots_or_with_a_foreign_root_is_refused_and_leaves_no_account(service, db, mode):
    import time

    import attestation_chains as ac
    from cryptography.hazmat.primitives.serialization import Encoding

    now = int(time.time() * 1000)
    for verifier in (AttestationVerifier([], set()), AttestationVerifier([ac.make_root("Other")[1].public_bytes(Encoding.DER)], set())):
        svc, _ = service(mode, verifier)
        challenge, _ = svc.issue_challenge(now)
        req = _hardware_request(ac.make_root(), challenge, 1)
        with db.begin() as conn:
            with pytest.raises(CentralError) as exc:
                svc.enrol(conn, req, now + 1)
        assert exc.value.code == ErrorCode.UNAUTHORISED and "attestation_failed" in exc.value.detail
        with db.begin() as conn:
            assert Records().list_audit(conn, 5) == []


@pytest.mark.parametrize("attestation", [1, 2])
def test_hardware_attestation_without_evidence_is_malformed(service, db, attestation):
    svc, _ = service(Mode.PRODUCTION, AttestationVerifier([], set()))
    challenge, _ = svc.issue_challenge(NOW)
    with db.begin() as conn:
        with pytest.raises(CentralError) as exc:
            svc.enrol(conn, Device().request(challenge, attestation=attestation), NOW + 1)
    assert exc.value.code == ErrorCode.MALFORMED


def test_re_enrolling_returns_fresh_certificates_for_the_same_account(service, db):
    svc, km = service()
    dev = Device()
    rec = Records()
    c1, _ = svc.issue_challenge(NOW)
    with db.begin() as conn:
        first = svc.enrol(conn, dev.request(c1), NOW + 1)
        acct = rec.get_account(conn, bytes(first.device_cert.address))
        from central.records.repo import Account
        rec.upsert_account(conn, Account(acct.address, 777, 4, None))
    c2, _ = svc.issue_challenge(NOW + 1000)
    with db.begin() as conn:
        second = svc.enrol(conn, dev.request(c2), NOW + 2000)
        assert rec.get_account(conn, acct.address).balance == 777, "re-enrolling must not reset the account"
    assert bytes(second.device_cert.address) == bytes(first.device_cert.address)
    assert int(second.device_cert.issued_ms) == NOW + 2000
    assert (int(second.balance_cert.balance), int(second.balance_cert.last_nonce)) == (777, 4)
    crypto.verify_device(km.root_public(), second.issuer_cert, second.device_cert, [], NOW + 2000)


def test_a_revoked_device_cannot_enrol_again(service, db):
    svc, _ = service()
    dev = Device()
    c1, _ = svc.issue_challenge(NOW)
    with db.begin() as conn:
        resp = svc.enrol(conn, dev.request(c1), NOW + 1)
        Records().revoke_device(conn, bytes(resp.device_cert.address))
    c2, _ = svc.issue_challenge(NOW + 5)
    with db.begin() as conn:
        with pytest.raises(CentralError) as exc:
            svc.enrol(conn, dev.request(c2), NOW + 6)
    assert exc.value.code == ErrorCode.UNAUTHORISED and "revoked" in exc.value.detail


def test_malformed_requests_are_refused(service, db):
    svc, _ = service()
    dev = Device()
    bad_tag = bytes([5]) + dev.signing[1:]
    for request_kwargs in ({"signing": bad_tag}, {"encryption": bad_tag}, {"attestation": 3}):
        challenge, _ = svc.issue_challenge(NOW)
        with db.begin() as conn:
            with pytest.raises(CentralError) as exc:
                svc.enrol(conn, dev.request(challenge, **request_kwargs), NOW + 1)
        assert exc.value.code == ErrorCode.MALFORMED, request_kwargs

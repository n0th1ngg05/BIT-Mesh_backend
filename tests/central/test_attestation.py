"""Phase 9, task 2: Android Key Attestation verification (blueprint 09-attestation.md). Chains are synthetic [OPEN-105]."""
import json
import time

import pytest
from cryptography.hazmat.primitives.serialization import Encoding

from bitmesh_contracts.messages import AttestationEvidence, EnrolRequest
from bitmesh_contracts.types import ByteList, Hash32, List, PublicKeyBytes

from central.processing.attestation import AttestationResult, AttestationVerifier, load_roots
from central.processing.errors import Malformed, Unauthorised

import attestation_chains as ac

NOW = int(time.time() * 1000)
CHALLENGE = bytes(range(32))


def evidence(sign: ac.Chain, enc: ac.Chain) -> bytes:
    ev = AttestationEvidence(
        sign_chain=List[ByteList[4096], 8](*[ByteList[4096](d) for d in sign.der]),
        enc_chain=List[ByteList[4096], 8](*[ByteList[4096](d) for d in enc.der]),
    )
    return ev.encode_bytes()


def request(sign: ac.Chain, enc: ac.Chain, attestation=1, challenge=CHALLENGE, raw=None, signing=None, encryption=None) -> EnrolRequest:
    return EnrolRequest(
        challenge=Hash32(challenge),
        signing_key=PublicKeyBytes(signing or ac.compressed(sign.leaf_key.public_key())),
        encryption_key=PublicKeyBytes(encryption or ac.compressed(enc.leaf_key.public_key())),
        attestation=attestation,
        evidence=ByteList[16384](evidence(sign, enc) if raw is None else raw),
    )


def pair(root, challenge=CHALLENGE, sign_kw=None, enc_kw=None, level=ac.TEE):
    skw = {"attestation_level": level, "tee": ac.authorization_list(purposes=(ac.PURPOSE_SIGN,)), **(sign_kw or {})}
    ekw = {"attestation_level": level, "tee": ac.authorization_list(purposes=(ac.PURPOSE_AGREE,)), **(enc_kw or {})}
    return ac.make_chain(root, challenge, **skw), ac.make_chain(root, challenge, **ekw)


@pytest.fixture
def root():
    return ac.make_root()


def verifier(root, revoked=()):
    return AttestationVerifier(roots=[root[1].public_bytes(Encoding.DER)], revoked=set(revoked))


def verify(v, req, challenge=CHALLENGE):
    return v.verify(req, challenge, NOW)


def test_a_valid_tee_chain_gives_level_1(root):
    sign, enc = pair(root)
    assert verify(verifier(root), request(sign, enc, attestation=1)) == AttestationResult(level=1)


def test_a_valid_strongbox_chain_gives_level_2(root):
    sign, enc = pair(root, level=ac.STRONGBOX)
    assert verify(verifier(root), request(sign, enc, attestation=2)).level == 2


def test_the_lower_of_the_two_chains_counts_and_must_match_the_claim(root):
    sign = ac.make_chain(root, CHALLENGE, attestation_level=ac.STRONGBOX, tee=ac.authorization_list(purposes=(ac.PURPOSE_SIGN,)))
    enc = ac.make_chain(root, CHALLENGE, attestation_level=ac.TEE, tee=ac.authorization_list(purposes=(ac.PURPOSE_AGREE,)))
    assert verify(verifier(root), request(sign, enc, attestation=1)).level == 1
    with pytest.raises(Unauthorised, match="claims"):
        verify(verifier(root), request(sign, enc, attestation=2))


def test_a_chain_from_a_root_that_is_not_pinned_is_refused(root):
    sign, enc = pair(ac.make_root("Other Root"))
    with pytest.raises(Unauthorised, match="root"):
        verify(verifier(root), request(sign, enc))


def test_a_chain_with_the_pinned_root_left_out_is_accepted_when_the_last_certificate_is_issued_by_it(root):
    sign, enc = pair(root, sign_kw={"drop_root": True}, enc_kw={"drop_root": True})
    assert verify(verifier(root), request(sign, enc)).level == 1


def test_no_pinned_roots_means_every_chain_is_refused(root):
    sign, enc = pair(root)
    with pytest.raises(Unauthorised, match="no pinned"):
        verify(AttestationVerifier(roots=[], revoked=set()), request(sign, enc))


def test_a_challenge_other_than_the_issued_one_is_refused(root):
    sign, enc = pair(root, challenge=bytes(32))
    with pytest.raises(Unauthorised, match="challenge"):
        verify(verifier(root), request(sign, enc))


def test_a_software_security_level_is_refused(root):
    sign, enc = pair(root, level=ac.SOFTWARE)
    with pytest.raises(Unauthorised, match="software"):
        verify(verifier(root), request(sign, enc))
    sign, enc = pair(root, sign_kw={"keymaster_level": ac.SOFTWARE})
    with pytest.raises(Unauthorised, match="software"):
        verify(verifier(root), request(sign, enc))


def test_a_leaf_key_that_is_not_the_requests_key_is_refused(root):
    sign, enc = pair(root)
    other = ac.compressed(ac.ec.generate_private_key(ac.ec.SECP256R1()).public_key())
    with pytest.raises(Unauthorised, match="signing_key"):
        verify(verifier(root), request(sign, enc, signing=other))
    with pytest.raises(Unauthorised, match="encryption_key"):
        verify(verifier(root), request(sign, enc, encryption=other))


def test_swapping_the_two_chains_is_refused_because_the_purposes_differ(root):
    sign, enc = pair(root)
    with pytest.raises(Unauthorised, match="purpose"):
        verify(verifier(root), request(enc, sign))


def test_a_key_whose_purposes_are_only_software_enforced_is_refused(root):
    sign = ac.make_chain(root, CHALLENGE, tee=ac.authorization_list(purposes=None, algorithm=None, curve=None, key_size=None),
                         software=ac.authorization_list(purposes=(ac.PURPOSE_SIGN,)))
    enc = ac.make_chain(root, CHALLENGE, tee=ac.authorization_list(purposes=(ac.PURPOSE_AGREE,)))
    with pytest.raises(Unauthorised, match="purpose"):
        verify(verifier(root), request(sign, enc))


def test_a_key_that_is_not_ec_p256_is_refused(root):
    sign, enc = pair(root, sign_kw={"tee": ac.authorization_list(purposes=(ac.PURPOSE_SIGN,), algorithm=1)})
    with pytest.raises(Unauthorised, match="algorithm"):
        verify(verifier(root), request(sign, enc))
    sign, enc = pair(root, sign_kw={"tee": ac.authorization_list(purposes=(ac.PURPOSE_SIGN,), curve=4)})
    with pytest.raises(Unauthorised, match="curve"):
        verify(verifier(root), request(sign, enc))


def test_a_revoked_certificate_is_refused(root):
    sign, enc = pair(root)
    revoked = {format(sign.certs[1].serial_number, "x")}  # the intermediate
    with pytest.raises(Unauthorised, match="revoked"):
        verify(verifier(root, revoked), request(sign, enc))
    revoked = {format(enc.certs[0].serial_number, "x")}  # the leaf
    with pytest.raises(Unauthorised, match="revoked"):
        verify(verifier(root, revoked), request(sign, enc))


def test_a_broken_signature_in_the_chain_is_refused(root):
    sign, enc = pair(root, sign_kw={"sign_leaf_with": ac.ec.generate_private_key(ac.ec.SECP256R1())})
    with pytest.raises(Unauthorised, match="signature"):
        verify(verifier(root), request(sign, enc))


def test_an_expired_or_not_yet_valid_certificate_is_refused(root):
    sign, enc = pair(root, sign_kw={"leaf_days": (-400, -1)})
    with pytest.raises(Unauthorised, match="valid"):
        verify(verifier(root), request(sign, enc))
    sign, enc = pair(root, sign_kw={"leaf_days": (2, 30)})
    with pytest.raises(Unauthorised, match="valid"):
        verify(verifier(root), request(sign, enc))


def test_malformed_evidence_is_malformed_not_a_crash(root):
    sign, enc = pair(root)
    for raw in (b"", b"\x01\x02\x03", b"\xff" * 50):
        with pytest.raises(Malformed):
            verify(verifier(root), request(sign, enc, raw=raw))
    junk = AttestationEvidence(sign_chain=List[ByteList[4096], 8](ByteList[4096](b"not a certificate"), ByteList[4096](b"nor this")), enc_chain=List[ByteList[4096], 8]())
    with pytest.raises(Malformed):
        verify(verifier(root), request(sign, enc, raw=junk.encode_bytes()))


def test_a_certificate_without_a_key_description_is_refused(root):
    sign = ac.make_chain(root, CHALLENGE, description=b"")
    enc = pair(root)[1]
    with pytest.raises(Unauthorised, match="key description|Malformed|description"):
        verify(verifier(root), request(sign, enc))


def test_a_chain_of_one_certificate_is_refused(root):
    sign, enc = pair(root, sign_kw={"intermediates": 0, "drop_root": True})
    with pytest.raises(Unauthorised, match="chain"):
        verify(verifier(root), request(sign, enc))


def test_roots_and_the_revocation_list_load_from_files(root, tmp_path):
    (tmp_path / "roots").mkdir()
    (tmp_path / "roots" / "a.pem").write_bytes(root[1].public_bytes(Encoding.PEM))
    (tmp_path / "roots" / "README.md").write_text("ignored")
    assert len(load_roots(tmp_path / "roots")) == 1
    assert load_roots(tmp_path / "missing") == []
    sign, enc = pair(root)
    status = tmp_path / "status.json"
    status.write_text(json.dumps({"entries": {format(sign.certs[0].serial_number, "x"): {"status": "REVOKED", "reason": "KEY_COMPROMISE"}}}))
    v = AttestationVerifier.from_files(tmp_path / "roots", status)
    with pytest.raises(Unauthorised, match="revoked"):
        verify(v, request(sign, enc))
    assert v.revocation_age_s(NOW + 5_000) is not None and v.revocation_age_s(NOW + 5_000) >= 0
    assert AttestationVerifier.from_files(tmp_path / "roots", None).revocation_age_s(NOW) is None


def test_the_roots_override_is_for_testbench_only():
    from bitmesh_contracts.config import Mode
    from central.app import attestation_from_env

    assert attestation_from_env({}, Mode.PRODUCTION).root_count() == 0  # nothing is shipped: the operator pins the roots
    with pytest.raises(ValueError, match="BITMESH_ATTESTATION_ROOTS"):
        attestation_from_env({"BITMESH_ATTESTATION_ROOTS": "/tmp/x"}, Mode.PRODUCTION)
    assert attestation_from_env({"BITMESH_ATTESTATION_ROOTS": "/tmp/does-not-exist"}, Mode.TESTBENCH).root_count() == 0

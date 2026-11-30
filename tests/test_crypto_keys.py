"""`is_valid_public_key` agrees with the Rust rule (compressed SEC1, tag 2 or 3, point on the curve)."""
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import ec

from bitmesh_contracts import crypto


def _pub():
    k = ec.generate_private_key(ec.SECP256R1())
    return k.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.CompressedPoint)


def test_valid_keys_pass():
    for _ in range(5):
        assert crypto.is_valid_public_key(_pub())


def test_wrong_tag_length_and_off_curve_points_fail():
    good = _pub()
    assert not crypto.is_valid_public_key(bytes([5]) + good[1:])
    assert not crypto.is_valid_public_key(bytes([0]) + good[1:])
    assert not crypto.is_valid_public_key(good[:32])
    assert not crypto.is_valid_public_key(good + b"\x00")
    # find an x that is not on the curve
    for x in range(1, 50):
        candidate = bytes([2]) + x.to_bytes(32, "big")
        if not crypto.is_valid_public_key(candidate):
            return
    raise AssertionError("expected some x with no point on the curve")

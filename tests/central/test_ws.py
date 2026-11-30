"""Phase 3, task 4: HTTP and WebSocket server (master 11.2)."""
from pathlib import Path

import pytest
from cryptography.hazmat.primitives import serialization
from cryptography.hazmat.primitives.asymmetric import ec
from starlette.testclient import TestClient
from starlette.websockets import WebSocketDisconnect

from bitmesh_contracts import crypto
from bitmesh_contracts.codes import ErrorCode, MsgType
from bitmesh_contracts.config import Mode, load_config
from bitmesh_contracts.envelope import Envelope, EnvelopeUnsigned, decode_frame, encode_frame
from bitmesh_contracts.ids import address_from_key
from bitmesh_contracts.messages import BalanceCertRequest, EnrolRequest, EnrolResponse, ErrorMsg
from bitmesh_contracts.types import ByteList, from_json
from central.app import create_app
from central.records.keys import KeyManager
from central.records.repo import Records

CONFIG_DIR = Path(__file__).resolve().parents[2] / "config"
NOW = 1_800_000_000_000


def pub(key) -> bytes:
    return key.public_key().public_bytes(serialization.Encoding.X962, serialization.PublicFormat.CompressedPoint)


class Device:
    def __init__(self):
        self.key = ec.generate_private_key(ec.SECP256R1())
        self.enc = ec.generate_private_key(ec.SECP256R1())
        self.signing = pub(self.key)
        self.address = bytes(address_from_key(self.signing))

    def frame(self, msg_type: MsgType, message, sent_ms=NOW, key=None, sender=None) -> bytes:
        unsigned = EnvelopeUnsigned(
            msg_type=int(msg_type), version=1, sender=sender or self.address, sent_ms=sent_ms,
            payload=ByteList[1048576](message.encode_bytes()))
        sig = crypto.sign(key or self.key, "envelope", unsigned.encode_bytes())
        return encode_frame(Envelope(msg_type=unsigned.msg_type, version=1, sender=unsigned.sender, sent_ms=sent_ms,
                                     payload=unsigned.payload, signature=sig))

    def enrol_request(self, challenge_hex: str, attestation: int = 0) -> EnrolRequest:
        return from_json(EnrolRequest, {"challenge": challenge_hex, "signing_key": "0x" + self.signing.hex(),
                                        "encryption_key": "0x" + pub(self.enc).hex(), "attestation": attestation, "evidence": "0x"})


def make_client(tmp_path, db, mode=Mode.TESTBENCH, token="t"):
    config = load_config(CONFIG_DIR, mode, None)
    if mode is Mode.PRODUCTION:
        (tmp_path / "keys").mkdir(parents=True, exist_ok=True)
        (tmp_path / "keys" / "root.pem").write_bytes(ec.generate_private_key(ec.SECP256R1()).private_bytes(
            serialization.Encoding.PEM, serialization.PrivateFormat.PKCS8, serialization.NoEncryption()))
    rec = Records()
    keys = KeyManager(tmp_path, rec, mode, config, db)
    app = create_app(config, mode, rec, keys, db, admin_token=token, clock=lambda: NOW)
    return TestClient(app), keys, rec


def read(ws):
    env = decode_frame(ws.receive_bytes())
    return MsgType(int(env.msg_type)), env


def expect_error(ws, code: ErrorCode):
    msg_type, env = read(ws)
    assert msg_type is MsgType.ErrorMsg
    err = ErrorMsg.decode_bytes(bytes(env.payload))
    assert int(err.code) == int(code), bytes(err.detail)
    return err


def enrol(client, ws, dev: Device) -> EnrolResponse:
    challenge = client.get("/enrol/challenge").json()["challenge"]
    ws.send_bytes(dev.frame(MsgType.EnrolRequest, dev.enrol_request(challenge)))
    msg_type, env = read(ws)
    assert msg_type is MsgType.EnrolResponse
    return EnrolResponse.decode_bytes(bytes(env.payload))


def test_health(tmp_path, db):
    client, _, _ = make_client(tmp_path, db)
    assert client.get("/health").json() == {"ok": True, "time_ms": NOW}


def test_root_key_is_testbench_only(tmp_path, db):
    client, keys, _ = make_client(tmp_path, db)
    assert client.get("/root-key").json() == {"root_key": "0x" + keys.root_public().hex()}
    prod, _, _ = make_client(tmp_path / "prod", db, Mode.PRODUCTION)
    r = prod.get("/root-key")
    assert r.status_code == 403 and r.json()["code"] == int(ErrorCode.NOT_TESTBENCH)


def test_challenge_endpoint_shape(tmp_path, db):
    client, _, _ = make_client(tmp_path, db)
    body = client.get("/enrol/challenge").json()
    assert body["challenge"].startswith("0x") and len(body["challenge"]) == 66 and body["expires_ms"] == NOW + 300_000
    assert client.get("/enrol/challenge").json()["challenge"] != body["challenge"]


def test_a_garbage_frame_gets_an_error_and_the_connection_stays_open(tmp_path, db):
    client, _, _ = make_client(tmp_path, db)
    with client.websocket_connect("/ws") as ws:
        ws.send_bytes(b"not a snappy frame at all")
        expect_error(ws, ErrorCode.MALFORMED)
        dev = Device()
        resp = enrol(client, ws, dev)  # still usable
        assert bytes(resp.device_cert.address) == dev.address


def test_text_frames_are_refused(tmp_path, db):
    client, _, _ = make_client(tmp_path, db)
    with client.websocket_connect("/ws") as ws:
        ws.send_text("hello")
        with pytest.raises(WebSocketDisconnect) as exc:
            ws.receive_bytes()
    assert exc.value.code == 1003


def test_enrolment_over_the_websocket_end_to_end(tmp_path, db):
    client, keys, rec = make_client(tmp_path, db)
    dev = Device()
    with client.websocket_connect("/ws") as ws:
        ws.send_bytes(dev.frame(MsgType.EnrolRequest, dev.enrol_request(client.get("/enrol/challenge").json()["challenge"])))
        msg_type, env = read(ws)
        assert msg_type is MsgType.EnrolResponse
        resp = EnrolResponse.decode_bytes(bytes(env.payload))
        # the reply is signed by the issuer whose certificate chains to the root key
        crypto.verify_device(keys.root_public(), resp.issuer_cert, resp.device_cert, [], NOW)
        assert bytes(env.sender) == bytes(address_from_key(bytes(resp.issuer_cert.public_key)))
        assert crypto.verify(bytes(resp.issuer_cert.public_key), "envelope",
                             __import__("bitmesh_contracts").envelope.unsigned(env).encode_bytes(), bytes(env.signature))
    with db.begin() as conn:
        assert rec.get_device(conn, dev.address) is not None


def test_an_enrol_request_signed_by_another_key_closes_the_connection(tmp_path, db):
    client, _, _ = make_client(tmp_path, db)
    dev, thief = Device(), Device()
    challenge = client.get("/enrol/challenge").json()["challenge"]
    with client.websocket_connect("/ws") as ws:
        ws.send_bytes(dev.frame(MsgType.EnrolRequest, dev.enrol_request(challenge), key=thief.key))
        expect_error(ws, ErrorCode.UNAUTHORISED)
        with pytest.raises(WebSocketDisconnect) as exc:
            ws.receive_bytes()
    assert exc.value.code == 4002
    with db.begin() as conn:
        assert Records().get_device(conn, dev.address) is None


def test_a_sender_address_that_does_not_match_the_key_is_refused(tmp_path, db):
    client, _, _ = make_client(tmp_path, db)
    dev = Device()
    challenge = client.get("/enrol/challenge").json()["challenge"]
    with client.websocket_connect("/ws") as ws:
        ws.send_bytes(dev.frame(MsgType.EnrolRequest, dev.enrol_request(challenge), sender=b"\x01" * 20))
        expect_error(ws, ErrorCode.UNAUTHORISED)


def test_an_unknown_device_is_refused_and_disconnected(tmp_path, db):
    client, _, _ = make_client(tmp_path, db)
    dev = Device()
    with client.websocket_connect("/ws") as ws:
        ws.send_bytes(dev.frame(MsgType.BalanceCertRequest, BalanceCertRequest(address=dev.address)))
        expect_error(ws, ErrorCode.UNAUTHORISED)
        with pytest.raises(WebSocketDisconnect) as exc:
            ws.receive_bytes()
    assert exc.value.code == 4002


def test_a_valid_envelope_from_a_revoked_device_closes_the_connection(tmp_path, db):
    client, _, rec = make_client(tmp_path, db)
    dev = Device()
    with client.websocket_connect("/ws") as ws:
        enrol(client, ws, dev)
        with db.begin() as conn:
            rec.revoke_device(conn, dev.address)
        ws.send_bytes(dev.frame(MsgType.BalanceCertRequest, BalanceCertRequest(address=dev.address)))
        expect_error(ws, ErrorCode.UNAUTHORISED)
        with pytest.raises(WebSocketDisconnect) as exc:
            ws.receive_bytes()
    assert exc.value.code == 4002


def test_an_expired_device_certificate_is_refused(tmp_path, db):
    client, keys, _ = make_client(tmp_path, db)
    dev = Device()
    with client.websocket_connect("/ws") as ws:
        enrol(client, ws, dev)
    late = NOW + 366 * 86_400_000
    config = load_config(CONFIG_DIR, Mode.TESTBENCH, None)
    app2 = create_app(config, Mode.TESTBENCH, Records(), keys, db, clock=lambda: late)
    with TestClient(app2).websocket_connect("/ws") as ws:
        ws.send_bytes(dev.frame(MsgType.BalanceCertRequest, BalanceCertRequest(address=dev.address), sent_ms=late))
        expect_error(ws, ErrorCode.UNAUTHORISED)


def test_a_known_type_without_a_handler_gets_a_malformed_error(tmp_path, db):
    # ConsensusRequest is a pool message: the central server has no handler for it
    client, _, _ = make_client(tmp_path, db)
    dev = Device()
    with client.websocket_connect("/ws") as ws:
        enrol(client, ws, dev)
        from bitmesh_contracts.messages import ConsensusRequest
        ws.send_bytes(dev.frame(MsgType.ConsensusRequest, ConsensusRequest(tx_id=b"\x00" * 32, sender=dev.address)))
        expect_error(ws, ErrorCode.MALFORMED)


def test_a_sent_ms_far_from_the_server_clock_is_rejected(tmp_path, db):
    client, _, _ = make_client(tmp_path, db)
    dev = Device()
    challenge = client.get("/enrol/challenge").json()["challenge"]
    with client.websocket_connect("/ws") as ws:
        ws.send_bytes(dev.frame(MsgType.EnrolRequest, dev.enrol_request(challenge), sent_ms=NOW - 30_001))
        expect_error(ws, ErrorCode.MALFORMED)
        ws.send_bytes(dev.frame(MsgType.EnrolRequest, dev.enrol_request(challenge), sent_ms=NOW - 30_000))
        assert read(ws)[0] is MsgType.EnrolResponse  # exactly clock.max_offset_ms is still fine


def test_production_refuses_a_simulated_attestation_over_the_websocket(tmp_path, db):
    client, _, _ = make_client(tmp_path, db, Mode.PRODUCTION)
    dev = Device()
    with client.websocket_connect("/ws") as ws:
        ws.send_bytes(dev.frame(MsgType.EnrolRequest, dev.enrol_request(client.get("/enrol/challenge").json()["challenge"])))
        expect_error(ws, ErrorCode.NOT_TESTBENCH)


def test_balance_request_and_central_tx_over_the_websocket(tmp_path, db):
    from bitmesh_contracts.messages import BalanceCertResponse, CentralTxReceipt, CentralTxSubmit, SignedTx, TxBody
    from bitmesh_contracts.types import Hash32
    from central.records.repo import Account

    client, _, rec = make_client(tmp_path, db)
    alice, bob = Device(), Device()
    with client.websocket_connect("/ws") as ws:
        enrol(client, ws, alice)
        enrol(client, ws, bob)
        with db.begin() as conn:
            rec.upsert_account(conn, Account(alice.address, 100, 0, None))
        ws.send_bytes(alice.frame(MsgType.BalanceCertRequest, BalanceCertRequest(address=alice.address)))
        msg_type, env = read(ws)
        assert msg_type is MsgType.BalanceCertResponse
        assert int(BalanceCertResponse.decode_bytes(bytes(env.payload)).balance_cert.balance) == 100
        body = TxBody(nonce=1, timestamp_ms=NOW, sender=alice.address, receiver=bob.address, amount=30)
        tx = SignedTx(body=body, h2=Hash32(b"\x00" * 32), h3=crypto.sign(alice.key, "tx", body.encode_bytes()))
        ws.send_bytes(alice.frame(MsgType.CentralTxSubmit, CentralTxSubmit(tx=tx)))
        msg_type, env = read(ws)
        assert msg_type is MsgType.CentralTxReceipt
        receipt = CentralTxReceipt.decode_bytes(bytes(env.payload))
        assert receipt.approved and int(receipt.balance_cert.balance) == 70

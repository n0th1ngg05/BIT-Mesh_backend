"""WebSocket protocol of the central server (master 6.1, 11.2).

Binary frames only. Each frame is decoded, its envelope signature is checked against the sender's key (the
`signing_key` inside the request for `EnrolRequest`, the stored device certificate for everything else), and the
message is dispatched by type to a handler. Replies are envelopes signed with the central server's current issuer key
(the master does not name a server signing key: OPEN-048).

Failures: a frame that cannot be decoded, a `sent_ms` outside `clock.max_offset_ms`, an unknown type or a handler error
get an `ErrorMsg` and the connection stays open. A frame from an unknown, revoked or expired device, or with a wrong
signature, gets `ErrorMsg{2}` and the connection is closed with WebSocket close code 4002 (4000 + error code 2; plain
code 2 is not a legal WebSocket close code).
"""
from __future__ import annotations

import logging
from dataclasses import dataclass
from typing import Callable

import anyio
from fastapi import WebSocket
from starlette.websockets import WebSocketDisconnect

from bitmesh_contracts import crypto
from bitmesh_contracts.codes import ErrorCode, MsgType
from bitmesh_contracts.envelope import ENVELOPE_VERSION, Envelope, EnvelopeUnsigned, decode_frame, encode_frame, message_class, unsigned
from bitmesh_contracts.ids import address_from_key
from bitmesh_contracts.messages import (BalanceCertRequest, CentralTxSubmit, DeviceHistory, EnrolRequest, EnrolResponse, ErrorMsg,
                                        SyncBatch, SyncComplete)
from bitmesh_contracts.types import Address, ByteList, ContractError, PublicKeyBytes, SignatureBytes, decode

from .errors import CentralError

log = logging.getLogger("bitmesh.central.ws")
CLOSE_UNAUTHORISED = 4000 + int(ErrorCode.UNAUTHORISED)


@dataclass
class Context:
    """What a handler gets for one message. `conn` is the open database transaction of this message."""

    conn: object
    now_ms: int
    sender: bytes
    device: object | None
    services: "Services"


@dataclass
class Services:
    records: object
    keys: object
    enrolment: object
    config: object
    mode: object
    transactions: object = None
    sync: object = None


Reply = tuple[MsgType, object]
Handler = Callable[[Context, object], "Reply | None"]


def error_reply(code: ErrorCode, detail: str = "") -> Reply:
    return MsgType.ErrorMsg, ErrorMsg(code=int(code), detail=ByteList[256](detail.encode()[:256]))


def seal(services: Services, msg_type: MsgType, message, now_ms: int) -> bytes:
    """A signed frame from the central server (signed with the current issuer key)."""
    issuer, private = services.keys.current_issuer(now_ms)
    sender = address_from_key(PublicKeyBytes(bytes(issuer.public_key)))
    env = EnvelopeUnsigned(
        msg_type=int(msg_type), version=ENVELOPE_VERSION, sender=sender, sent_ms=now_ms,
        payload=ByteList[1048576](message.encode_bytes()))
    signature = crypto.sign(private, "envelope", env.encode_bytes())
    return encode_frame(Envelope(
        msg_type=env.msg_type, version=env.version, sender=env.sender, sent_ms=env.sent_ms, payload=env.payload,
        signature=SignatureBytes(signature)))


def handle_enrol(ctx: Context, request: EnrolRequest) -> Reply:
    response: EnrolResponse = ctx.services.enrolment.enrol(ctx.conn, request, ctx.now_ms)
    return MsgType.EnrolResponse, response


def handle_balance_request(ctx: Context, request: BalanceCertRequest) -> Reply:
    return MsgType.BalanceCertResponse, ctx.services.transactions.handle_balance_request(ctx.conn, ctx.sender, request, ctx.now_ms)


def handle_central_tx(ctx: Context, submit: CentralTxSubmit) -> Reply:
    return MsgType.CentralTxReceipt, ctx.services.transactions.handle_central_tx(ctx.conn, submit, ctx.now_ms)


def handle_sync_batch(ctx: Context, batch: SyncBatch) -> Reply:
    return MsgType.SyncAck, ctx.services.sync.handle_sync_batch(ctx.conn, batch, ctx.now_ms, sender=ctx.sender)


def handle_sync_complete(ctx: Context, msg: SyncComplete) -> Reply:
    ctx.services.sync.handle_sync_complete(ctx.conn, msg, ctx.now_ms, sender=ctx.sender)
    return error_reply(ErrorCode.OK)


def handle_device_history(ctx: Context, hist: DeviceHistory) -> Reply:
    ctx.services.sync.handle_device_history(ctx.conn, hist, ctx.now_ms, sender=ctx.sender)
    return error_reply(ErrorCode.OK)


def default_handlers() -> dict[MsgType, Handler]:
    return {
        MsgType.EnrolRequest: handle_enrol,
        MsgType.BalanceCertRequest: handle_balance_request,
        MsgType.CentralTxSubmit: handle_central_tx,
        MsgType.SyncBatch: handle_sync_batch,
        MsgType.SyncComplete: handle_sync_complete,
        MsgType.DeviceHistory: handle_device_history,
    }


@dataclass
class Outcome:
    frames: list[bytes]
    close: int | None = None


def process_frame(services: Services, handlers: dict[MsgType, Handler], engine, frame: bytes, now_ms: int) -> Outcome:
    """Everything for one received frame, synchronously (run it in a worker thread)."""

    def reply(code: ErrorCode, detail: str, close: int | None = None) -> Outcome:
        msg_type, message = error_reply(code, detail)
        return Outcome([seal(services, msg_type, message, now_ms)], close)

    try:
        env = decode_frame(frame)
        msg_type = MsgType(int(env.msg_type))
    except (ContractError, ValueError) as exc:
        return reply(ErrorCode.MALFORMED, f"bad frame: {exc}")
    max_offset = int(services.config.get("clock.max_offset_ms"))
    if abs(int(env.sent_ms) - now_ms) > max_offset:
        return reply(ErrorCode.MALFORMED, "sent_ms is outside clock.max_offset_ms")
    sender = bytes(env.sender)
    payload_bytes = bytes(env.payload)

    try:
        message = decode(message_class(int(msg_type)), payload_bytes)
    except ContractError as exc:
        return reply(ErrorCode.MALFORMED, str(exc))

    with engine.begin() as conn:
        device = None
        if msg_type is MsgType.EnrolRequest:
            key = bytes(message.signing_key)
            ok = bytes(address_from_key(PublicKeyBytes(key))) == sender
        else:
            device = services.records.get_device(conn, sender)
            key = None if device is None else device.signing_key
            ok = device is not None and not device.revoked and now_ms <= device.expires_ms
        if not ok or not crypto.verify(key, "envelope", unsigned(env).encode_bytes(), bytes(env.signature)):
            return reply(ErrorCode.UNAUTHORISED, "unknown, revoked or expired device, or bad signature", CLOSE_UNAUTHORISED)
        handler = handlers.get(msg_type)
        if handler is None:
            return reply(ErrorCode.MALFORMED, f"unsupported message type {msg_type.name}")
        try:
            result = handler(Context(conn, now_ms, sender, device, services), message)
        except CentralError as exc:
            conn.rollback()
            return reply(exc.code, exc.detail)
        out_type, out_message = result if result is not None else error_reply(ErrorCode.OK)
    return Outcome([seal(services, out_type, out_message, now_ms)])


async def serve(websocket: WebSocket, services: Services, handlers: dict[MsgType, Handler], engine, clock) -> None:
    await websocket.accept()
    try:
        while True:
            message = await websocket.receive()
            if message["type"] == "websocket.disconnect":
                return
            data = message.get("bytes")
            if data is None:
                await websocket.close(code=1003)  # text frames are not allowed
                return
            try:
                outcome = await anyio.to_thread.run_sync(process_frame, services, handlers, engine, data, clock())
            except Exception:  # noqa: BLE001 - a bug must not leak details to the client
                log.exception("unhandled error while processing a frame")
                await websocket.close(code=1011)
                return
            for frame in outcome.frames:
                await websocket.send_bytes(frame)
            if outcome.close is not None:
                await websocket.close(code=outcome.close)
                return
    except WebSocketDisconnect:
        return

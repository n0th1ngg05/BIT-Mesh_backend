"""Central read and admin API (master 11.6). Every route needs `Authorization: Bearer <BITMESH_CENTRAL_ADMIN_TOKEN>`.

`POST /admin/credit` exists only in testbench mode (production answers 403). A review decision runs `central.review.actions.decide`: approve applies the
transfer if balances allow, reject and hold follow master 8.5 (phase 5 task 4, OPEN-069).
"""
from __future__ import annotations

import hmac
import re
from typing import Literal

from fastapi import APIRouter, Depends, HTTPException, Query, Request
from fastapi.responses import JSONResponse
from pydantic import BaseModel, Field

from bitmesh_contracts.codes import ErrorCode
from bitmesh_contracts.config import Mode

from central.records.repo import Account
from central.review.actions import CannotApply, Insufficient, ReviewClosed, ReviewMissing, decide as decide_review

HEX_ADDRESS = re.compile(r"^0x[0-9a-fA-F]{40}$")
U64_MAX = 2**64 - 1


def hx(b: bytes | None) -> str | None:
    return None if b is None else "0x" + bytes(b).hex()


def parse_address(text: str) -> bytes:
    if not HEX_ADDRESS.match(text):
        raise HTTPException(422, "address must be 0x followed by 40 hex digits")
    return bytes.fromhex(text[2:])


class Decision(BaseModel):
    action: Literal["approve", "reject", "hold", "approved", "rejected", "held"]
    notes: str = ""
    operator: str = Field(min_length=1)


class Credit(BaseModel):
    address: str
    amount: int = Field(gt=0, le=U64_MAX)


def build_router(records, engine, mode: Mode, admin_token: str | None, clock) -> APIRouter:
    def require_token(request: Request) -> None:
        header = request.headers.get("authorization", "")
        scheme, _, token = header.partition(" ")
        if not admin_token or scheme.lower() != "bearer" or not hmac.compare_digest(token.encode(), admin_token.encode()):
            raise HTTPException(401, "missing or wrong bearer token", headers={"WWW-Authenticate": "Bearer"})

    router = APIRouter(dependencies=[Depends(require_token)])

    @router.get("/api/accounts/{address}")
    def account(address: str) -> dict:
        addr = parse_address(address)
        with engine.begin() as conn:
            a = records.get_account(conn, addr)
        if a is None:
            raise HTTPException(404, "unknown account")
        return {"address": hx(a.address), "balance": a.balance, "last_nonce": a.last_nonce,
                "pool_locked_pool_id": hx(a.pool_locked_pool_id)}

    @router.get("/api/transactions")
    def transactions(limit: int = Query(50, ge=1, le=200), before: int | None = None) -> list[dict]:
        with engine.begin() as conn:
            rows = records.list_transactions(conn, limit, before)
        return [{"tx_id": hx(r.tx_id), "source": r.source, "pool_id": hx(r.pool_id), "height": r.height, "seq": r.seq,
                 "status": r.status, "bytes": hx(r.bytes), "created_ms": r.created_ms} for r in rows]

    @router.get("/api/pools")
    def pools(limit: int = Query(50, ge=1, le=200), before: int | None = None) -> list[dict]:
        with engine.begin() as conn:
            rows = records.list_pools(conn, limit, before)
        return [{"pool_id": hx(r.pool_id), "formed_ms": r.formed_ms, "members": r.members, "last_height": r.last_height,
                 "completed_ms": r.completed_ms} for r in rows]

    def review_json(r) -> dict:
        return {"id": r.id, "tx_id": hx(r.tx_id), "reason": r.reason, "state": r.state, "notes": r.notes,
                "created_ms": r.created_ms, "decided_by": r.decided_by, "decided_ms": r.decided_ms}

    @router.get("/api/reviews")
    def reviews(limit: int = Query(50, ge=1, le=200), before: int | None = None) -> list[dict]:
        with engine.begin() as conn:
            rows = records.list_reviews(conn, limit, before)
        return [review_json(r) for r in rows]

    @router.get("/api/audit")
    def audit(limit: int = Query(50, ge=1, le=200), before: int | None = None) -> list[dict]:
        with engine.begin() as conn:
            rows = records.list_audit(conn, limit, before)
        return [{"id": r.id, "pool_id": hx(r.pool_id), "kind": r.kind, "time_ms": r.time_ms, "subject": hx(r.subject),
                 "detail": r.detail} for r in rows]

    @router.post("/api/reviews/{review_id}/decision")
    def decide(review_id: int, decision: Decision) -> dict:
        now = clock()
        try:
            with engine.begin() as conn:
                review = decide_review(conn, review_id, decision.action, decision.operator, decision.notes, now, records)
        except ReviewMissing:
            raise HTTPException(404, "unknown review") from None
        except ReviewClosed:
            raise HTTPException(409, "review already decided") from None
        except Insufficient:
            raise HTTPException(422, "insufficient: the sender's balance does not allow this transaction") from None
        except CannotApply as exc:
            raise HTTPException(422, str(exc)) from None
        return review_json(review)

    @router.post("/admin/credit")
    def credit(body: Credit):
        if mode is not Mode.TESTBENCH:
            return JSONResponse({"code": int(ErrorCode.NOT_TESTBENCH), "detail": "not_testbench"}, status_code=403)
        addr = parse_address(body.address)
        now = clock()
        with engine.begin() as conn:
            if records.get_account(conn, addr) is None:
                raise HTTPException(404, "unknown account")
            a = records.lock_account(conn, addr)
            new_balance = a.balance + body.amount
            if new_balance > U64_MAX:
                raise HTTPException(422, "balance would exceed the 64-bit limit")
            records.upsert_account(conn, Account(addr, new_balance, a.last_nonce, a.pool_locked_pool_id))
            records.insert_audit(conn, None, "credit", now, addr, {"amount": body.amount})
        return {"address": hx(addr), "balance": new_balance}

    return router

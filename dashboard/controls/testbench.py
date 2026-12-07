"""Testbench controls (master 11.4, 11.5): conditions served to nodes, simulation actions forwarded to the launcher, credits and runs.

Registered only in testbench mode. The dashboard validates and forwards; the launcher and the central server do the work.
"""
from __future__ import annotations

import re
import threading
from typing import Annotated, Literal

import httpx
from fastapi import APIRouter, Depends, HTTPException, Request
from pydantic import BaseModel, ConfigDict, Field, StrictBool, StrictInt, field_validator

from bitmesh_contracts.codes import ErrorCode
from dashboard.controls.auth import ApiError, bearer, require
from dashboard.controls.runs import LABEL, NoRun, RunActive
from dashboard.monitoring.central_routes import forward

CONTROL_TIMEOUT_S = 30.0  # a simulated transaction is approved by a vote, which takes seconds [OPEN-075]
ADDRESS = re.compile(r"^0x[0-9a-fA-F]{40}$")
NODE_INDEX = re.compile(r"^(\*|\d+)$")
Percent = Annotated[StrictInt, Field(ge=0, le=100)]
Count = Annotated[StrictInt, Field(ge=0)]


class Conditions(BaseModel):
    """Master 11.5. Missing parts take the defaults; unknown keys are refused so that a typo is noticed."""

    model_config = ConfigDict(extra="forbid")
    central_reachable: dict[str, StrictBool] = {"*": True}
    delay_ms: Count = 0
    jitter_ms: Count = 0
    loss_pct: Percent = 0
    partitions: list[list[Count]] = []
    battery: dict[str, Percent] = {}
    offline_nodes: list[Count] = []

    @field_validator("central_reachable", "battery")
    @classmethod
    def keys_are_node_indexes(cls, value: dict) -> dict:
        for key in value:
            if not NODE_INDEX.match(key):
                raise ValueError(f"{key!r} is not a node index or '*'")
        return value


class ConditionStore:
    def __init__(self) -> None:
        self._lock = threading.Lock()
        self._current = Conditions().model_dump()

    def get(self) -> dict:
        with self._lock:
            return dict(self._current)

    def set(self, conditions: dict) -> None:
        with self._lock:
            self._current = Conditions(**conditions).model_dump()


class ControlUnavailable(Exception):
    pass


class ControlError(Exception):
    def __init__(self, status: int, detail: str):
        super().__init__(detail)
        self.status, self.detail = status, detail


class ControlClient:
    """The launcher's control API (master 11.5), `BITMESH_CONTROL_URL`."""

    def __init__(self, base_url: str, timeout_s: float = CONTROL_TIMEOUT_S, transport: httpx.BaseTransport | None = None):
        self._http = httpx.Client(base_url=base_url, timeout=timeout_s, transport=transport)

    def post(self, path: str, body: dict) -> dict:
        try:
            response = self._http.post(path, json=body)
        except httpx.HTTPError as exc:
            raise ControlUnavailable(str(exc)) from exc
        try:
            payload = response.json()
        except ValueError:
            payload = {}
        if response.status_code >= 400:
            raise ControlError(response.status_code, str(payload.get("error", payload.get("detail", response.text))))
        return payload


class TxBody(BaseModel):
    model_config = ConfigDict(populate_by_name=True)
    from_: Count = Field(alias="from")
    to: Count
    amount: Annotated[StrictInt, Field(gt=0)]


class LoadBody(BaseModel):
    tps: Annotated[float, Field(gt=0)]
    seconds: Annotated[StrictInt, Field(gt=0)]


class AttackBody(BaseModel):
    model_config = ConfigDict(populate_by_name=True)
    kind: Literal["replay", "tamper_h2", "forge_h3", "wrong_epoch"]
    from_: Count = Field(alias="from")
    to: Count


class CreditBody(BaseModel):
    address: str
    amount: Annotated[StrictInt, Field(gt=0, le=2**64 - 1)]

    @field_validator("address")
    @classmethod
    def hex_address(cls, value: str) -> str:
        if not ADDRESS.match(value):
            raise ValueError("address must be 0x followed by 40 hex digits")
        return value


class RunBody(BaseModel):
    action: Literal["start", "stop"]
    label: str = ""

    @field_validator("label")
    @classmethod
    def plain_label(cls, value: str) -> str:
        if not LABEL.match(value):
            raise ValueError("label may hold up to 40 letters, digits, '.', '_' and '-'")
        return value


router = APIRouter(prefix="/api/testbench")


def _control(request: Request, path: str, body: dict) -> dict:
    try:
        return request.app.state.control.post(path, body)
    except ControlUnavailable:
        raise HTTPException(503, "launcher unreachable") from None
    except ControlError as exc:
        raise HTTPException(exc.status, exc.detail) from None


@router.get("/conditions")
def get_conditions(request: Request) -> dict:
    roles = request.app.state.tokens.role_of(bearer(request))
    if not roles & {"operator", "node"}:  # nodes poll this with their token; the viewer token has no use for it
        raise ApiError(401, ErrorCode.UNAUTHORISED, "missing or wrong bearer token", {"WWW-Authenticate": "Bearer"})
    return request.app.state.conditions.get()


@router.put("/conditions", dependencies=[Depends(require("operator"))])
def put_conditions(conditions: Conditions, request: Request) -> dict:
    app = request.app
    app.state.conditions.set(conditions.model_dump())
    current = app.state.conditions.get()
    record = getattr(app.state.runs, "record_conditions", None)
    if record is not None:
        record(current)
    return current


@router.post("/transactions", dependencies=[Depends(require("operator"))])
def transactions(body: TxBody, request: Request) -> dict:
    return _control(request, "/sim/tx", {"from": body.from_, "to": body.to, "amount": body.amount})


@router.post("/load", dependencies=[Depends(require("operator"))])
def load(body: LoadBody, request: Request) -> dict:
    return _control(request, "/sim/load", {"tps": body.tps, "seconds": body.seconds})


@router.post("/attack", dependencies=[Depends(require("operator"))])
def attack(body: AttackBody, request: Request) -> dict:
    return _control(request, "/sim/attack", {"kind": body.kind, "from": body.from_, "to": body.to})


@router.post("/credit", dependencies=[Depends(require("operator"))])
def credit(body: CreditBody, request: Request) -> dict:
    return forward(request.app.state.central.credit, body.address, body.amount)


@router.post("/runs", dependencies=[Depends(require("operator"))])
def runs(body: RunBody, request: Request) -> dict:
    store = request.app.state.runs
    try:
        if body.action == "start":
            return store.start(body.label, request.app.state.conditions.get())
        return store.stop()
    except RunActive as exc:
        raise HTTPException(409, f"run {exc} is already active") from None
    except NoRun:
        raise HTTPException(409, "no run is active") from None


@router.get("/runs", dependencies=[Depends(require("operator"))])
def list_runs(request: Request) -> list:
    return request.app.state.runs.list()


@router.get("/runs/{run_id}", dependencies=[Depends(require("operator"))])
def get_run(run_id: str, request: Request) -> dict:
    found = request.app.state.runs.get(run_id)
    if found is None:
        raise HTTPException(404, "no such run")
    return found

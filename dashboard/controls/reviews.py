"""`POST /api/reviews/{id}/decision` (operator token): forwarded to the central server, which performs the action (master 8.5, 11.6).

The dashboard never changes a record itself. Central's refusal (404 unknown review, 409 already decided, 422 cannot apply) is returned
with central's own status and reason.
"""
from __future__ import annotations

from typing import Literal

from fastapi import APIRouter, Depends, Request
from pydantic import BaseModel

from dashboard.controls.auth import require
from dashboard.monitoring.central_routes import forward

router = APIRouter()
DEFAULT_OPERATOR = "operator"  # the token names no person [OPEN-074]


class Decision(BaseModel):
    action: Literal["approve", "reject", "hold", "approved", "rejected", "held"]
    notes: str = ""
    operator: str = DEFAULT_OPERATOR


@router.post("/api/reviews/{review_id}/decision", dependencies=[Depends(require("operator"))])
def decide(review_id: int, decision: Decision, request: Request) -> dict:
    return forward(request.app.state.central.decide_review, review_id, decision.action, decision.notes, decision.operator or DEFAULT_OPERATOR)

"""Routes that show central data: `/api/audit`, `/api/reviews`, `/api/central/status` (master 11.4). Viewer or operator token.

When central does not answer, the lists give 503 `{"detail": "central unreachable"}` and `/api/central/status` still answers 200 with the
last time central was seen.
"""
from __future__ import annotations

from fastapi import APIRouter, Depends, HTTPException, Query, Request

from dashboard.controls.auth import require
from dashboard.monitoring.central_client import CentralClient, CentralError, CentralUnavailable

router = APIRouter(dependencies=[Depends(require("viewer"))])


def forward(call, *args, **kwargs):
    """Runs a `CentralClient` call and turns its failures into the HTTP errors the frontend shows."""
    try:
        return call(*args, **kwargs)
    except CentralUnavailable:
        raise HTTPException(503, "central unreachable") from None
    except CentralError as exc:
        raise HTTPException(exc.status, exc.detail) from None


def central(request: Request) -> CentralClient:
    return request.app.state.central


@router.get("/api/audit")
def audit(request: Request, limit: int | None = Query(None, ge=1, le=200), before: int | None = None) -> list[dict]:
    return forward(central(request).audit, limit, before)


@router.get("/api/reviews")
def reviews(request: Request, limit: int | None = Query(None, ge=1, le=200), before: int | None = None) -> list[dict]:
    return forward(central(request).reviews, limit, before)


@router.get("/api/central/status")
def central_status(request: Request) -> dict:
    return central(request).status()

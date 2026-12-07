"""Read routes of master 11.4 that serve from `LiveState` (viewer or operator token). Response shapes: `docs/reference/dashboard.md` [OPEN-082]."""
from __future__ import annotations

from fastapi import APIRouter, Depends, HTTPException, Query, Request

from dashboard.controls.auth import require

router = APIRouter(dependencies=[Depends(require("viewer"))])


@router.get("/api/nodes")
def nodes(request: Request) -> list[dict]:
    return request.app.state.live.nodes()


@router.get("/api/pools")
def pools(request: Request) -> list[dict]:
    return request.app.state.live.pools()


@router.get("/api/pools/{pool_id}")
def pool(pool_id: str, request: Request) -> dict:
    found = request.app.state.live.pool(pool_id)
    if found is None:
        raise HTTPException(404, "no such pool")
    return found


@router.get("/api/elections")
def elections(request: Request) -> list[dict]:
    return request.app.state.live.elections()


@router.get("/api/transactions")
def transactions(request: Request, limit: int = Query(100, ge=0, le=5000)) -> list[dict]:
    return request.app.state.live.transactions(limit)


@router.get("/api/sync")
def sync(request: Request) -> dict:
    return request.app.state.live.sync()


@router.get("/api/suspicious")
def suspicious(request: Request) -> list[dict]:
    """Suspicious events reported by nodes; an addition to master 11.4 [OPEN-073]."""
    return request.app.state.live.suspicious()

"""Live push: WebSocket `/api/live?token=<viewer or operator token>` (master 11.4, plan task 5).

On connect the server sends one `{"type": "snapshot", "section": <name>, "data": <document>}` per section, then, at most every 250 ms,
`{"type": "diff", "section": <name>, "data": <document>}` for each section whose document changed. A document is exactly what the matching
REST route returns, and a diff replaces the whole section [OPEN-083]. Events arriving within one interval are folded into one diff.
Central data (`/api/audit`, `/api/reviews`, `/api/central/status`) is not pushed; the frontend reads it over REST.
"""
from __future__ import annotations

import asyncio

from fastapi import APIRouter, FastAPI, Query, WebSocket
from starlette.websockets import WebSocketDisconnect

LIVE_INTERVAL_S = 0.25  # plan task 5
SECTIONS = ("status", "nodes", "pools", "elections", "transactions", "sync", "suspicious")
TRANSACTIONS_SHOWN = 100  # the default of `GET /api/transactions`

router = APIRouter()


class LiveHub:
    """Builds the section documents of an app and the messages that bring a client up to date."""

    def __init__(self, app: FastAPI):
        self._app = app

    def sections(self) -> dict:
        s = self._app.state
        nodes, pools = s.live.counts()
        return {
            "status": {"mode": s.mode.value, "nodes": nodes, "pools": pools, "central_reachable": s.central.reachable(), "run_active": s.runs.active()},
            "nodes": s.live.nodes(), "pools": s.live.pools(), "elections": s.live.elections(),
            "transactions": s.live.transactions(TRANSACTIONS_SHOWN), "sync": s.live.sync(), "suspicious": s.live.suspicious(),
        }

    def snapshot(self) -> tuple[list[dict], dict]:
        current = self.sections()
        return [{"type": "snapshot", "section": name, "data": current[name]} for name in SECTIONS], current

    def diff(self, last: dict) -> tuple[list[dict], dict]:
        current = self.sections()
        return [{"type": "diff", "section": name, "data": current[name]} for name in SECTIONS if current[name] != last.get(name)], current


@router.websocket("/api/live")
async def live(websocket: WebSocket, token: str = Query("")) -> None:
    app = websocket.app
    if "viewer" not in app.state.tokens.role_of(token):
        await websocket.close(code=4401)
        return
    await websocket.accept()
    hub = LiveHub(app)
    try:
        messages, last = hub.snapshot()
        for message in messages:
            await websocket.send_json(message)
        while True:
            await asyncio.sleep(LIVE_INTERVAL_S)
            messages, last = hub.diff(last)
            for message in messages:
                await websocket.send_json(message)
    except (WebSocketDisconnect, RuntimeError):
        return

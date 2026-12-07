"""`POST /api/telemetry` (master 11.3): a JSON array of events, validated against `contracts/schema/telemetry.schema.json`.

Only the node token may post. The whole batch is checked first; one bad event rejects the batch (422) and nothing is stored.
"""
from __future__ import annotations

import json
from pathlib import Path

import jsonschema
from fastapi import APIRouter, Depends, HTTPException, Request

from dashboard.controls.auth import require

SCHEMA_PATH = Path(__file__).resolve().parents[2] / "contracts" / "schema" / "telemetry.schema.json"
_VALIDATOR = jsonschema.Draft202012Validator(json.loads(SCHEMA_PATH.read_text()))


def validate_batch(payload: object) -> list[dict]:
    """The events of a batch, or `HTTPException(422)` naming the first bad event."""
    if not isinstance(payload, list):
        raise HTTPException(422, "telemetry must be a JSON array of events")
    for index, event in enumerate(payload):
        problem = next(iter(_VALIDATOR.iter_errors(event)), None) if isinstance(event, dict) else None
        if not isinstance(event, dict):
            raise HTTPException(422, f"event {index} is not an object")
        if problem is not None:
            where = "/".join(str(p) for p in problem.absolute_path) or "event"
            raise HTTPException(422, f"event {index}: {where}: {problem.message}")
    return payload


router = APIRouter()


@router.post("/api/telemetry", dependencies=[Depends(require("node"))])
async def telemetry(request: Request) -> dict:
    try:
        payload = json.loads(await request.body())
    except ValueError:
        raise HTTPException(422, "telemetry is not valid JSON")
    events = validate_batch(payload)
    for event in events:
        request.app.state.live.apply(event)
    return {"accepted": len(events)}

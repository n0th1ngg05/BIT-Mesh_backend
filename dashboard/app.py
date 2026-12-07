"""The dashboard service: FastAPI application on port 8200 (master 9.3, 11.3, 11.4, 12).

`create_app` wires the pieces it is given (central client, live state, run store); later tasks add the routes of their own
modules. In production every `/api/testbench/*` route answers 403 `not_testbench`; those routes are only registered in testbench mode.
"""
from __future__ import annotations

import logging

from fastapi import Depends, FastAPI, Request
from fastapi.responses import JSONResponse

from bitmesh_contracts.codes import ErrorCode
from bitmesh_contracts.config import Config, Mode

from dashboard.controls import reviews
from dashboard.controls.auth import ApiError, Tokens, require
from dashboard.monitoring import central_routes, intake, routes

log = logging.getLogger("bitmesh.dashboard")
PORT = 8200


def create_app(config: Config, mode: Mode, central_client, state, run_store, tokens: Tokens | None = None) -> FastAPI:
    """`tokens` is an addition to the plan signature (the plan names no way to pass them) [OPEN-072].

    `state.counts() -> (nodes, pools)`, `central_client.reachable() -> bool | None`, `run_store.active() -> bool`.
    """
    if tokens is None:
        raise ValueError("create_app needs the viewer, operator and node tokens")
    app = FastAPI(title="BIT-Mesh dashboard service")
    app.state.config, app.state.mode, app.state.tokens = config, mode, tokens
    app.state.central, app.state.live, app.state.runs = central_client, state, run_store

    @app.exception_handler(ApiError)
    async def api_error(_: Request, exc: ApiError) -> JSONResponse:
        return JSONResponse({"code": int(exc.code), "detail": exc.detail}, status_code=exc.status, headers=exc.headers)

    @app.get("/api/status", dependencies=[Depends(require("viewer"))])
    def status() -> dict:
        nodes, pools = state.counts()
        return {"mode": mode.value, "nodes": nodes, "pools": pools, "central_reachable": central_client.reachable(),
                "run_active": run_store.active()}

    app.include_router(intake.router)
    app.include_router(routes.router)
    app.include_router(central_routes.router)
    app.include_router(reviews.router)

    if mode is Mode.PRODUCTION:
        @app.api_route("/api/testbench/{rest:path}", methods=["GET", "POST", "PUT", "PATCH", "DELETE"], dependencies=[Depends(require("operator"))])
        def not_testbench(rest: str):
            raise ApiError(403, ErrorCode.NOT_TESTBENCH, "not_testbench")

    return app


def main() -> None:
    """`bitmesh-dashboard`: not wired to the live pieces yet (tasks 2 to 5)."""
    raise SystemExit("bitmesh-dashboard: the service is not complete until phase 6 task 5")


if __name__ == "__main__":
    main()

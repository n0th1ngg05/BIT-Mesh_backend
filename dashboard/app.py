"""The dashboard service: FastAPI application on port 8200 (master 9.3, 11.3, 11.4, 12).

`create_app` wires the pieces it is given (central client, live state, run store); later tasks add the routes of their own
modules. In production every `/api/testbench/*` route answers 403 `not_testbench`; those routes are only registered in testbench mode.
"""
from __future__ import annotations

import logging
import os

from fastapi import Depends, FastAPI, Request
from fastapi.responses import JSONResponse

from bitmesh_contracts.codes import ErrorCode
from bitmesh_contracts.config import Config, Mode

from dashboard.controls import reviews, testbench
from dashboard.controls.auth import ApiError, Tokens, require
from dashboard.monitoring import central_routes, intake, live, routes

log = logging.getLogger("bitmesh.dashboard")
PORT = 8200


def create_app(config: Config, mode: Mode, central_client, state, run_store, tokens: Tokens | None = None, control_client=None) -> FastAPI:
    """`tokens` and `control_client` are additions to the plan signature [OPEN-072]; `control_client` (testbench only) defaults to the launcher
    at `BITMESH_CONTROL_URL`.

    `state.counts() -> (nodes, pools)`, `central_client.reachable() -> bool | None`, `run_store.active() -> bool`.
    """
    if tokens is None:
        raise ValueError("create_app needs the viewer, operator and node tokens")
    app = FastAPI(title="BIT-Mesh dashboard service")
    app.state.config, app.state.mode, app.state.tokens = config, mode, tokens
    app.state.central, app.state.live, app.state.runs = central_client, state, run_store
    if mode is Mode.TESTBENCH:
        app.state.control = control_client or testbench.ControlClient(os.environ.get("BITMESH_CONTROL_URL", "http://127.0.0.1:8300"))
        app.state.conditions = testbench.ConditionStore()
        if hasattr(run_store, "restore"):  # a run left open by a restart: rebuild the state from its events, then record new ones
            run_store.restore(state)
            last = run_store.last_conditions()
            if last is not None:
                app.state.conditions.set(last)
        if hasattr(run_store, "record_event"):
            state.subscribe(run_store.record_event)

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
    app.include_router(live.router)
    app.include_router(reviews.router)
    if mode is Mode.TESTBENCH:
        app.include_router(testbench.router)

    if mode is Mode.PRODUCTION:
        @app.api_route("/api/testbench/{rest:path}", methods=["GET", "POST", "PUT", "PATCH", "DELETE"], dependencies=[Depends(require("operator"))])
        def not_testbench(rest: str):
            raise ApiError(403, ErrorCode.NOT_TESTBENCH, "not_testbench")

    return app


def build_from_env(env) -> FastAPI:
    """Reads the environment of master 9.3 and builds the service: tokens, central, run directory, configuration and mode.
    Stops with `SystemExit` when something required is missing or wrong."""
    from pathlib import Path

    from bitmesh_contracts.config import ConfigError, load_config, read_mode
    from dashboard.controls.runs import RunStore
    from dashboard.monitoring.central_client import CentralClient
    from dashboard.monitoring.state import LiveState

    def required(name: str) -> str:
        if not env.get(name):
            raise SystemExit(f"bitmesh-dashboard: {name} is required")
        return env[name]

    try:
        mode = read_mode(env)
        backend = Path(__file__).resolve().parents[1]
        overrides = Path(env["BITMESH_OVERRIDES"]) if env.get("BITMESH_OVERRIDES") else None
        config = load_config(Path(env.get("BITMESH_CONFIG_DIR", backend / "config")), mode, overrides)
    except ConfigError as exc:
        raise SystemExit(f"bitmesh-dashboard: {exc}")
    try:
        tokens = Tokens(viewer=required("BITMESH_VIEWER_TOKEN"), operator=required("BITMESH_OPERATOR_TOKEN"), node=required("BITMESH_NODE_TOKEN"))
    except ValueError as exc:
        raise SystemExit(f"bitmesh-dashboard: {exc}")
    central = CentralClient(env.get("BITMESH_CENTRAL_URL", "http://127.0.0.1:8100"), required("BITMESH_CENTRAL_ADMIN_TOKEN"))
    runs = RunStore(Path(env.get("BITMESH_RUN_DIR", backend / "runs")), config, mode)
    control = testbench.ControlClient(env.get("BITMESH_CONTROL_URL", "http://127.0.0.1:8300")) if mode is Mode.TESTBENCH else None
    return create_app(config, mode, central, LiveState(), runs, tokens=tokens, control_client=control)


def main() -> None:
    """`bitmesh-dashboard`: read the environment and serve on port 8200; `bitmesh-dashboard run-scenario <file>` runs a scenario instead."""
    import sys

    if len(sys.argv) > 1 and sys.argv[1] == "run-scenario":  # phase 7: `bitmesh-dashboard run-scenario <file> [--label L]`
        from dashboard.controls.scenarios.runner import run_scenario_cli

        raise SystemExit(run_scenario_cli(sys.argv[2:], os.environ))
    import uvicorn

    logging.basicConfig(level=logging.INFO)
    app = build_from_env(os.environ)
    log.info("dashboard service starting in %s mode on port %d", app.state.mode.value, PORT)
    uvicorn.run(app, host="0.0.0.0", port=PORT)


if __name__ == "__main__":
    main()

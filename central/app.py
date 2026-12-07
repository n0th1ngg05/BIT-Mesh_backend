"""The central server: FastAPI application (master 8.5, 9.3, 11.2, 11.6).

`create_app` wires the records, keys, enrolment and the WebSocket handlers; `main` reads the environment variables of
master 9.3 and serves on port 8100.
"""
from __future__ import annotations

import logging
import os
import time
from pathlib import Path

from fastapi import FastAPI, WebSocket
from fastapi.responses import JSONResponse

from bitmesh_contracts.codes import ErrorCode
from bitmesh_contracts.config import Config, ConfigError, Mode, load_config, read_mode

from central.processing import ws
from central.processing.attestation import AttestationVerifier
from central.processing.enrolment import EnrolmentService
from central.processing.transactions import TransactionService
from central.records.api import build_router
from central.records.keys import KeyManager
from central.records.repo import Records
from central.revalidation.replay import replay_pool
from central.sync_intake.intake import SyncIntake

log = logging.getLogger("bitmesh.central")
PORT = 8100


def now_ms() -> int:
    return int(time.time() * 1000)


def error_body(code: ErrorCode, detail: str) -> dict:
    return {"code": int(code), "detail": detail}


def create_app(config: Config, mode: Mode, records: Records, keys: KeyManager, engine, admin_token: str | None = None,
               clock=now_ms, handlers=None, attestation: AttestationVerifier | None = None) -> FastAPI:
    """`engine` is the SQLAlchemy engine the records live on. `admin_token` guards the read and admin API (task 6).
    `attestation` checks Android Key Attestation at enrolment (default: the roots pinned in `attestation_roots/`)."""
    app = FastAPI(title="BIT-Mesh central server")
    enrolment = EnrolmentService(keys, records, config, mode, attestation=attestation)
    services = ws.Services(records=records, keys=keys, enrolment=enrolment, config=config, mode=mode,
                             transactions=TransactionService(keys, records, config),
                             sync=SyncIntake(records, config, mode, replay=lambda conn, pool_id, now: replay_pool(conn, pool_id, now, config, records)))
    handler_table = ws.default_handlers() if handlers is None else handlers
    app.state.services = services
    app.state.engine = engine
    app.state.clock = clock
    app.state.admin_token = admin_token
    app.state.handlers = handler_table

    @app.get("/health")
    def health() -> dict:
        now = clock()
        return {"ok": True, "time_ms": now,
                "attestation": {"roots": enrolment.attestation.root_count(), "revocation_age_s": enrolment.attestation.revocation_age_s(now)}}

    @app.get("/root-key")
    def root_key():
        if mode is not Mode.TESTBENCH:
            return JSONResponse(error_body(ErrorCode.NOT_TESTBENCH, "not_testbench"), status_code=403)
        return {"root_key": "0x" + keys.root_public().hex()}

    @app.get("/enrol/challenge")
    def enrol_challenge() -> dict:
        challenge, expires = enrolment.issue_challenge(clock())
        return {"challenge": "0x" + challenge.hex(), "expires_ms": expires}

    @app.websocket("/ws")
    async def websocket_endpoint(websocket: WebSocket) -> None:
        await ws.serve(websocket, services, handler_table, engine, clock)

    app.include_router(build_router(records, engine, mode, admin_token, clock))
    return app


def attestation_from_env(env, mode: Mode) -> AttestationVerifier:
    """Pinned roots (the folder next to the code, or `BITMESH_ATTESTATION_ROOTS` in testbench mode only) and the optional
    revocation list `BITMESH_ATTESTATION_STATUS`."""
    from central.processing.attestation import DEFAULT_ROOTS

    override = env.get("BITMESH_ATTESTATION_ROOTS")
    if override and mode is Mode.PRODUCTION:
        raise ValueError("BITMESH_ATTESTATION_ROOTS may be set in testbench mode only; production uses the pinned roots folder")
    roots = Path(override) if override else DEFAULT_ROOTS
    status = Path(env["BITMESH_ATTESTATION_STATUS"]) if env.get("BITMESH_ATTESTATION_STATUS") else None
    return AttestationVerifier.from_files(roots, status)


def main() -> None:
    """`bitmesh-central`: read the environment (master 9.3), prepare the database and run on port 8100."""
    import sys

    if len(sys.argv) > 1 and sys.argv[1] == "keys":  # the offline root key workflow (phase 9 task 4)
        from central.records.keys import keys_cli

        raise SystemExit(keys_cli(sys.argv[2:]))
    import uvicorn
    from sqlalchemy import create_engine

    from central.records import schema

    logging.basicConfig(level=logging.INFO)
    env = os.environ
    try:
        mode = read_mode(env)
        config_dir = Path(env.get("BITMESH_CONFIG_DIR", Path(__file__).resolve().parents[1] / "config"))
        overrides = Path(env["BITMESH_OVERRIDES"]) if env.get("BITMESH_OVERRIDES") else None
        config = load_config(config_dir, mode, overrides)
    except ConfigError as exc:
        raise SystemExit(f"bitmesh-central: {exc}")
    for required in ("BITMESH_CENTRAL_DB_URL", "BITMESH_CENTRAL_ADMIN_TOKEN"):
        if not env.get(required):
            raise SystemExit(f"bitmesh-central: {required} is required")
    engine = create_engine(env["BITMESH_CENTRAL_DB_URL"], pool_size=10)
    schema.metadata.create_all(engine)
    records = Records()
    keys = KeyManager(Path(env.get("BITMESH_DATA_DIR", "./data")), records, mode, config, engine)
    try:
        attestation = attestation_from_env(env, mode)
    except ValueError as exc:
        raise SystemExit(f"bitmesh-central: {exc}")
    app = create_app(config, mode, records, keys, engine, admin_token=env["BITMESH_CENTRAL_ADMIN_TOKEN"], attestation=attestation)
    log.info("central server starting in %s mode on port %d", mode.value, PORT)
    uvicorn.run(app, host="0.0.0.0", port=PORT)


if __name__ == "__main__":
    main()

# Dashboard service (phase 6, tasks 1 to 5)

Python FastAPI service in `backend/dashboard/`, port 8200. The frontend (`frontend/`) talks only to this service. It never writes balances, votes or transactions.

## Skeleton and auth (task 1)
- `dashboard.app.create_app(config, mode, central_client, state, run_store, tokens=...)` returns the FastAPI app. `tokens` is an addition to the plan signature [OPEN-072].
  It uses `state.counts() -> (nodes, pools)`, `central_client.reachable() -> bool | None` and `run_store.active() -> bool`.
- Tokens (`dashboard.controls.auth.Tokens`, from `BITMESH_VIEWER_TOKEN`, `BITMESH_OPERATOR_TOKEN`, `BITMESH_NODE_TOKEN`): all set and all different. Header `Authorization: Bearer <token>`.
  `require("viewer")` accepts viewer and operator tokens, `require("operator")` only the operator token, `require("node")` only the node token. Otherwise 401 `{"code": 2, "detail": ...}`.
- `GET /api/status` (viewer) -> `{mode, nodes, pools, central_reachable, run_active}`.
- Production: every `/api/testbench/*` path answers 403 `{"code": 5, "detail": "not_testbench"}` for a valid operator token (401 without one). The real testbench routes are registered only in testbench mode, so an unknown testbench path there is 404.
- `main()` still exits with a message: the service is wired to the live pieces in task 5.

Tests: `tests/dashboard/test_auth.py` (12; no database needed).

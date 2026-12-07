"""Phase 6, task 1: dashboard service skeleton, token roles, mode gating, /api/status (master 9.3, 11.4, 12)."""
from pathlib import Path

import pytest
from starlette.testclient import TestClient

from bitmesh_contracts.config import Mode, load_config
from dashboard.app import create_app
from dashboard.controls.auth import Tokens

CONFIG_DIR = Path(__file__).resolve().parents[2] / "config"
TOKENS = Tokens(viewer="v-token", operator="o-token", node="n-token")


class FakeState:
    def counts(self) -> tuple[int, int]:
        return (3, 1)


class FakeCentral:
    def reachable(self):
        return True


class FakeRuns:
    def active(self) -> bool:
        return False


def make(mode=Mode.TESTBENCH):
    config = load_config(CONFIG_DIR, mode, None)
    return TestClient(create_app(config, mode, FakeCentral(), FakeState(), FakeRuns(), tokens=TOKENS))


def bearer(token):
    return {"Authorization": f"Bearer {token}"}


def test_status_has_the_documented_shape():
    body = make().get("/api/status", headers=bearer("v-token")).json()
    assert body == {"mode": "testbench", "nodes": 3, "pools": 1, "central_reachable": True, "run_active": False}


def test_status_in_production_says_so():
    assert make(Mode.PRODUCTION).get("/api/status", headers=bearer("v-token")).json()["mode"] == "production"


@pytest.mark.parametrize("header", [None, {"Authorization": "Bearer wrong"}, {"Authorization": "v-token"}, {"Authorization": "Basic v-token"}])
def test_a_missing_or_wrong_token_is_401(header):
    r = make().get("/api/status", headers=header)
    assert r.status_code == 401
    assert r.json()["code"] == 2


def test_the_node_token_cannot_read_and_the_viewer_token_is_read_only():
    client = make()
    assert client.get("/api/status", headers=bearer("n-token")).status_code == 401
    assert client.get("/api/status", headers=bearer("o-token")).status_code == 200  # an operator may also read
    assert client.get("/api/status", headers=bearer("v-token")).status_code == 200


def test_the_dependency_enforces_each_role():
    from fastapi import Depends

    from dashboard.controls.auth import require

    config = load_config(CONFIG_DIR, Mode.TESTBENCH, None)
    app = create_app(config, Mode.TESTBENCH, FakeCentral(), FakeState(), FakeRuns(), tokens=TOKENS)

    @app.get("/probe/viewer", dependencies=[Depends(require("viewer"))])
    def viewer(): return {}

    @app.get("/probe/operator", dependencies=[Depends(require("operator"))])
    def operator(): return {}

    @app.get("/probe/node", dependencies=[Depends(require("node"))])
    def node(): return {}

    client = TestClient(app)
    want = {  # token -> routes it may use
        "v-token": {"viewer"}, "o-token": {"viewer", "operator"}, "n-token": {"node"},
    }
    for token, allowed in want.items():
        for role in ("viewer", "operator", "node"):
            code = client.get(f"/probe/{role}", headers=bearer(token)).status_code
            assert code == (200 if role in allowed else 401), (token, role, code)


def test_every_testbench_route_is_403_in_production_for_a_valid_operator():
    client = make(Mode.PRODUCTION)
    for method, path in [("get", "/api/testbench/conditions"), ("put", "/api/testbench/conditions"), ("post", "/api/testbench/load"),
                         ("post", "/api/testbench/runs"), ("get", "/api/testbench/runs/1"), ("post", "/api/testbench/anything-else")]:
        r = getattr(client, method)(path, headers=bearer("o-token"))
        assert r.status_code == 403, (method, path)
        assert r.json() == {"code": 5, "detail": "not_testbench"}


def test_production_testbench_routes_still_need_a_token_first():
    assert make(Mode.PRODUCTION).get("/api/testbench/conditions").status_code == 401


def test_in_testbench_an_unknown_testbench_route_is_404():
    assert make().get("/api/testbench/nothing-here", headers=bearer("o-token")).status_code == 404


def test_tokens_must_be_set_and_different():
    with pytest.raises(ValueError):
        Tokens(viewer="", operator="o", node="n")
    with pytest.raises(ValueError):
        Tokens(viewer="same", operator="same", node="n")

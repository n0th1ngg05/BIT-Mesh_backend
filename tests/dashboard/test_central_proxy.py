"""Phase 6, task 3: CentralClient, the proxied routes and review actions (master 11.4, 11.6), against a stub central."""
import json
from pathlib import Path

import httpx
import pytest
from starlette.testclient import TestClient

from bitmesh_contracts.config import Mode, load_config
from dashboard.app import create_app
from dashboard.controls.auth import Tokens
from dashboard.monitoring.central_client import CentralClient, CentralError, CentralUnavailable
from dashboard.monitoring.state import LiveState

CONFIG_DIR = Path(__file__).resolve().parents[2] / "config"
TOKENS = Tokens(viewer="v-token", operator="o-token", node="n-token")
VIEW = {"Authorization": "Bearer v-token"}
OPER = {"Authorization": "Bearer o-token"}
ADMIN = "admin-secret"
ADDR = "0x" + "11" * 20


class StubCentral:
    """Answers like the central server of master 11.6 and records what it was asked."""

    def __init__(self):
        self.calls: list[httpx.Request] = []
        self.down = False
        self.decision_status = 200
        self.decision_body: dict = {"id": 7, "state": "approved"}

    def __call__(self, request: httpx.Request) -> httpx.Response:
        self.calls.append(request)
        if self.down:
            raise httpx.ConnectError("refused", request=request)
        path = request.url.path
        if path == "/health":
            return httpx.Response(200, json={"ok": True, "time_ms": 1_800_000_000_000, "attestation": {"roots": 2, "revocation_age_s": 3600}})
        if request.headers.get("authorization") != f"Bearer {ADMIN}":
            return httpx.Response(401, json={"detail": "missing or wrong bearer token"})
        if path == "/api/audit":
            return httpx.Response(200, json=[{"id": 1, "kind": "sync_event"}])
        if path == "/api/reviews":
            return httpx.Response(200, json=[{"id": 7, "state": "open"}])
        if path == "/api/reviews/7/decision":
            return httpx.Response(self.decision_status, json=self.decision_body)
        if path == "/admin/credit":
            return httpx.Response(200, json={"address": ADDR, "balance": 5})
        return httpx.Response(404, json={"detail": "nope"})


NOW = [1_000]


def make(stub=None, mode=Mode.TESTBENCH):
    stub = stub or StubCentral()
    central = CentralClient("http://central.test", ADMIN, clock=lambda: NOW[0], transport=httpx.MockTransport(stub))
    config = load_config(CONFIG_DIR, mode, None)

    class Runs:
        def active(self):
            return False

    app = create_app(config, mode, central, LiveState(), Runs(), tokens=TOKENS)
    return TestClient(app), central, stub


def test_the_client_sends_the_admin_token_and_returns_central_data():
    _, central, stub = make()
    assert central.audit(limit=5, before=9) == [{"id": 1, "kind": "sync_event"}]
    assert stub.calls[-1].headers["authorization"] == f"Bearer {ADMIN}"
    assert dict(stub.calls[-1].url.params) == {"limit": "5", "before": "9"}
    assert central.reviews() == [{"id": 7, "state": "open"}]
    assert central.credit(ADDR, 5) == {"address": ADDR, "balance": 5}
    assert json.loads(stub.calls[-1].content) == {"address": ADDR, "amount": 5}


def test_status_records_the_last_success_and_reachability():
    _, central, stub = make()
    assert central.reachable() is None
    NOW[0] = 2_000
    assert central.status()["reachable"] is True
    assert central.status()["attestation"] == {"roots": 2, "revocation_age_s": 3600}
    assert central.reachable() is True and central.status()["last_success_ms"] == 2_000
    stub.down = True
    NOW[0] = 3_000
    status = central.status()
    assert status["reachable"] is False and status["last_success_ms"] == 2_000 and "refused" in status["error"]
    assert central.reachable() is False


def test_the_client_has_a_two_second_timeout():
    _, central, _ = make()
    assert central.timeout_s == 2.0


def test_a_down_central_raises_unavailable_and_an_error_status_raises_with_its_reason():
    _, central, stub = make()
    stub.down = True
    with pytest.raises(CentralUnavailable):
        central.reviews()
    stub.down = False
    stub.decision_status, stub.decision_body = 409, {"detail": "review already decided"}
    with pytest.raises(CentralError) as err:
        central.decide_review(7, "approve", "ok", "alice")
    assert err.value.status == 409 and err.value.detail == "review already decided"


def test_proxied_lists():
    client, _, stub = make()
    assert client.get("/api/audit?limit=3", headers=VIEW).json() == [{"id": 1, "kind": "sync_event"}]
    assert dict(stub.calls[-1].url.params) == {"limit": "3"}
    assert client.get("/api/reviews", headers=VIEW).json() == [{"id": 7, "state": "open"}]
    assert client.get("/api/audit").status_code == 401
    assert client.get("/api/reviews?limit=0", headers=VIEW).status_code == 422


def test_a_central_that_is_down_gives_503_for_lists_and_last_known_time_in_the_status():
    client, central, stub = make()
    NOW[0] = 4_000
    assert client.get("/api/central/status", headers=VIEW).json()["reachable"] is True
    stub.down = True
    NOW[0] = 5_000
    assert client.get("/api/audit", headers=VIEW).status_code == 503
    assert client.get("/api/audit", headers=VIEW).json() == {"detail": "central unreachable"}
    body = client.get("/api/central/status", headers=VIEW).json()
    assert client.get("/api/central/status", headers=VIEW).status_code == 200
    assert body["reachable"] is False and body["last_success_ms"] == 4_000 and body["checked_ms"] == 5_000
    assert client.get("/api/status", headers=VIEW).json()["central_reachable"] is False


def test_a_review_decision_is_forwarded_with_the_operator_and_the_result_returned():
    client, _, stub = make()
    r = client.post("/api/reviews/7/decision", json={"action": "approve", "notes": "checked", "operator": "alice"}, headers=OPER)
    assert r.status_code == 200 and r.json() == {"id": 7, "state": "approved"}
    assert json.loads(stub.calls[-1].content) == {"action": "approve", "notes": "checked", "operator": "alice"}
    client.post("/api/reviews/7/decision", json={"action": "reject"}, headers=OPER)
    assert json.loads(stub.calls[-1].content) == {"action": "reject", "notes": "", "operator": "operator"}  # no name given [OPEN-074]


def test_central_conflict_and_other_refusals_pass_through_with_the_reason():
    client, _, stub = make()
    stub.decision_status, stub.decision_body = 409, {"detail": "review already decided"}
    r = client.post("/api/reviews/7/decision", json={"action": "approve", "operator": "a"}, headers=OPER)
    assert r.status_code == 409 and r.json() == {"detail": "review already decided"}
    stub.decision_status, stub.decision_body = 422, {"detail": "insufficient: the sender's balance does not allow this transaction"}
    r = client.post("/api/reviews/7/decision", json={"action": "approve", "operator": "a"}, headers=OPER)
    assert r.status_code == 422 and "insufficient" in r.json()["detail"]
    stub.decision_status, stub.decision_body = 404, {"detail": "unknown review"}
    assert client.post("/api/reviews/7/decision", json={"action": "approve", "operator": "a"}, headers=OPER).status_code == 404


def test_a_review_decision_needs_the_operator_token_and_a_known_action():
    client, _, stub = make()
    before = len(stub.calls)
    body = {"action": "approve", "operator": "a"}
    assert client.post("/api/reviews/7/decision", json=body, headers=VIEW).status_code == 401
    assert client.post("/api/reviews/7/decision", json=body).status_code == 401
    assert client.post("/api/reviews/7/decision", json={"action": "delete"}, headers=OPER).status_code == 422
    assert len(stub.calls) == before  # nothing was forwarded


def test_a_review_decision_with_central_down_is_503():
    client, _, stub = make()
    stub.down = True
    r = client.post("/api/reviews/7/decision", json={"action": "approve", "operator": "a"}, headers=OPER)
    assert r.status_code == 503 and r.json() == {"detail": "central unreachable"}


def test_the_review_route_exists_in_production_too():
    client, _, _ = make(mode=Mode.PRODUCTION)
    assert client.post("/api/reviews/7/decision", json={"action": "approve", "operator": "a"}, headers=OPER).status_code == 200

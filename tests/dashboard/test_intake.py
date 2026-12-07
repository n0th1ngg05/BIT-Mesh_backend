"""Phase 6, task 2: POST /api/telemetry and the read routes of master 11.4 that serve from LiveState."""
import json
from pathlib import Path

from starlette.testclient import TestClient

from bitmesh_contracts.config import Mode, load_config
from dashboard.app import create_app
from dashboard.controls.auth import Tokens
from dashboard.monitoring.state import LiveState

from test_state import POOL, TX1, ev, hb, node

CONFIG_DIR = Path(__file__).resolve().parents[2] / "config"
SAMPLES = json.loads((Path(__file__).resolve().parents[2] / "contracts" / "test-vectors" / "telemetry-samples.json").read_text())
TOKENS = Tokens(viewer="v-token", operator="o-token", node="n-token")
NODE = {"Authorization": "Bearer n-token"}
VIEW = {"Authorization": "Bearer v-token"}


class Central:
    def reachable(self):
        return None


class Runs:
    def active(self):
        return False


def make():
    state = LiveState(clock=lambda: 5_000)
    config = load_config(CONFIG_DIR, Mode.TESTBENCH, None)
    return TestClient(create_app(config, Mode.TESTBENCH, Central(), state, Runs(), tokens=TOKENS)), state


def test_valid_events_are_accepted_and_applied():
    client, state = make()
    r = client.post("/api/telemetry", json=[hb(1), hb(2)], headers=NODE)
    assert r.status_code == 200 and r.json() == {"accepted": 2}
    assert state.counts() == (2, 1)


def test_every_sample_event_is_accepted():
    client, _ = make()
    r = client.post("/api/telemetry", json=[s["event"] for s in SAMPLES["valid"]], headers=NODE)
    assert r.status_code == 200 and r.json() == {"accepted": len(SAMPLES["valid"])}


def test_only_the_node_token_may_post_telemetry():
    client, state = make()
    assert client.post("/api/telemetry", json=[hb(1)]).status_code == 401
    assert client.post("/api/telemetry", json=[hb(1)], headers={"Authorization": "Bearer nope"}).status_code == 401
    assert client.post("/api/telemetry", json=[hb(1)], headers=VIEW).status_code == 401
    assert client.post("/api/telemetry", json=[hb(1)], headers={"Authorization": "Bearer o-token"}).status_code == 401
    assert state.counts() == (0, 0)


def test_malformed_json_or_wrong_shape_is_422_and_nothing_is_stored():
    client, state = make()
    assert client.post("/api/telemetry", content=b"{not json", headers=NODE).status_code == 422
    assert client.post("/api/telemetry", json={"node": "x"}, headers=NODE).status_code == 422  # an object, not an array
    assert client.post("/api/telemetry", json=["text"], headers=NODE).status_code == 422
    assert state.counts() == (0, 0)


def test_one_invalid_event_rejects_the_whole_batch():
    client, state = make()
    bad = hb(2, battery_pct=150)
    r = client.post("/api/telemetry", json=[hb(1), bad], headers=NODE)
    assert r.status_code == 422
    assert "1" in r.json()["detail"]  # names the position of the bad event
    assert state.counts() == (0, 0)
    for sample in SAMPLES["invalid"]:
        assert client.post("/api/telemetry", json=[sample["event"]], headers=NODE).status_code == 422, sample["name"]


def test_read_routes_serve_the_live_state():
    P = ("primary", "validator")
    client, _ = make()
    client.post("/api/telemetry", headers=NODE, json=[
        hb(1, roles=("primary", "validator")), hb(2, roles=("backup",)),
        ev(1, {"kind": "election_result", "validators": 2, "relayers": 0}, roles=P),
        ev(1, {"kind": "tx_decided", "tx_id": TX1, "approved": True, "reason": 0, "latency_ms": 5.5, "yes": 2, "no": 0}, roles=P),
        ev(1, {"kind": "sync_progress", "acked_height": 4}, roles=P),
        ev(2, {"kind": "suspicious", "detail": "odd"}, roles=("backup",)),
    ])
    assert [n["node"] for n in client.get("/api/nodes", headers=VIEW).json()] == [node(1), node(2)]
    pools = client.get("/api/pools", headers=VIEW).json()
    assert [p["pool_id"] for p in pools] == [POOL] and pools[0]["primary"] == node(1)
    assert client.get(f"/api/pools/{POOL}", headers=VIEW).json()["backups"] == [node(2)]
    assert client.get("/api/pools/0x" + "00" * 32, headers=VIEW).status_code == 404
    assert client.get("/api/elections", headers=VIEW).json()[0]["validators"] == 2
    assert client.get("/api/transactions", headers=VIEW).json()[0]["tx_id"] == TX1
    assert client.get("/api/transactions?limit=0", headers=VIEW).json() == []
    assert client.get("/api/sync", headers=VIEW).json()["pools"][0]["acked_height"] == 4
    assert client.get("/api/suspicious", headers=VIEW).json()[0]["detail"] == "odd"
    assert client.get("/api/status", headers=VIEW).json()["nodes"] == 2


def test_read_routes_need_a_viewer_or_operator_token_and_not_the_node_token():
    client, _ = make()
    for path in ("/api/nodes", "/api/pools", f"/api/pools/{POOL}", "/api/elections", "/api/transactions", "/api/sync", "/api/suspicious"):
        assert client.get(path).status_code == 401, path
        assert client.get(path, headers=NODE).status_code == 401, path
        assert client.get(path, headers={"Authorization": "Bearer o-token"}).status_code in (200, 404), path


def test_a_bad_transactions_limit_is_422():
    client, _ = make()
    assert client.get("/api/transactions?limit=-1", headers=VIEW).status_code == 422
    assert client.get("/api/transactions?limit=5001", headers=VIEW).status_code == 422

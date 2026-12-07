"""Phase 6, task 4: testbench conditions, controls forwarded to the launcher, run recording (master 11.4, 11.5, 12)."""
import json
from pathlib import Path

import httpx
import pytest
from starlette.testclient import TestClient

from bitmesh_contracts.config import Mode, load_config
from dashboard.app import create_app
from dashboard.controls.runs import RunStore
from dashboard.controls.testbench import ControlClient
from dashboard.monitoring.central_client import CentralClient
from dashboard.monitoring.state import LiveState

from test_central_proxy import ADDR, ADMIN, StubCentral
from test_state import hb
from test_auth import TOKENS

CONFIG_DIR = Path(__file__).resolve().parents[2] / "config"
OPER = {"Authorization": "Bearer o-token"}
VIEW = {"Authorization": "Bearer v-token"}
NODE = {"Authorization": "Bearer n-token"}
NOW = [1_796_638_500_000]  # 2026-12-07T10:15:00Z
DEFAULT = {"central_reachable": {"*": True}, "delay_ms": 0, "jitter_ms": 0, "loss_pct": 0, "partitions": [], "battery": {}, "offline_nodes": []}


class Launcher:
    def __init__(self):
        self.calls: list[httpx.Request] = []
        self.status, self.body = 200, {"ok": True}
        self.down = False

    def __call__(self, request):
        self.calls.append(request)
        if self.down:
            raise httpx.ConnectError("no launcher", request=request)
        return httpx.Response(self.status, json=self.body)


def make(tmp_path, mode=Mode.TESTBENCH, launcher=None, central=None, run_dir=None, with_state=None):
    launcher, central = launcher or Launcher(), central or StubCentral()
    config = load_config(CONFIG_DIR, mode, None)
    state = with_state or LiveState(clock=lambda: NOW[0])
    runs = RunStore(run_dir or tmp_path / "runs", config, mode, clock=lambda: NOW[0])
    client = CentralClient("http://central.test", ADMIN, clock=lambda: NOW[0], transport=httpx.MockTransport(central))
    control = ControlClient("http://launcher.test", transport=httpx.MockTransport(launcher))
    app = create_app(config, mode, client, state, runs, tokens=TOKENS, control_client=control)
    return TestClient(app), runs, state, launcher, central


def put(client, body, headers=OPER):
    return client.put("/api/testbench/conditions", json=body, headers=headers)


@pytest.mark.parametrize("bad", [
    {"loss_pct": 101}, {"loss_pct": -1}, {"delay_ms": -5}, {"jitter_ms": "x"}, {"partitions": [1, 2]}, {"partitions": [["a"]]},
    {"battery": {"0": 101}}, {"battery": {"0": -1}}, {"offline_nodes": [-1]}, {"offline_nodes": "0"}, {"central_reachable": {"*": "yes"}},
    {"central_reachable": []}, {"unknown_key": 1}, {"delay_ms": True},
])
def test_invalid_conditions_are_422_and_change_nothing(tmp_path, bad):
    client, *_ = make(tmp_path)
    assert put(client, bad).status_code == 422
    assert client.get("/api/testbench/conditions", headers=OPER).json() == DEFAULT


def test_conditions_default_and_roundtrip_with_missing_parts_defaulting(tmp_path):
    client, *_ = make(tmp_path)
    assert client.get("/api/testbench/conditions", headers=OPER).json() == DEFAULT
    body = {"central_reachable": {"*": False, "3": True}, "delay_ms": 40, "loss_pct": 10, "partitions": [[0, 1], [2, 3]], "battery": {"2": 15}, "offline_nodes": [4]}
    r = put(client, body)
    assert r.status_code == 200
    want = {**DEFAULT, **body}
    assert r.json() == want and client.get("/api/testbench/conditions", headers=OPER).json() == want
    assert put(client, {}).json() == DEFAULT  # an empty document resets everything


def test_nodes_read_the_conditions_with_the_node_or_operator_token_and_only_the_operator_changes_them(tmp_path):
    client, *_ = make(tmp_path)
    assert client.get("/api/testbench/conditions", headers=NODE).status_code == 200
    assert client.get("/api/testbench/conditions", headers=VIEW).status_code == 401
    assert client.get("/api/testbench/conditions").status_code == 401
    assert put(client, {"delay_ms": 5}, NODE).status_code == 401
    assert put(client, {"delay_ms": 5}, VIEW).status_code == 401


def test_starting_a_run_creates_the_folder_and_its_files(tmp_path):
    runs_dir = tmp_path / "runs"
    launcher_folder = runs_dir / "20261207T101400Z"
    launcher_folder.mkdir(parents=True)
    (launcher_folder / "launcher.json").write_text(json.dumps({"started_ms": 1, "control_port": 8300, "nodes": []}))
    client, runs, *_ = make(tmp_path, run_dir=runs_dir)
    r = client.post("/api/testbench/runs", json={"action": "start", "label": "outage-1"}, headers=OPER)
    assert r.status_code == 200
    run = r.json()
    assert run["id"] == "20261207T101500Z-outage-1" and run["label"] == "outage-1" and run["started_ms"] == NOW[0] and run["stopped_ms"] is None
    folder = runs_dir / run["id"]
    for name in ("run.json", "config.json", "conditions.jsonl", "events.jsonl", "launcher.json"):
        assert (folder / name).exists(), name
    config = json.loads((folder / "config.json").read_text())
    assert config["mode"] == "testbench" and "block.interval_ms" in config["values"] and "overrides_applied" in config
    assert json.loads((folder / "launcher.json").read_text())["control_port"] == 8300
    first = json.loads((folder / "conditions.jsonl").read_text().splitlines()[0])
    assert first["conditions"] == DEFAULT and first["time_ms"] == NOW[0]  # the starting conditions are the first line
    assert runs.active() is True and client.get("/api/status", headers=VIEW).json()["run_active"] is True


def test_a_run_without_a_launcher_folder_still_starts(tmp_path):
    client, *_ = make(tmp_path)
    r = client.post("/api/testbench/runs", json={"action": "start"}, headers=OPER)
    assert r.status_code == 200 and r.json()["id"] == "20261207T101500Z"
    assert not (tmp_path / "runs" / r.json()["id"] / "launcher.json").exists()


def test_telemetry_is_recorded_only_while_a_run_is_active(tmp_path):
    client, runs, *_ = make(tmp_path)
    client.post("/api/telemetry", json=[hb(1)], headers=NODE)
    run = client.post("/api/testbench/runs", json={"action": "start", "label": "a"}, headers=OPER).json()
    client.post("/api/telemetry", json=[hb(2), hb(3)], headers=NODE)
    client.post("/api/testbench/runs", json={"action": "stop"}, headers=OPER)
    client.post("/api/telemetry", json=[hb(4)], headers=NODE)
    lines = (tmp_path / "runs" / run["id"] / "events.jsonl").read_text().splitlines()
    assert len(lines) == 2
    assert {json.loads(line)["node"] for line in lines} == {hb(2)["node"], hb(3)["node"]}


def test_condition_changes_are_recorded_in_order(tmp_path):
    client, *_ = make(tmp_path)
    run = client.post("/api/testbench/runs", json={"action": "start"}, headers=OPER).json()
    NOW[0] += 1_000
    put(client, {"delay_ms": 30})
    NOW[0] += 1_000
    put(client, {"loss_pct": 5, "offline_nodes": [1]})
    put(client, {"loss_pct": 500})  # refused: not recorded
    rows = [json.loads(line) for line in (tmp_path / "runs" / run["id"] / "conditions.jsonl").read_text().splitlines()]
    assert [r["conditions"]["delay_ms"] for r in rows] == [0, 30, 0]
    assert rows[2]["conditions"]["loss_pct"] == 5 and rows[2]["conditions"]["offline_nodes"] == [1]
    assert [r["time_ms"] for r in rows] == sorted(r["time_ms"] for r in rows) and len(rows) == 3


def test_run_start_stop_rules_and_the_run_read_route(tmp_path):
    client, *_ = make(tmp_path)
    assert client.post("/api/testbench/runs", json={"action": "stop"}, headers=OPER).status_code == 409
    run = client.post("/api/testbench/runs", json={"action": "start", "label": "x"}, headers=OPER).json()
    assert client.post("/api/testbench/runs", json={"action": "start"}, headers=OPER).status_code == 409
    client.post("/api/telemetry", json=[hb(1)], headers=NODE)
    NOW[0] += 5_000
    stopped = client.post("/api/testbench/runs", json={"action": "stop"}, headers=OPER).json()
    assert stopped["id"] == run["id"] and stopped["stopped_ms"] == NOW[0]
    seen = client.get(f"/api/testbench/runs/{run['id']}", headers=OPER).json()
    assert seen["stopped_ms"] == NOW[0] and seen["events"] == 1 and seen["conditions_recorded"] == 1 and seen["active"] is False
    assert client.get("/api/testbench/runs/nothing", headers=OPER).status_code == 404
    assert client.get("/api/testbench/runs/..%2Fetc", headers=OPER).status_code in (404, 422)
    assert client.post("/api/testbench/runs", json={"action": "pause"}, headers=OPER).status_code == 422


@pytest.mark.parametrize("label", ["../evil", "a b", "x" * 41, "a/b", "ü"])
def test_a_label_that_is_not_a_plain_name_is_422(tmp_path, label):
    client, *_ = make(tmp_path)
    assert client.post("/api/testbench/runs", json={"action": "start", "label": label}, headers=OPER).status_code == 422
    assert not (tmp_path / "runs").exists() or list((tmp_path / "runs").iterdir()) == []


def test_a_restarted_dashboard_rebuilds_its_state_from_the_open_run(tmp_path):
    client, runs, state, *_ = make(tmp_path)
    run = client.post("/api/testbench/runs", json={"action": "start", "label": "r"}, headers=OPER).json()
    client.post("/api/telemetry", json=[hb(1, roles=("primary",)), hb(2, roles=("backup",))], headers=NODE)
    put(client, {"delay_ms": 70})
    # the service restarts: new objects over the same folder
    state2 = LiveState(clock=lambda: NOW[0])
    client2, runs2, *_ = make(tmp_path, with_state=state2)
    assert runs2.active() is True and state2.counts() == (2, 1)
    assert state2.pools()[0]["primary"] == hb(1)["node"]
    assert client2.get("/api/testbench/conditions", headers=OPER).json()["delay_ms"] == 70  # the last recorded conditions come back too
    client2.post("/api/telemetry", json=[hb(3)], headers=NODE)
    assert len((tmp_path / "runs" / run["id"] / "events.jsonl").read_text().splitlines()) == 3  # no event was written twice
    assert client2.post("/api/testbench/runs", json={"action": "stop"}, headers=OPER).json()["id"] == run["id"]


def test_a_stopped_run_is_not_reopened_after_a_restart(tmp_path):
    client, *_ = make(tmp_path)
    client.post("/api/testbench/runs", json={"action": "start"}, headers=OPER)
    client.post("/api/testbench/runs", json={"action": "stop"}, headers=OPER)
    _, runs2, state2, *_ = make(tmp_path)
    assert runs2.active() is False and state2.counts() == (0, 0)


@pytest.mark.parametrize("path,upstream", [("transactions", "/sim/tx"), ("load", "/sim/load"), ("attack", "/sim/attack")])
def test_controls_are_forwarded_to_the_launcher_and_its_answer_is_returned(tmp_path, path, upstream):
    client, _, _, launcher, _ = make(tmp_path)
    body = {"transactions": {"from": 0, "to": 1, "amount": 5}, "load": {"tps": 2.5, "seconds": 10}, "attack": {"kind": "replay", "from": 0, "to": 1}}[path]
    launcher.body = {"approved": True, "seq": 1}
    r = client.post(f"/api/testbench/{path}", json=body, headers=OPER)
    assert r.status_code == 200 and r.json() == {"approved": True, "seq": 1}
    assert launcher.calls[-1].url.path == upstream and json.loads(launcher.calls[-1].content) == body
    assert client.post(f"/api/testbench/{path}", json=body, headers=VIEW).status_code == 401


def test_launcher_refusals_pass_through_with_their_reason_and_a_missing_launcher_is_503(tmp_path):
    client, _, _, launcher, _ = make(tmp_path)
    launcher.status, launcher.body = 409, {"error": "a load run is already going"}
    r = client.post("/api/testbench/load", json={"tps": 1, "seconds": 5}, headers=OPER)
    assert r.status_code == 409 and r.json() == {"detail": "a load run is already going"}
    launcher.down = True
    r = client.post("/api/testbench/transactions", json={"from": 0, "to": 1, "amount": 1}, headers=OPER)
    assert r.status_code == 503 and r.json() == {"detail": "launcher unreachable"}


@pytest.mark.parametrize("path,body", [
    ("transactions", {"from": 0, "to": 1}), ("transactions", {"from": -1, "to": 1, "amount": 5}), ("transactions", {"from": 0, "to": 1, "amount": 0}),
    ("load", {"tps": 0, "seconds": 5}), ("load", {"tps": 1}), ("attack", {"kind": "rm -rf", "from": 0, "to": 1}),
])
def test_bad_control_bodies_are_422_and_never_forwarded(tmp_path, path, body):
    client, _, _, launcher, _ = make(tmp_path)
    assert client.post(f"/api/testbench/{path}", json=body, headers=OPER).status_code == 422
    assert launcher.calls == []


def test_credit_is_forwarded_to_central(tmp_path):
    client, _, _, _, central = make(tmp_path)
    r = client.post("/api/testbench/credit", json={"address": ADDR, "amount": 5}, headers=OPER)
    assert r.status_code == 200 and r.json() == {"address": ADDR, "balance": 5}
    assert json.loads(central.calls[-1].content) == {"address": ADDR, "amount": 5}
    assert client.post("/api/testbench/credit", json={"address": ADDR, "amount": 0}, headers=OPER).status_code == 422
    central.down = True
    assert client.post("/api/testbench/credit", json={"address": ADDR, "amount": 5}, headers=OPER).status_code == 503


def test_every_testbench_route_is_403_in_production(tmp_path):
    client, runs, *_ = make(tmp_path, mode=Mode.PRODUCTION)
    for method, path in [("get", "/api/testbench/conditions"), ("put", "/api/testbench/conditions"), ("post", "/api/testbench/transactions"),
                         ("post", "/api/testbench/load"), ("post", "/api/testbench/attack"), ("post", "/api/testbench/credit"),
                         ("post", "/api/testbench/runs"), ("get", "/api/testbench/runs/x")]:
        r = getattr(client, method)(path, headers=OPER)
        assert (r.status_code, r.json()["detail"]) == (403, "not_testbench"), path
    assert runs.active() is False and not (tmp_path / "runs").exists()

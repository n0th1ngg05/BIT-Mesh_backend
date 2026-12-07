"""Phase 6, task 5: WebSocket /api/live (snapshot first, then coalesced diffs at most every 250 ms) and the service entry point."""
import json
from pathlib import Path

import pytest
from starlette.testclient import TestClient
from starlette.websockets import WebSocketDisconnect

from bitmesh_contracts.config import Mode, load_config
from dashboard.app import build_from_env, create_app
from dashboard.monitoring.live import LIVE_INTERVAL_S, SECTIONS, LiveHub
from dashboard.monitoring.state import LiveState

from test_state import ev, hb, node
from test_auth import TOKENS

CONFIG_DIR = Path(__file__).resolve().parents[2] / "config"


class Central:
    def reachable(self):
        return True


class Runs:
    def active(self):
        return False


def make(state=None):
    state = state or LiveState(clock=lambda: 5_000)
    config = load_config(CONFIG_DIR, Mode.TESTBENCH, None)
    app = create_app(config, Mode.TESTBENCH, Central(), state, Runs(), tokens=TOKENS, control_client=object())
    return app, state


def test_the_interval_is_a_quarter_second_and_the_sections_are_the_ones_the_frontend_shows():
    assert LIVE_INTERVAL_S == 0.25
    assert SECTIONS == ("status", "nodes", "pools", "elections", "transactions", "sync", "suspicious")


def test_the_snapshot_has_every_section_and_a_burst_of_events_gives_one_diff_per_changed_section():
    app, state = make()
    hub = LiveHub(app)
    snapshot, last = hub.snapshot()
    assert [m["section"] for m in snapshot] == list(SECTIONS) and all(m["type"] == "snapshot" for m in snapshot)
    assert hub.diff(last) == ([], last)  # nothing happened: nothing is sent
    for i in range(100):  # 100 events inside one interval
        state.apply(hb(i % 50 + 1, time_ms=1_000 + i))
    messages, last = hub.diff(last)
    by_section = {m["section"]: m for m in messages}
    assert len(messages) == len(by_section)  # one message per section
    assert {m["type"] for m in messages} == {"diff"}
    assert set(by_section) == {"status", "nodes", "pools"}  # only what changed
    assert len(by_section["nodes"]["data"]) == 50 and by_section["status"]["data"]["nodes"] == 50
    assert hub.diff(last) == ([], last)


def test_a_node_that_goes_silent_shows_up_in_the_next_diff_without_any_event():
    now = [5_000]
    app, state = make(LiveState(clock=lambda: now[0]))
    state.apply(hb(1))
    hub = LiveHub(app)
    _, last = hub.snapshot()
    now[0] = 20_000
    messages, _ = hub.diff(last)
    assert [m["section"] for m in messages] == ["nodes"] and messages[0]["data"][0]["status"] == "unreachable"


def test_a_diff_carries_the_whole_new_data_of_its_section():
    app, state = make()
    state.apply(hb(1))
    hub = LiveHub(app)
    _, last = hub.snapshot()
    state.apply(ev(1, {"kind": "suspicious", "detail": "x"}, time_ms=2_000))
    messages, _ = hub.diff(last)
    suspicious = next(m for m in messages if m["section"] == "suspicious")
    assert suspicious["data"] == state.suspicious()  # the same document the REST route gives


def test_the_socket_sends_the_snapshot_first_then_a_diff_after_a_change():
    app, state = make()
    state.apply(hb(1))
    with TestClient(app).websocket_connect("/api/live?token=v-token") as ws:
        first = [ws.receive_json() for _ in SECTIONS]
        assert [m["type"] for m in first] == ["snapshot"] * len(SECTIONS) and [m["section"] for m in first] == list(SECTIONS)
        assert first[1]["data"][0]["node"] == node(1)
        state.apply(hb(2, time_ms=2_000))
        got = {}
        while "nodes" not in got:
            m = ws.receive_json()
            assert m["type"] == "diff"
            got[m["section"]] = m
        assert [n["node"] for n in got["nodes"]["data"]] == [node(1), node(2)]


def test_the_operator_token_is_accepted_and_others_are_refused():
    app, _ = make()
    client = TestClient(app)
    with client.websocket_connect("/api/live?token=o-token") as ws:
        assert ws.receive_json()["type"] == "snapshot"
    for query in ("", "?token=wrong", "?token=n-token"):
        with pytest.raises(WebSocketDisconnect):
            with client.websocket_connect("/api/live" + query):
                pass


def test_the_service_cannot_start_without_its_tokens_or_with_a_bad_mode(tmp_path):
    base = {"BITMESH_CENTRAL_ADMIN_TOKEN": "a", "BITMESH_RUN_DIR": str(tmp_path), "BITMESH_CONFIG_DIR": str(CONFIG_DIR), "BITMESH_MODE": "testbench"}
    tokens = {"BITMESH_VIEWER_TOKEN": "v", "BITMESH_OPERATOR_TOKEN": "o", "BITMESH_NODE_TOKEN": "n"}
    assert build_from_env({**base, **tokens}) is not None
    for missing in (*tokens, "BITMESH_CENTRAL_ADMIN_TOKEN"):
        env = {**base, **tokens}
        del env[missing]
        with pytest.raises(SystemExit, match=missing):
            build_from_env(env)
    with pytest.raises(SystemExit):
        build_from_env({**base, **tokens, "BITMESH_MODE": "staging"})
    with pytest.raises(SystemExit, match="different"):
        build_from_env({**base, **tokens, "BITMESH_NODE_TOKEN": "v"})


def test_the_service_built_from_the_environment_answers_status(tmp_path):
    env = {"BITMESH_CENTRAL_ADMIN_TOKEN": "a", "BITMESH_RUN_DIR": str(tmp_path), "BITMESH_CONFIG_DIR": str(CONFIG_DIR), "BITMESH_MODE": "production",
           "BITMESH_VIEWER_TOKEN": "v", "BITMESH_OPERATOR_TOKEN": "o", "BITMESH_NODE_TOKEN": "n", "BITMESH_CENTRAL_URL": "http://127.0.0.1:9"}
    client = TestClient(build_from_env(env))
    body = client.get("/api/status", headers={"Authorization": "Bearer v"}).json()
    assert body == {"mode": "production", "nodes": 0, "pools": 0, "central_reachable": None, "run_active": False}
    assert client.get("/api/central/status", headers={"Authorization": "Bearer v"}).json()["reachable"] is False  # nothing listens on port 9

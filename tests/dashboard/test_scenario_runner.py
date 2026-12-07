"""Phase 7, task 2: scenario validation and the runner, against a fake dashboard API (plan 07-evaluation task 2)."""
import json
from pathlib import Path

import httpx
import pytest

from dashboard.controls.scenarios.runner import ApiProblem, DashboardApi, ScenarioError, ScenarioRunner, load_scenario, run_scenario_cli

TX = "0x" + "11" * 32


def scenario(**kw) -> dict:
    base = {"name": "demo", "nodes": 10, "steps": [{"at_s": 0, "action": "tx", "args": {"from": 0, "to": 1, "amount": 5}}]}
    base.update(kw)
    return base


class Clock:
    def __init__(self):
        self.t = 0.0
        self.interrupt_at: float | None = None

    def now(self) -> float:
        return self.t

    def sleep(self, s: float) -> None:
        self.t += s
        if self.interrupt_at is not None and self.t >= self.interrupt_at:
            raise KeyboardInterrupt


class FakeApi:
    """Stands in for DashboardApi: records every call with the fake time and writes the run folder the real service would."""

    def __init__(self, run_dir: Path, clock: Clock, nodes=10, mode="testbench", run_active=False, overrides=None):
        self.run_dir, self.clock = run_dir, clock
        self.calls: list[tuple[float, str, dict]] = []
        self.node_list = [{"node": "0x" + f"{i:02x}" * 20, "status": "online", "mode": "CENTRAL", "pool_id": None} for i in range(nodes)]
        self.mode, self.run_active, self.overrides = mode, run_active, overrides or {}
        self.cond = {"central_reachable": {"*": True}, "delay_ms": 0, "jitter_ms": 0, "loss_pct": 0, "partitions": [], "battery": {}, "offline_nodes": []}
        self.pools_seq: list[list[dict]] = []
        self.transactions_seq: list[list[dict]] = []
        self.fail_on: str | None = None
        self.reviews_error: ApiProblem | None = None
        self.events: list[dict] = []
        self.run_id: str | None = None
        self.with_launcher_file = True

    def _log(self, name, **args):
        self.calls.append((self.clock.t, name, args))
        if self.fail_on == name:
            raise ApiProblem(503, "launcher unreachable")

    def status(self):
        self._log("status")
        return {"mode": self.mode, "nodes": len(self.node_list), "pools": 0, "central_reachable": True, "run_active": self.run_active}

    def nodes(self):
        self._log("nodes")
        return self.node_list

    def pools(self):
        self._log("pools")
        return self.pools_seq.pop(0) if len(self.pools_seq) > 1 else (self.pools_seq[0] if self.pools_seq else [])

    def transactions(self, limit=5000):
        self._log("transactions", limit=limit)
        return self.transactions_seq.pop(0) if len(self.transactions_seq) > 1 else (self.transactions_seq[0] if self.transactions_seq else [])

    def conditions(self):
        self._log("conditions")
        return json.loads(json.dumps(self.cond))

    def put_conditions(self, doc):
        self._log("put_conditions", doc=doc)
        self.cond = doc

    def tx(self, from_, to, amount):
        self._log("tx", **{"from": from_, "to": to, "amount": amount})

    def load(self, tps, seconds):
        self._log("load", tps=tps, seconds=seconds)

    def attack(self, kind, from_, to):
        self._log("attack", kind=kind, **{"from": from_, "to": to})

    def credit(self, address, amount):
        self._log("credit", address=address, amount=amount)

    def reviews(self):
        self._log("reviews")
        if self.reviews_error:
            raise self.reviews_error
        return [{"id": 1}, {"id": 2}]

    def start_run(self, label):
        self._log("start_run", label=label)
        self.run_id = "20261208T020000Z" + (f"-{label}" if label else "")
        folder = self.run_dir / self.run_id
        folder.mkdir()
        (folder / "config.json").write_text(json.dumps({"mode": "testbench", "values": {"performance.target_latency_ms": 200, "performance.max_bandwidth_mbps": 10}, "overrides_applied": self.overrides, "warnings": []}))
        (folder / "conditions.jsonl").write_text(json.dumps({"time_ms": 0, "conditions": self.cond}) + "\n")
        (folder / "events.jsonl").write_text("".join(json.dumps(e) + "\n" for e in self.events))
        if self.with_launcher_file:
            (folder / "launcher.json").write_text(json.dumps({"started_ms": 0, "control_port": 8300, "nodes": [{"index": i, "address": n["node"], "port": 9000 + i} for i, n in enumerate(self.node_list)]}))
        self._meta(folder, None)
        return {"id": self.run_id}

    def stop_run(self):
        self._log("stop_run")
        self._meta(self.run_dir / self.run_id, 5000)
        return {"id": self.run_id}

    def _meta(self, folder, stopped):
        (folder / "run.json").write_text(json.dumps({"id": folder.name, "label": "", "mode": "testbench", "started_ms": 0, "stopped_ms": stopped}))

    def names(self):
        return [c[1] for c in self.calls]


@pytest.fixture
def env(tmp_path):
    clock = Clock()
    api = FakeApi(tmp_path, clock)
    runner = ScenarioRunner(api, tmp_path, clock=clock.now, sleep=clock.sleep)
    return clock, api, runner


# ---------- validation ----------
def test_a_minimal_valid_scenario_loads():
    assert load_scenario(scenario())["name"] == "demo"


@pytest.mark.parametrize("bad", [
    {"nodes": 10, "steps": []},                                                    # no name, no steps
    scenario(steps=[]),                                                            # no steps
    scenario(name="has space"),
    scenario(extra=1),
    scenario(steps=[{"at_s": 0, "action": "explode", "args": {}}]),
    scenario(steps=[{"at_s": -1, "action": "tx", "args": {"from": 0, "to": 1, "amount": 1}}]),
    scenario(steps=[{"at_s": 0, "action": "tx", "args": {"from": 0, "to": 1}}]),   # no amount
    scenario(steps=[{"at_s": 0, "action": "tx", "args": {"from": 0, "to": 1, "amount": 0}}]),
    scenario(steps=[{"at_s": 0, "action": "load", "args": {"tps": 0, "seconds": 5}}]),
    scenario(steps=[{"at_s": 0, "action": "wait_for", "args": {"condition": "pool_formed"}}]),   # no timeout_s
    scenario(steps=[{"at_s": 0, "action": "wait_for", "args": {"condition": "soon", "timeout_s": 5}}]),
    scenario(steps=[{"at_s": 0, "action": "conditions", "args": {"loss_pct": 101}}]),
    scenario(steps=[{"at_s": 0, "action": "conditions", "args": {"mystery": 1}}]),
    scenario(steps=[{"at_s": 0, "action": "attack", "args": {"kind": "bribe", "from": 0, "to": 1}}]),
    scenario(expect={"rejected_reason_counts": {"bad_h2": "lots"}}),
    scenario(expect={"rejected_reason_counts": {"not_a_reason": ">=1"}}),
    scenario(expect={"latency": "<200"}),
])
def test_invalid_scenarios_are_refused_with_the_problem_named(bad):
    with pytest.raises(ScenarioError) as e:
        load_scenario(bad)
    assert str(e.value)


@pytest.mark.parametrize("step", [
    {"at_s": 0, "action": "tx", "args": {"from": 0, "to": 12, "amount": 1}},
    {"at_s": 0, "action": "kill_node", "args": {"node": 12}},
    {"at_s": 0, "action": "restore_node", "args": {"node": 10}},
    {"at_s": 0, "action": "attack", "args": {"kind": "replay", "from": 12, "to": 0}},
    {"at_s": 0, "action": "conditions", "args": {"offline_nodes": [12]}},
    {"at_s": 0, "action": "conditions", "args": {"battery": {"12": 5}}},
    {"at_s": 0, "action": "conditions", "args": {"central_reachable": {"12": False}}},
    {"at_s": 0, "action": "conditions", "args": {"partitions": [[0, 1], [2, 12]]}},
])
def test_a_node_index_outside_the_scenario_is_refused_before_anything_starts(env, step):
    clock, api, runner = env
    with pytest.raises(ScenarioError, match="12|10"):
        runner.run(scenario(steps=[step]))
    assert api.calls == []


def test_node_indexes_below_the_node_count_are_accepted():
    load_scenario(scenario(steps=[{"at_s": 0, "action": "conditions", "args": {"offline_nodes": [9], "battery": {"0": 20}, "central_reachable": {"*": False, "3": True}, "partitions": [[0, 1], [2, 9]]}}]))


# ---------- checks before the run ----------
def test_the_launcher_must_have_the_scenario_node_count(env):
    clock, api, runner = env
    api.node_list = api.node_list[:7]
    with pytest.raises(ScenarioError, match="7"):
        runner.run(scenario())
    assert "start_run" not in api.names()


def test_nodes_that_left_are_not_counted(env):
    clock, api, runner = env
    api.node_list[0]["status"] = "left"
    with pytest.raises(ScenarioError, match="9"):
        runner.run(scenario())


def test_a_production_service_or_an_active_run_stops_the_scenario_before_it_starts(tmp_path):
    for kw, text in (({"mode": "production"}, "testbench"), ({"run_active": True}, "already")):
        clock = Clock()
        api = FakeApi(tmp_path, clock, **kw)
        with pytest.raises(ScenarioError, match=text):
            ScenarioRunner(api, tmp_path, clock=clock.now, sleep=clock.sleep).run(scenario())
        assert "start_run" not in api.names()


# ---------- steps and their timing ----------
def test_steps_run_at_their_time_after_the_run_starts(env):
    clock, api, runner = env
    sc = scenario(steps=[{"at_s": 12, "action": "tx", "args": {"from": 0, "to": 1, "amount": 3}},
                         {"at_s": 0, "action": "load", "args": {"tps": 2, "seconds": 5}},
                         {"at_s": 5, "action": "credit", "args": {"address": "0x" + "ab" * 20, "amount": 9}}])
    result = runner.run(sc, label="timing")
    when = {name: t for t, name, _ in api.calls if name in ("load", "credit", "tx")}
    assert when == {"load": 0.0, "credit": 5.0, "tx": 12.0}
    assert api.names()[:3] == ["status", "nodes", "start_run"] and "stop_run" in api.names()
    assert result.status == "complete" and result.run_id == "20261208T020000Z-timing"


def test_the_run_is_labelled_with_the_scenario_name_by_default(env):
    clock, api, runner = env
    runner.run(scenario(name="outage-formation"))
    assert next(a for _, n, a in api.calls if n == "start_run") == {"label": "outage-formation"}


def test_conditions_steps_change_only_the_named_parts(env):
    clock, api, runner = env
    runner.run(scenario(steps=[{"at_s": 0, "action": "conditions", "args": {"central_reachable": {"*": False}, "delay_ms": 80}}]))
    put = next(a["doc"] for _, n, a in api.calls if n == "put_conditions")
    assert put["central_reachable"] == {"*": False} and put["delay_ms"] == 80 and put["loss_pct"] == 0 and put["offline_nodes"] == []


def test_kill_and_restore_node_use_offline_nodes_and_keep_the_rest(env):
    clock, api, runner = env
    api.cond["offline_nodes"] = [4]
    runner.run(scenario(steps=[{"at_s": 0, "action": "kill_node", "args": {"node": 2}}, {"at_s": 1, "action": "kill_node", "args": {"node": 2}},
                               {"at_s": 2, "action": "restore_node", "args": {"node": 4}}]))
    docs = [a["doc"]["offline_nodes"] for _, n, a in api.calls if n == "put_conditions"]
    assert docs == [[2, 4], [2, 4], [2]]


def test_attack_step_is_forwarded(env):
    clock, api, runner = env
    runner.run(scenario(steps=[{"at_s": 0, "action": "attack", "args": {"kind": "tamper_h2", "from": 1, "to": 2}}]))
    assert next(a for _, n, a in api.calls if n == "attack") == {"kind": "tamper_h2", "from": 1, "to": 2}


def test_steps_after_a_wait_are_timed_from_the_end_of_the_wait(env):
    clock, api, runner = env
    api.transactions_seq = [[{"approved": True}], [{"approved": True}, {"approved": True}], [{"approved": True}] * 3]
    runner.run(scenario(steps=[{"at_s": 0, "action": "wait_for", "args": {"condition": "decided >= 3", "timeout_s": 30, "poll_s": 1}},
                               {"at_s": 5, "action": "load", "args": {"tps": 1, "seconds": 2}},
                               {"at_s": 1, "action": "tx", "args": {"from": 0, "to": 1, "amount": 1}}]))
    when = {name: t for t, name, _ in api.calls if name in ("load", "tx")}
    assert when == {"tx": 3.0, "load": 7.0}      # the wait ended at 2.0; the later steps run in at_s order after it


def test_a_wait_runs_after_the_steps_listed_before_it_whatever_their_times(env):
    clock, api, runner = env
    runner.run(scenario(steps=[{"at_s": 4, "action": "tx", "args": {"from": 0, "to": 1, "amount": 1}},
                               {"at_s": 0, "action": "wait_for", "args": {"condition": "all_central", "timeout_s": 5}},
                               {"at_s": 0, "action": "load", "args": {"tps": 1, "seconds": 2}}]))
    order = [n for n in api.names() if n in ("tx", "load")]
    assert order == ["tx", "load"] and next(t for t, n, _ in api.calls if n == "load") == 4.0


def pool(api, primary=None, validators=()):
    a = lambda i: api.node_list[i]["node"]
    return {"pool_id": "0x" + "cd" * 32, "active": True, "primary": a(primary) if primary is not None else None, "validators": [a(i) for i in validators]}


def offline_docs(api):
    return [a["doc"]["offline_nodes"] for _, n, a in api.calls if n == "put_conditions"]


def test_kill_node_can_name_the_primary(env):
    clock, api, runner = env
    api.pools_seq = [[pool(api, primary=3, validators=[1, 2])]]
    runner.run(scenario(steps=[{"at_s": 0, "action": "kill_node", "args": {"role": "primary"}}]))
    assert offline_docs(api) == [[3]]


def test_kill_validators_by_percent_counts_the_ones_already_offline(env):
    clock, api, runner = env
    api.pools_seq = [[pool(api, primary=9, validators=range(10))]]
    runner.run(scenario(steps=[{"at_s": 0, "action": "kill_node", "args": {"role": "validator", "percent": 29}},
                               {"at_s": 1, "action": "kill_node", "args": {"role": "validator", "percent": 40}}]))
    assert offline_docs(api) == [[0, 1], [0, 1, 2, 3]]   # 29 % of 10 is 2 (never more than asked), then 40 % in all is 4


def test_killing_by_role_without_a_pool_ends_the_scenario_incomplete(env):
    clock, api, runner = env
    api.pools_seq = [[]]
    result = runner.run(scenario(steps=[{"at_s": 0, "action": "kill_node", "args": {"role": "primary"}}]))
    assert result.status == "incomplete" and "no active pool" in result.reason and offline_docs(api) == []


def test_killing_by_role_needs_the_launcher_file_of_the_run(env):
    clock, api, runner = env
    api.with_launcher_file = False
    api.pools_seq = [[pool(api, primary=3)]]
    result = runner.run(scenario(steps=[{"at_s": 0, "action": "kill_node", "args": {"role": "primary"}}]))
    assert result.status == "incomplete" and "launcher.json" in result.reason


def test_restore_all_nodes(env):
    clock, api, runner = env
    api.cond["offline_nodes"] = [1, 5, 7]
    runner.run(scenario(steps=[{"at_s": 0, "action": "restore_node", "args": {"role": "all"}}]))
    assert offline_docs(api) == [[]]


@pytest.mark.parametrize("action,args,ok", [
    ("kill_node", {"role": "primary"}, True), ("kill_node", {"role": "validator", "percent": 29}, True), ("kill_node", {"node": 3}, True),
    ("kill_node", {"role": "validator"}, False), ("kill_node", {"role": "validator", "percent": 0}, False), ("kill_node", {"role": "primary", "percent": 5}, False),
    ("kill_node", {"role": "relayer"}, False), ("kill_node", {}, False), ("restore_node", {"role": "all"}, True), ("restore_node", {"node": 1, "role": "all"}, False),
])
def test_kill_and_restore_argument_forms(action, args, ok):
    sc = scenario(steps=[{"at_s": 0, "action": action, "args": args}])
    if ok:
        load_scenario(sc)
    else:
        with pytest.raises(ScenarioError):
            load_scenario(sc)


# ---------- wait_for ----------
def test_wait_for_pool_formed_polls_until_every_online_node_is_in_a_pool(env):
    clock, api, runner = env
    pooled = [{"pool_id": "0x" + "cd" * 32, "active": True}]
    api.pools_seq = [[], [], pooled]
    states = iter([False, False, True])
    orig = api.nodes
    def nodes():
        orig()
        ok = next(states, True)
        return [dict(n, pool_id="0x" + "cd" * 32 if ok else None) for n in api.node_list]
    api.nodes = nodes
    result = runner.run(scenario(steps=[{"at_s": 0, "action": "wait_for", "args": {"condition": "pool_formed", "timeout_s": 30, "poll_s": 2}},
                                        {"at_s": 0, "action": "tx", "args": {"from": 0, "to": 1, "amount": 1}}]))
    assert result.status == "complete"
    assert next(t for t, n, _ in api.calls if n == "tx") >= 4.0


def test_wait_for_all_central(env):
    clock, api, runner = env
    runner.run(scenario(steps=[{"at_s": 0, "action": "wait_for", "args": {"condition": "all_central", "timeout_s": 10}}]))
    assert next(t for t, n, _ in api.calls if n == "stop_run") == 0.0   # every node was in CENTRAL already


def test_wait_for_decided_counts_decided_transactions(env):
    clock, api, runner = env
    api.transactions_seq = [[{"approved": True}], [{"approved": True}, {"approved": None}], [{"approved": True}, {"approved": False}, {"approved": True}]]
    result = runner.run(scenario(steps=[{"at_s": 0, "action": "wait_for", "args": {"condition": "decided >= 3", "timeout_s": 30, "poll_s": 1}}]))
    assert result.status == "complete" and clock.t == 2.0


def test_a_wait_that_times_out_ends_the_scenario_as_incomplete_with_a_report(env):
    clock, api, runner = env
    api.pools_seq = [[]]
    result = runner.run(scenario(steps=[{"at_s": 0, "action": "wait_for", "args": {"condition": "pool_formed", "timeout_s": 5, "poll_s": 1}},
                                        {"at_s": 0, "action": "tx", "args": {"from": 0, "to": 1, "amount": 1}}]))
    assert result.status == "incomplete" and "pool_formed" in result.reason and "timed out" in result.reason
    assert "tx" not in api.names() and "stop_run" in api.names()


# ---------- abort, report, metrics ----------
def test_an_api_error_ends_the_scenario_incomplete_but_the_run_is_stopped_and_reported(env, tmp_path):
    clock, api, runner = env
    api.fail_on = "tx"
    result = runner.run(scenario(steps=[{"at_s": 0, "action": "tx", "args": {"from": 0, "to": 1, "amount": 1}}, {"at_s": 1, "action": "load", "args": {"tps": 1, "seconds": 1}}]))
    assert result.status == "incomplete" and "launcher unreachable" in result.reason
    assert "load" not in api.names() and "stop_run" in api.names()
    folder = tmp_path / result.run_id
    text = (folder / "report.md").read_text()
    assert "incomplete" in text.lower() and "launcher unreachable" in text
    assert json.loads((folder / "metrics.json").read_text())["run_id"] == result.run_id


def test_an_interrupt_still_writes_the_report(env, tmp_path):
    clock, api, runner = env
    clock.interrupt_at = 3.0
    sc = scenario(steps=[{"at_s": 0, "action": "tx", "args": {"from": 0, "to": 1, "amount": 1}}, {"at_s": 10, "action": "tx", "args": {"from": 0, "to": 1, "amount": 1}}])
    result = runner.run(sc)
    assert result.status == "incomplete" and "interrupted" in result.reason
    assert "incomplete" in (tmp_path / result.run_id / "report.md").read_text().lower()


def test_report_states_conditions_overrides_and_targets_without_pass_fail_on_performance(tmp_path):
    clock = Clock()
    api = FakeApi(tmp_path, clock, overrides={"pool.gather_window_seconds": 20})
    api.events = [{"node": "0x" + "01" * 20, "time_ms": 1000, "mode": "POOLED", "roles": ["primary"], "pool_id": None, "central_reachable": False, "peers": 3, "battery_pct": 90,
                   "bytes_sent": 0, "bytes_received": 0, "event": {"kind": "tx_decided", "tx_id": TX, "approved": True, "reason": 0, "latency_ms": 450.0, "yes": 4, "no": 0}}]
    result = ScenarioRunner(api, tmp_path, clock=clock.now, sleep=clock.sleep).run(scenario(overrides={"pool.gather_window_seconds": 20}))
    text = (tmp_path / result.run_id / "report.md").read_text()
    assert "pool.gather_window_seconds" in text and "450" in text and "target" in text.lower() and "200" in text
    assert "PASS" not in text and "FAIL" not in text


def test_overrides_the_running_services_do_not_have_are_reported(env, tmp_path):
    clock, api, runner = env
    result = runner.run(scenario(overrides={"pool.gather_window_seconds": 20}))
    assert any("pool.gather_window_seconds" in w for w in result.warnings)
    assert "pool.gather_window_seconds" in (tmp_path / result.run_id / "report.md").read_text()


def test_security_expectations_are_checked_and_shown_as_pass_or_fail(tmp_path):
    def run_with(counts_event_reasons, expect):
        clock = Clock()
        sub = tmp_path / str(len(list(tmp_path.iterdir())))
        sub.mkdir()
        api = FakeApi(sub, clock)
        api.events = [{"node": "0x" + "01" * 20, "time_ms": 1000 + i, "mode": "POOLED", "roles": ["primary"], "pool_id": None, "central_reachable": False, "peers": 3, "battery_pct": 90,
                       "bytes_sent": 0, "bytes_received": 0, "event": {"kind": "tx_decided", "tx_id": "0x" + f"{i:064x}", "approved": False, "reason": r, "latency_ms": 5.0, "yes": 0, "no": 4}} for i, r in enumerate(counts_event_reasons)]
        result = ScenarioRunner(api, sub, clock=clock.now, sleep=clock.sleep).run(scenario(expect=expect))
        return result, (sub / result.run_id / "report.md").read_text()

    ok, text = run_with([2, 2, 3], {"rejected_reason_counts": {"bad_h2": ">=1", "bad_h1": "==1", "bad_nonce": "==0"}})
    assert ok.expectations_ok is True and ok.expectations == [{"check": "rejected_reason_counts.bad_h2", "wanted": ">=1", "got": 2, "ok": True},
                                                              {"check": "rejected_reason_counts.bad_h1", "wanted": "==1", "got": 1, "ok": True},
                                                              {"check": "rejected_reason_counts.bad_nonce", "wanted": "==0", "got": 0, "ok": True}]
    assert "PASS" in text
    bad, text = run_with([], {"rejected_reason_counts": {"bad_h2": ">=1"}})
    assert bad.expectations_ok is False and bad.status == "complete" and "FAIL" in text


def test_settlement_is_written_from_the_reviews_when_central_answers(env, tmp_path):
    clock, api, runner = env
    result = runner.run(scenario())
    assert json.loads((tmp_path / result.run_id / "settlement.json").read_text()) == {"flagged": 2, "settled": None, "source": "GET /api/reviews at the end of the run"}


def test_no_settlement_file_when_central_is_unreachable(env, tmp_path):
    clock, api, runner = env
    api.reviews_error = ApiProblem(503, "central unreachable")
    result = runner.run(scenario())
    assert not (tmp_path / result.run_id / "settlement.json").exists() and result.status == "complete"


# ---------- the real HTTP client ----------
def test_dashboard_api_sends_the_token_and_turns_error_answers_into_api_problems():
    seen = []
    def handler(request: httpx.Request) -> httpx.Response:
        seen.append((request.method, request.url.path, request.headers.get("authorization"), request.content))
        if request.url.path == "/api/testbench/transactions":
            return httpx.Response(503, json={"detail": "launcher unreachable"})
        return httpx.Response(200, json={"mode": "testbench"})
    api = DashboardApi("http://dash", "tok", transport=httpx.MockTransport(handler))
    assert api.status() == {"mode": "testbench"}
    assert seen[0][:3] == ("GET", "/api/status", "Bearer tok")
    with pytest.raises(ApiProblem) as e:
        api.tx(0, 1, 5)
    assert e.value.status == 503 and "launcher unreachable" in str(e.value)
    assert json.loads(seen[1][3]) == {"from": 0, "to": 1, "amount": 5}


# ---------- command line ----------
def test_cli_reports_an_invalid_scenario_file_and_exits_3(tmp_path, capsys):
    f = tmp_path / "bad.json"
    f.write_text(json.dumps({"name": "x"}))
    assert run_scenario_cli([str(f)], {"BITMESH_OPERATOR_TOKEN": "t", "BITMESH_RUN_DIR": str(tmp_path)}) == 3
    assert "steps" in capsys.readouterr().err


def test_cli_needs_the_operator_token_and_the_run_folder(tmp_path, capsys):
    f = tmp_path / "ok.json"
    f.write_text(json.dumps(scenario()))
    assert run_scenario_cli([str(f)], {}) == 3
    assert "BITMESH_OPERATOR_TOKEN" in capsys.readouterr().err


def test_bitmesh_dashboard_run_scenario_hands_over_to_the_runner(monkeypatch):
    import dashboard.app
    import dashboard.controls.scenarios.runner as runner
    seen = {}
    monkeypatch.setattr(runner, "run_scenario_cli", lambda argv, env: seen.setdefault("argv", argv) and 7)
    monkeypatch.setattr("sys.argv", ["bitmesh-dashboard", "run-scenario", "x.json", "--label", "L"])
    with pytest.raises(SystemExit) as e:
        dashboard.app.main()
    assert e.value.code == 7 and seen["argv"] == ["x.json", "--label", "L"]


def test_the_outcome_of_the_scenario_is_kept_in_the_run_folder(env, tmp_path):
    clock, api, runner = env
    api.fail_on = "load"
    result = runner.run(scenario(steps=[{"at_s": 0, "action": "tx", "args": {"from": 0, "to": 1, "amount": 1}}, {"at_s": 1, "action": "load", "args": {"tps": 1, "seconds": 1}}],
                                 expect={"rejected_reason_counts": {"bad_h2": ">=1"}}))
    kept = json.loads((tmp_path / result.run_id / "scenario.json").read_text())
    assert kept["name"] == "demo" and kept["status"] == "incomplete" and "launcher unreachable" in kept["reason"]
    assert kept["steps_done"] == 1 and kept["steps_total"] == 2 and kept["expectations"][0]["check"] == "rejected_reason_counts.bad_h2" and kept["warnings"] == []

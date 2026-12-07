"""Scenario runner (phase 7 task 2). A scenario is JSON data (`schema.json`); the runner only uses the dashboard's own HTTP API.

`bitmesh-dashboard run-scenario <file> [--label L]` validates the file, checks that the service is in testbench mode with no run active and
that the launcher has the scenario's node count, starts a run, performs the steps at their times, stops the run, then writes into the run folder
`settlement.json` (when central answers), `metrics.json` and `report.md`. An aborted scenario still gets its report, marked incomplete.
Readings the plan leaves open are marked [OPEN-097] (see docs/reference/evaluation.md).
"""
from __future__ import annotations

import json
import re
import sys
import time
from dataclasses import dataclass, field
from pathlib import Path

import httpx
from jsonschema import Draft202012Validator

from bitmesh_contracts.codes import Reason
from dashboard.monitoring.metrics import MetricsError, compute

SCHEMA = json.loads((Path(__file__).parent / "schema.json").read_text())
REQUEST_TIMEOUT_S = 35  # longer than the service's own 30 s wait for the launcher
DEFAULT_POLL_S = 1      # `poll_s` default; also written in schema.json
OPERATOR = re.compile(r"^(>=|<=|==|>|<)\s*([0-9]+)$")
DECIDED = re.compile(r"^decided >= ([0-9]+)$")


class ScenarioError(Exception):
    """The scenario cannot start (invalid file, wrong setup). Nothing has been started or changed."""


class ApiProblem(Exception):
    def __init__(self, status: int, detail: str):
        super().__init__(f"{status}: {detail}" if status else detail)
        self.status, self.detail = status, detail


class WaitTimeout(Exception):
    pass


# ---------- validation ----------
def load_scenario(source) -> dict:
    """A scenario from a file path or a dict, checked against `schema.json` and against its own node count."""
    if isinstance(source, (str, Path)):
        try:
            doc = json.loads(Path(source).read_text())
        except OSError as exc:
            raise ScenarioError(f"cannot read {source}: {exc}") from exc
        except json.JSONDecodeError as exc:
            raise ScenarioError(f"{source} is not valid JSON: {exc}") from exc
    else:
        doc = source
    problems = sorted(f"{'/'.join(str(p) for p in e.absolute_path) or '(scenario)'}: {e.message}" for e in Draft202012Validator(SCHEMA).iter_errors(doc))
    if problems:
        raise ScenarioError("invalid scenario:\n  " + "\n  ".join(problems))
    problems = _index_problems(doc) + _expect_problems(doc)
    if problems:
        raise ScenarioError("invalid scenario:\n  " + "\n  ".join(problems))
    return doc


def _index_problems(sc: dict) -> list[str]:
    n, out = sc["nodes"], []

    def check(i: int, step: dict, value: int) -> None:
        if value >= n:
            out.append(f"steps/{i} ({step['action']}): node index {value} is outside the {n} nodes of this scenario (0 to {n - 1})")

    for i, step in enumerate(sc["steps"]):
        a = step["args"]
        for key in ("from", "to", "node"):
            if key in a:
                check(i, step, a[key])
        if step["action"] == "conditions":
            for value in a.get("offline_nodes", []):
                check(i, step, value)
            for group in a.get("partitions", []):
                for value in group:
                    check(i, step, value)
            for key in list(a.get("battery", {})) + [k for k in a.get("central_reachable", {}) if k != "*"]:
                check(i, step, int(key))
    return out


def _expect_problems(sc: dict) -> list[str]:
    names = {r.name.lower() for r in Reason}
    return [f"expect/rejected_reason_counts: unknown reason {k!r} (use one of {', '.join(sorted(names))})"
            for k in sc.get("expect", {}).get("rejected_reason_counts", {}) if k not in names]


# ---------- the dashboard's HTTP API ----------
class DashboardApi:
    def __init__(self, base_url: str, token: str, transport: httpx.BaseTransport | None = None, timeout_s: float = REQUEST_TIMEOUT_S):
        self._http = httpx.Client(base_url=base_url, headers={"Authorization": f"Bearer {token}"}, timeout=timeout_s, transport=transport)

    def _call(self, method: str, path: str, **kw):
        try:
            r = self._http.request(method, path, **kw)
        except httpx.HTTPError as exc:
            raise ApiProblem(0, f"dashboard unreachable: {exc}") from exc
        if r.status_code >= 400:
            try:
                detail = r.json().get("detail", r.text)
            except ValueError:
                detail = r.text
            raise ApiProblem(r.status_code, str(detail))
        return r.json()

    def status(self): return self._call("GET", "/api/status")
    def nodes(self): return self._call("GET", "/api/nodes")
    def pools(self): return self._call("GET", "/api/pools")
    def transactions(self, limit=5000): return self._call("GET", "/api/transactions", params={"limit": limit})
    def reviews(self): return self._call("GET", "/api/reviews", params={"limit": 200})
    def conditions(self): return self._call("GET", "/api/testbench/conditions")
    def put_conditions(self, doc): return self._call("PUT", "/api/testbench/conditions", json=doc)
    def tx(self, from_, to, amount): return self._call("POST", "/api/testbench/transactions", json={"from": from_, "to": to, "amount": amount})
    def load(self, tps, seconds): return self._call("POST", "/api/testbench/load", json={"tps": tps, "seconds": seconds})
    def attack(self, kind, from_, to): return self._call("POST", "/api/testbench/attack", json={"kind": kind, "from": from_, "to": to})
    def credit(self, address, amount): return self._call("POST", "/api/testbench/credit", json={"address": address, "amount": amount})
    def start_run(self, label): return self._call("POST", "/api/testbench/runs", json={"action": "start", "label": label})
    def stop_run(self): return self._call("POST", "/api/testbench/runs", json={"action": "stop"})


# ---------- the runner ----------
def _plan(steps: list[dict]) -> list[tuple[int, dict]]:
    """Steps in the order they run: between two `wait_for` steps they run in `at_s` order (ties keep the file order); a `wait_for` runs after
    the steps listed before it, and `at_s` of the steps after it counts from the moment it finished [OPEN-097]."""
    out, stretch = [], []
    for index, step in enumerate(steps):
        if step["action"] == "wait_for":
            out += sorted(stretch, key=lambda p: p[1]["at_s"]) + [(index, step)]
            stretch = []
        else:
            stretch.append((index, step))
    return out + sorted(stretch, key=lambda p: p[1]["at_s"])


@dataclass
class ScenarioResult:
    run_id: str
    status: str                      # "complete" or "incomplete"
    reason: str                      # why incomplete; empty when complete
    steps_done: int
    steps_total: int
    expectations: list[dict] = field(default_factory=list)
    warnings: list[str] = field(default_factory=list)
    report_path: Path | None = None

    @property
    def expectations_ok(self) -> bool:
        return all(e["ok"] for e in self.expectations)


class ScenarioRunner:
    def __init__(self, api, run_dir: Path, clock=time.monotonic, sleep=time.sleep):
        self.api, self.run_dir, self.clock, self.sleep = api, Path(run_dir), clock, sleep

    def run(self, scenario, label: str | None = None) -> ScenarioResult:
        sc = load_scenario(scenario)
        self._check_setup(sc)
        run_id = self.api.start_run(sc["name"] if label is None else label)["id"]
        folder = self._folder = self.run_dir / run_id
        warnings = self._override_warnings(sc, folder)
        plan = _plan(sc["steps"])
        done, status, reason = 0, "complete", ""
        anchor = self.clock()
        try:
            for index, step in plan:
                self._until(anchor + step["at_s"])
                try:
                    self._execute(step, sc)
                except ApiProblem as exc:
                    raise ApiProblem(exc.status, f"step {index} ({step['action']}) failed: {exc.detail}") from exc
                except WaitTimeout as exc:
                    raise WaitTimeout(f"step {index} (wait_for): {exc}") from exc
                done += 1
                if step["action"] == "wait_for":
                    anchor = self.clock()  # the steps after a wait are timed from its end [OPEN-097]
        except (ApiProblem, WaitTimeout) as exc:
            status, reason = "incomplete", str(exc)
        except KeyboardInterrupt:
            status, reason = "incomplete", "interrupted before the last step"
        self._finish(sc, run_id, folder)
        metrics = self._metrics(folder, warnings)
        expectations = _check_expectations(sc.get("expect", {}), metrics)
        result = ScenarioResult(run_id, status, reason, done, len(sc["steps"]), expectations, warnings)
        (folder / "scenario.json").write_text(json.dumps({"name": sc["name"], "status": status, "reason": reason, "steps_done": done, "steps_total": len(sc["steps"]),
                                                          "expectations": expectations, "warnings": warnings}, indent=2))
        result.report_path = folder / "report.md"
        result.report_path.write_text(_report(sc, result, metrics))
        return result

    # ---- setup ----
    def _check_setup(self, sc: dict) -> None:
        status = self.api.status()
        if status.get("mode") != "testbench":
            raise ScenarioError(f"the dashboard is in {status.get('mode')} mode; scenarios need testbench mode")
        if status.get("run_active"):
            raise ScenarioError("a run is already active; stop it before starting a scenario")
        have = len([n for n in self.api.nodes() if n["status"] != "left"])
        if have != sc["nodes"]:
            raise ScenarioError(f"the launcher has {have} nodes but the scenario needs {sc['nodes']}")

    def _override_warnings(self, sc: dict, folder: Path) -> list[str]:
        try:
            applied = json.loads((folder / "config.json").read_text()).get("overrides_applied", {})
        except (OSError, ValueError):
            applied = {}
        return [f"the scenario asks for {k} = {v!r} but the running services have {applied[k]!r}" if k in applied
                else f"the scenario asks for {k} = {v!r} but the running services have no such override (overrides are set when the services start)"
                for k, v in sc.get("overrides", {}).items() if applied.get(k) != v]

    # ---- steps ----
    def _until(self, moment: float) -> None:
        while self.clock() < moment:
            self.sleep(moment - self.clock())

    def _execute(self, step: dict, sc: dict) -> None:
        a, action = step["args"], step["action"]
        if action == "tx":
            self.api.tx(a["from"], a["to"], a["amount"])
        elif action == "load":
            self.api.load(a["tps"], a["seconds"])
        elif action == "attack":
            self.api.attack(a["kind"], a["from"], a["to"])
        elif action == "credit":
            self.api.credit(a["address"], a["amount"])
        elif action == "conditions":
            self.api.put_conditions({**self.api.conditions(), **a})
        elif action in ("kill_node", "restore_node"):
            doc = self.api.conditions()
            offline = set(doc.get("offline_nodes", []))
            if action == "kill_node":
                offline |= set(self._victims(a, offline))
            elif a.get("role") == "all":
                offline = set()
            else:
                offline -= {a["node"]}
            self.api.put_conditions({**doc, "offline_nodes": sorted(offline)})
        elif action == "wait_for":
            self._wait_for(a)

    def _victims(self, a: dict, offline: set[int]) -> list[int]:
        """Node indexes to take offline: the named index, the primary of the active pool, or enough validators of it that `percent` of them
        are offline in all (rounded down, so never more than asked; the lowest indexes first) [OPEN-098]."""
        if "node" in a:
            return [a["node"]]
        pools = [p for p in self.api.pools() if p["active"]]
        if not pools:
            raise ApiProblem(0, f"no active pool to take the {a['role']} from")
        pool = max(pools, key=lambda p: p.get("size", 0))
        index = self._index_of_address()
        if a["role"] == "primary":
            if not pool.get("primary"):
                raise ApiProblem(0, "the active pool has no primary yet")
            return [index[pool["primary"]]]
        validators = sorted(index[v] for v in pool["validators"])
        wanted = int(len(validators) * a["percent"] / 100)
        already = sum(1 for v in validators if v in offline)
        return [v for v in validators if v not in offline][: max(0, wanted - already)]

    def _index_of_address(self) -> dict[str, int]:
        try:
            nodes = json.loads((self._folder / "launcher.json").read_text())["nodes"]
        except (OSError, ValueError, KeyError) as exc:
            raise ApiProblem(0, f"launcher.json of the run is needed to find node indexes: {exc}") from exc
        return {n["address"]: n["index"] for n in nodes}

    def _wait_for(self, a: dict) -> None:
        condition, poll = a["condition"], a.get("poll_s", DEFAULT_POLL_S)
        deadline = self.clock() + a["timeout_s"]
        while not self._holds(condition):
            if self.clock() >= deadline:
                raise WaitTimeout(f"{condition} timed out after {a['timeout_s']} s")
            self.sleep(min(poll, deadline - self.clock()))

    def _holds(self, condition: str) -> bool:
        if condition == "pool_formed":  # an active pool exists and every online node is in a pool [OPEN-097]
            pools, nodes = self.api.pools(), [n for n in self.api.nodes() if n["status"] == "online"]
            return any(p["active"] for p in pools) and bool(nodes) and all(n["pool_id"] for n in nodes)
        if condition == "all_central":
            nodes = [n for n in self.api.nodes() if n["status"] == "online"]
            return bool(nodes) and all(n["mode"] == "CENTRAL" for n in nodes)
        wanted = int(DECIDED.match(condition).group(1))
        return sum(1 for t in self.api.transactions() if t["approved"] is not None) >= wanted

    # ---- end of run ----
    def _finish(self, sc: dict, run_id: str, folder: Path) -> None:
        try:
            self.api.stop_run()
        except ApiProblem:
            pass  # the run may already be stopped; the folder is read as it is
        try:
            started = json.loads((folder / "run.json").read_text()).get("started_ms") or 0
            rows = [r for r in self.api.reviews() if r.get("created_ms", started) >= started]
            (folder / "settlement.json").write_text(json.dumps({"flagged": len(rows), "settled": None, "source": "GET /api/reviews at the end of the run"}))
        except (ApiProblem, OSError, ValueError):
            pass  # central unreachable or no run file: settlement is "no data" [OPEN-094]

    def _metrics(self, folder: Path, warnings: list[str]):
        try:
            m = compute(folder)
        except MetricsError as exc:
            warnings.append(f"metrics could not be computed: {exc}")
            return None
        (folder / "metrics.json").write_text(json.dumps(m.to_dict(), indent=2))
        return m


def _check_expectations(expect: dict, metrics) -> list[dict]:
    out = []
    rejections = (metrics.rejections if metrics else None) or {}
    for name, wanted in expect.get("rejected_reason_counts", {}).items():
        op, n = OPERATOR.match(wanted).groups()
        got = rejections.get(str(int(Reason[name.upper()])), 0)
        ok = {">=": got >= int(n), "<=": got <= int(n), "==": got == int(n), ">": got > int(n), "<": got < int(n)}[op]
        out.append({"check": f"rejected_reason_counts.{name}", "wanted": f"{op}{n}", "got": got, "ok": ok})
    return out


# ---------- the report ----------
def _num(v, unit: str = "", digits: int = 1) -> str:
    return "no data" if v is None else f"{v:.{digits}f}{unit}" if isinstance(v, float) else f"{v}{unit}"


def _secs(ms) -> str:
    return "no data" if ms is None else f"{ms / 1000:.1f} s"


def _report(sc: dict, r: ScenarioResult, m) -> str:
    L = [f"# Scenario report: {sc['name']}", ""]
    L.append(f"**Status: {r.status}**" + (f" ({r.reason})" if r.reason else ""))
    L += ["", f"- Run: `{r.run_id}`", f"- Nodes: {sc['nodes']}", f"- Steps done: {r.steps_done} of {r.steps_total}"]
    if sc.get("description"):
        L.append(f"- About: {sc['description']}")
    L += ["", "## Conditions and overrides used"]
    if m is None:
        L.append("- Metrics could not be computed for this run.")
    else:
        L.append(f"- Configuration overrides in the running services: {', '.join(f'{k} = {v}' for k, v in m.overrides_applied.items()) or 'none'}")
        L.append(f"- Condition documents recorded in the run: {m.conditions_recorded}")
    asked = sc.get("overrides", {})
    L.append(f"- Overrides the scenario asks for: {', '.join(f'{k} = {v}' for k, v in asked.items()) or 'none'}")
    for w in r.warnings:
        L.append(f"- Warning: {w}")
    if m is not None:
        L += ["", "## Measurements", "Targets are targets from the configuration, shown beside the measurement; none of these rows is a verdict.", "",
              "| Metric | Measured | Target |", "|---|---|---|"]
        lat, thr, bw, sy = m.latency, m.throughput, m.bandwidth, m.sync
        L.append(f"| Latency median / 95th percentile / max | {_num(lat and lat['median_ms'], ' ms')} / {_num(lat and lat['p95_ms'], ' ms')} / {_num(lat and lat['max_ms'], ' ms')} | {_num(lat and lat['target_ms'], ' ms')} |")
        L.append(f"| Throughput peak / mean ({thr['window_s'] if thr else 10} s window) | {_num(thr and thr['peak_per_s'], ' tx/s', 2)} / {_num(thr and thr['mean_per_s'], ' tx/s', 2)} | none configured |")
        L.append(f"| Pool formation | {_secs(m.pool_formation_ms)} | none configured |")
        L.append(f"| Failover (primary offline to whiteboard change) | {_secs(m.failover_ms)} | none configured |")
        L.append(f"| Validator replacement | {_secs(m.validator_replacement_ms)} | none configured |")
        win = f"window {_secs(sy['window_min_ms'])} to {_secs(sy['window_max_ms'])}" if sy else "no data"
        L.append(f"| Sync time (longest) | {_secs(sy and sy['max_ms'])} | {win} |")
        L.append(f"| Bandwidth peak total / mean total | {_num(bw and bw['total']['peak_mbps'], ' Mbps', 2)} / {_num(bw and bw['total']['mean_mbps'], ' Mbps', 2)} | {_num(bw and bw['target_mbps'], ' Mbps')} |")
        dec = "no data" if m.decisions is None else "%d approved, %d rejected" % (m.decisions["approved"], m.decisions["rejected"])
        L.append(f"| Decisions | {dec} | |")
        names = {str(int(x)): x.name.lower() for x in Reason}
        rej = "no data" if m.rejections is None else (", ".join(f"{names.get(k, k)}: {v}" for k, v in sorted(m.rejections.items())) or "none")
        L.append(f"| Rejections by reason | {rej} | |")
        it, st = m.interruptions, m.settlement
        interruptions = "no data" if it is None else "%d, recovered %d, not recovered %d" % (it["count"], len(it["recoveries_ms"]), it["unrecovered"])
        settlement = "no data" if st is None else "%s / %s" % (_num(st.get("flagged")), _num(st.get("settled")))
        L.append(f"| Network interruptions (count, recoveries) | {interruptions} | |")
        L.append(f"| Settlement (flagged / settled) | {settlement} | |")
        for note in m.notes:
            L.append(f"\nNote: {note}")
    if r.expectations:
        L += ["", "## Security expectations", "Only these checks carry a verdict.", "", "| Check | Wanted | Got | Result |", "|---|---|---|---|"]
        L += [f"| {e['check']} | {e['wanted']} | {e['got']} | {'PASS' if e['ok'] else 'FAIL'} |" for e in r.expectations]
    return "\n".join(L) + "\n"


# ---------- command line ----------
def run_scenario_cli(argv: list[str], env) -> int:
    """`bitmesh-dashboard run-scenario <file> [--label L]`. Exit 0 complete and expectations met, 1 an expectation failed, 2 incomplete, 3 cannot start."""
    label, files, rest = None, [], list(argv)
    while rest:
        a = rest.pop(0)
        if a == "--label" and rest:
            label = rest.pop(0)
        else:
            files.append(a)
    if len(files) != 1:
        print("usage: bitmesh-dashboard run-scenario <scenario.json> [--label LABEL]", file=sys.stderr)
        return 3
    for name in ("BITMESH_OPERATOR_TOKEN", "BITMESH_RUN_DIR"):
        if not env.get(name):
            print(f"run-scenario: {name} is required", file=sys.stderr)
            return 3
    try:
        sc = load_scenario(files[0])
        api = DashboardApi(env.get("BITMESH_DASHBOARD_URL", "http://127.0.0.1:8200"), env["BITMESH_OPERATOR_TOKEN"])
        result = ScenarioRunner(api, Path(env["BITMESH_RUN_DIR"])).run(sc, label)
    except (ScenarioError, ApiProblem) as exc:
        print(f"run-scenario: {exc}", file=sys.stderr)
        return 3
    print(f"run {result.run_id}: {result.status}" + (f" ({result.reason})" if result.reason else "") + f"; report: {result.report_path}")
    return 2 if result.status != "complete" else 0 if result.expectations_ok else 1

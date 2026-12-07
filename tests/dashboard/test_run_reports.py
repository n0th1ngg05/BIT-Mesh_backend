"""Phase 7, task 4: the dashboard lists runs and serves their reports (plan 07-evaluation task 4, backend half)."""
import json
from pathlib import Path

from test_metrics import CONFIG as RUN_CONFIG, decided
from test_testbench import NOW, OPER, VIEW, make

from bitmesh_contracts.config import Mode


def run_folder(root: Path, stamp: str, started: int, stopped: int | None, scenario: dict | None = None, report: str | None = None,
               metrics: dict | None = None, events=(), label="") -> Path:
    folder = root / stamp
    folder.mkdir(parents=True)
    (folder / "run.json").write_text(json.dumps({"id": stamp, "label": label, "mode": "testbench", "started_ms": started, "stopped_ms": stopped}))
    (folder / "config.json").write_text(json.dumps(RUN_CONFIG))
    (folder / "events.jsonl").write_text("".join(json.dumps(e) + "\n" for e in events))
    (folder / "conditions.jsonl").write_text("")
    if scenario is not None:
        (folder / "scenario.json").write_text(json.dumps(scenario))
    if report is not None:
        (folder / "report.md").write_text(report)
    if metrics is not None:
        (folder / "metrics.json").write_text(json.dumps(metrics))
    return folder


def scen(status, reason=""):
    return {"name": "demo", "status": status, "reason": reason, "steps_done": 2, "steps_total": 3, "expectations": [], "warnings": []}


def listing(client):
    return client.get("/api/testbench/runs", headers=OPER)


def test_runs_are_listed_newest_first_with_their_status(tmp_path):
    root = tmp_path / "runs"
    run_folder(root, "20261201T000000Z-a", 1_000, 2_000, scen("complete"), "# r\n")
    run_folder(root, "20261203T000000Z-b", 3_000, 4_000, scen("incomplete", "step 1 failed"))
    run_folder(root, "20261202T000000Z", 2_500, 2_900)                       # stopped by hand, no scenario
    run_folder(root, "20261204T000000Z", 5_000, None)                         # never stopped, older than the open one below
    run_folder(root, "20261205T000000Z-live", 6_000, None)
    client, runs, *_ = make(tmp_path, run_dir=root)
    r = listing(client)
    assert r.status_code == 200
    rows = r.json()
    assert [x["id"] for x in rows] == ["20261205T000000Z-live", "20261204T000000Z", "20261203T000000Z-b", "20261202T000000Z", "20261201T000000Z-a"]
    assert [x["status"] for x in rows] == ["running", "incomplete", "incomplete", "manual", "complete"]
    assert [x["has_report"] for x in rows] == [False, False, False, False, True]
    assert rows[0]["active"] is True and rows[1]["active"] is False
    assert set(rows[0]) == {"id", "label", "mode", "started_ms", "stopped_ms", "active", "status", "has_report"}
    assert rows[2]["reason"] == "step 1 failed" and "reason" not in rows[0]


def test_an_empty_or_missing_run_folder_lists_nothing(tmp_path):
    client, *_ = make(tmp_path)
    assert listing(client).json() == []


def test_folders_that_are_not_runs_are_ignored(tmp_path):
    root = tmp_path / "runs"
    (root / "20261207T101400Z").mkdir(parents=True)                           # a launcher folder: launcher.json only
    (root / "20261207T101400Z" / "launcher.json").write_text("{}")
    (root / "notes").mkdir()
    run_folder(root, "20261208T000000Z", 1, 2, scen("complete"))
    client, *_ = make(tmp_path, run_dir=root)
    assert [x["id"] for x in listing(client).json()] == ["20261208T000000Z"]


def test_a_run_shows_its_report_stored_metrics_and_scenario_outcome(tmp_path):
    root = tmp_path / "runs"
    run_folder(root, "20261208T000000Z", 1, 2, scen("incomplete", "interrupted"), "# Scenario report\n", {"run_id": "x", "latency": None})
    client, *_ = make(tmp_path, run_dir=root)
    seen = client.get("/api/testbench/runs/20261208T000000Z", headers=OPER).json()
    assert seen["report"] == "# Scenario report\n" and seen["metrics"] == {"run_id": "x", "latency": None}
    assert seen["scenario"]["status"] == "incomplete" and seen["status"] == "incomplete"
    assert seen["stopped_ms"] == 2 and seen["active"] is False


def test_metrics_of_a_run_without_a_stored_file_are_computed_from_its_folder(tmp_path):
    root = tmp_path / "runs"
    run_folder(root, "20261208T000000Z", 1, 2, events=[decided(1, 1000, 1, latency=30.0), decided(1, 2000, 2, latency=50.0)])
    client, *_ = make(tmp_path, run_dir=root)
    seen = client.get("/api/testbench/runs/20261208T000000Z", headers=OPER).json()
    assert seen["metrics"]["latency"]["median_ms"] == 40.0 and seen["report"] is None and seen["scenario"] is None and seen["status"] == "manual"


def test_a_broken_run_folder_gives_no_metrics_not_an_error(tmp_path):
    root = tmp_path / "runs"
    folder = run_folder(root, "20261208T000000Z", 1, 2)
    (folder / "config.json").write_text("{not json")
    client, *_ = make(tmp_path, run_dir=root)
    r = client.get("/api/testbench/runs/20261208T000000Z", headers=OPER)
    assert r.status_code == 200 and r.json()["metrics"] is None


def test_listing_needs_the_operator_token_and_is_refused_in_production(tmp_path):
    client, *_ = make(tmp_path)
    assert client.get("/api/testbench/runs", headers=VIEW).status_code == 401
    assert client.get("/api/testbench/runs").status_code == 401
    prod, *_ = make(tmp_path, mode=Mode.PRODUCTION)
    r = prod.get("/api/testbench/runs", headers=OPER)
    assert r.status_code == 403 and r.json()["detail"] == "not_testbench"

"""Phase 7, task 1: metrics computed only from a run folder (plan 07-evaluation task 1)."""
import json
from pathlib import Path

import pytest

from dashboard.monitoring.metrics import MetricsError, compute

CONFIG = {"mode": "testbench", "overrides_applied": {"gathering": 20}, "warnings": [],
          "values": {"performance.target_latency_ms": 200, "performance.max_bandwidth_mbps": 10,
                     "sync.window_min_minutes": 5, "sync.window_max_minutes": 10}}


def addr(i: int) -> str:
    return "0x" + f"{i:02x}" * 20


def txid(i: int) -> str:
    return "0x" + f"{i:064x}"


def ev(node: int, t: int, event: dict, roles=("ordinary",), mode="POOLED", sent=0, recv=0) -> dict:
    return {"node": addr(node), "time_ms": t, "mode": mode, "roles": list(roles), "pool_id": None, "central_reachable": False,
            "peers": 3, "battery_pct": 90, "bytes_sent": sent, "bytes_received": recv, "event": event}


def decided(node: int, t: int, i: int, latency=50.0, approved=True, reason=0) -> dict:
    return ev(node, t, {"kind": "tx_decided", "tx_id": txid(i), "approved": approved, "reason": reason, "latency_ms": latency, "yes": 4, "no": 0})


def make_run(tmp: Path, events=(), conditions=(), launcher=None, settlement=None, stopped=True, config=CONFIG) -> Path:
    folder = tmp / "20261208T010000Z"
    folder.mkdir()
    (folder / "run.json").write_text(json.dumps({"id": folder.name, "label": "", "mode": "testbench", "started_ms": 0, "stopped_ms": 99_000 if stopped else None}))
    (folder / "config.json").write_text(json.dumps(config))
    (folder / "events.jsonl").write_text("".join(json.dumps(e) + "\n" for e in events))
    (folder / "conditions.jsonl").write_text("".join(json.dumps({"time_ms": t, "conditions": c}) + "\n" for t, c in conditions))
    if launcher is not None:
        (folder / "launcher.json").write_text(json.dumps({"started_ms": 0, "control_port": 8300, "nodes": [{"index": i, "address": a, "port": 9000 + i} for i, a in enumerate(launcher)]}))
    if settlement is not None:
        (folder / "settlement.json").write_text(json.dumps(settlement))
    return folder


def cond(**kw) -> dict:
    base = {"central_reachable": {"*": True}, "delay_ms": 0, "jitter_ms": 0, "loss_pct": 0, "partitions": [], "battery": {}, "offline_nodes": []}
    base.update(kw)
    return base


def test_missing_folder_or_run_json_is_an_error(tmp_path):
    with pytest.raises(MetricsError):
        compute(tmp_path / "nope")
    (tmp_path / "x").mkdir()
    with pytest.raises(MetricsError):
        compute(tmp_path / "x")


def test_empty_run_gives_no_data_everywhere_not_zero(tmp_path):
    m = compute(make_run(tmp_path)).to_dict()
    for key in ("latency", "throughput", "pool_formation_ms", "failover_ms", "validator_replacement_ms", "sync", "bandwidth", "decisions", "rejections", "interruptions", "settlement"):
        assert m[key] is None, key
    assert m["run_open"] is False and m["overrides_applied"] == {"gathering": 20}


def test_open_run_is_marked(tmp_path):
    assert compute(make_run(tmp_path, stopped=False)).run_open is True


def test_latency_median_p95_max_and_target(tmp_path):
    events = [decided(1, 1000 * i, i, latency=10.0 * i) for i in range(1, 11)]
    lat = compute(make_run(tmp_path, events)).latency
    assert lat == {"count": 10, "median_ms": 55.0, "p95_ms": 100.0, "max_ms": 100.0, "target_ms": 200}


def test_latency_counts_a_transaction_once(tmp_path):
    events = [decided(1, 1000, 1, latency=30.0), decided(2, 1100, 1, latency=900.0), decided(1, 2000, 2, latency=50.0)]
    lat = compute(make_run(tmp_path, events)).latency
    assert lat["count"] == 2 and lat["max_ms"] == 50.0


def test_latency_zero_everywhere_means_not_measured(tmp_path):
    m = compute(make_run(tmp_path, [decided(1, 1000, 1, latency=0.0), decided(1, 2000, 2, latency=0.0)]))
    assert m.latency is None
    assert any("OPEN-093" in n for n in m.notes)


def test_throughput_steady_one_per_second(tmp_path):
    events = [decided(1, 1000 * i, i) for i in range(20)]
    t = compute(make_run(tmp_path, events)).throughput
    assert t["decided"] == 20 and t["window_s"] == 10
    assert t["peak_per_s"] == 1.0
    assert t["mean_per_s"] == pytest.approx(20 / 19)


def test_throughput_burst_then_quiet(tmp_path):
    events = [decided(1, 100 * i, i) for i in range(10)] + [decided(1, 20_000, 99)]
    t = compute(make_run(tmp_path, events)).throughput
    assert t["peak_per_s"] == 1.0
    assert t["mean_per_s"] == pytest.approx(11 / 20)


def test_pool_formation_from_outage_to_first_election(tmp_path):
    conditions = [(0, cond()), (5_000, cond(central_reachable={"*": False}))]
    events = [ev(1, 2_000, {"kind": "election_result", "validators": 3, "relayers": 2}), ev(1, 17_000, {"kind": "election_result", "validators": 3, "relayers": 2})]
    assert compute(make_run(tmp_path, events, conditions)).pool_formation_ms == 12_000


def test_pool_formation_without_outage_is_no_data(tmp_path):
    events = [ev(1, 17_000, {"kind": "election_result", "validators": 3, "relayers": 2})]
    assert compute(make_run(tmp_path, events, [(0, cond())])).pool_formation_ms is None


def test_failover_when_the_primary_goes_offline(tmp_path):
    nodes = [addr(1), addr(2), addr(3)]
    events = [ev(1, 50_000, {"kind": "heartbeat"}, roles=("primary", "validator")), ev(2, 50_000, {"kind": "heartbeat"}, roles=("backup",)),
              ev(2, 103_500, {"kind": "whiteboard_change"}, roles=("primary",))]
    conditions = [(0, cond()), (100_000, cond(offline_nodes=[0]))]
    assert compute(make_run(tmp_path, events, conditions, launcher=nodes)).failover_ms == 3_500


def test_failover_ignores_a_node_that_is_not_the_primary(tmp_path):
    nodes = [addr(1), addr(2)]
    events = [ev(1, 50_000, {"kind": "heartbeat"}, roles=("ordinary",)), ev(2, 103_500, {"kind": "whiteboard_change"})]
    conditions = [(0, cond()), (100_000, cond(offline_nodes=[0]))]
    assert compute(make_run(tmp_path, events, conditions, launcher=nodes)).failover_ms is None


def test_failover_needs_the_launcher_file(tmp_path):
    events = [ev(1, 50_000, {"kind": "heartbeat"}, roles=("primary",)), ev(2, 103_500, {"kind": "whiteboard_change"})]
    assert compute(make_run(tmp_path, events, [(0, cond()), (100_000, cond(offline_nodes=[0]))])).failover_ms is None


def test_validator_replacement_time(tmp_path):
    nodes = [addr(1), addr(2), addr(3)]
    events = [ev(1, 50_000, {"kind": "heartbeat"}, roles=("validator",)),
              ev(1, 102_000, {"kind": "role_assigned", "role": "validator"}),   # the offline node itself does not count
              ev(3, 102_500, {"kind": "role_assigned", "role": "validator"})]
    conditions = [(0, cond()), (100_000, cond(offline_nodes=[0]))]
    assert compute(make_run(tmp_path, events, conditions, launcher=nodes)).validator_replacement_ms == 2_500


def test_sync_time_is_measured_on_the_primary_with_its_own_clock(tmp_path):
    events = [ev(1, 1_000, {"kind": "mode_changed", "from": "POOLED", "to": "REINTEGRATING"}, roles=("primary",), mode="REINTEGRATING"),
              ev(1, 61_000, {"kind": "mode_changed", "from": "REINTEGRATING", "to": "CENTRAL"}, roles=("ordinary",), mode="CENTRAL"),
              ev(2, 2_000, {"kind": "mode_changed", "from": "POOLED", "to": "REINTEGRATING"}, roles=("ordinary",), mode="REINTEGRATING"),
              ev(2, 500_000, {"kind": "mode_changed", "from": "REINTEGRATING", "to": "CENTRAL"}, roles=("ordinary",), mode="CENTRAL")]
    s = compute(make_run(tmp_path, events)).sync
    assert s == {"durations": [{"node": addr(1), "ms": 60_000}], "max_ms": 60_000, "window_min_ms": 300_000, "window_max_ms": 600_000}


def test_bandwidth_per_node_and_total_against_the_limit(tmp_path):
    events = []
    for n in (1, 2):
        events += [ev(n, 0, {"kind": "heartbeat"}, sent=0, recv=0), ev(n, 1_000, {"kind": "heartbeat"}, sent=125_000, recv=0),
                   ev(n, 2_000, {"kind": "heartbeat"}, sent=125_000, recv=250_000)]
    b = compute(make_run(tmp_path, events)).bandwidth
    assert b["target_mbps"] == 10
    assert b["nodes"][addr(1)] == {"peak_mbps": pytest.approx(2.0), "mean_mbps": pytest.approx(1.5)}
    assert b["total"] == {"peak_mbps": pytest.approx(4.0), "mean_mbps": pytest.approx(3.0)}


def test_bandwidth_ignores_a_counter_that_went_backwards(tmp_path):
    events = [ev(1, 0, {"kind": "heartbeat"}, sent=1_000_000), ev(1, 1_000, {"kind": "heartbeat"}, sent=0), ev(1, 2_000, {"kind": "heartbeat"}, sent=125_000)]
    b = compute(make_run(tmp_path, events)).bandwidth
    assert b["nodes"][addr(1)]["peak_mbps"] == pytest.approx(1.0)


def test_rejections_by_reason_code(tmp_path):
    events = [decided(1, 1000, 1, approved=False, reason=4), decided(1, 2000, 2, approved=False, reason=4), decided(1, 3000, 3, approved=False, reason=2),
              decided(1, 4000, 4, approved=True)]
    assert compute(make_run(tmp_path, events)).rejections == {"4": 2, "2": 1}


def test_decisions_count_approved_and_rejected_once_per_transaction(tmp_path):
    events = [decided(1, 1000, 1), decided(1, 2000, 2), decided(2, 2100, 2, approved=False, reason=6), decided(1, 3000, 3, approved=False, reason=6)]
    assert compute(make_run(tmp_path, events)).decisions == {"approved": 2, "rejected": 1}


def test_decisions_without_any_decided_transaction_is_no_data(tmp_path):
    assert compute(make_run(tmp_path)).decisions is None


def test_rejections_with_only_approvals_is_an_empty_count_not_no_data(tmp_path):
    assert compute(make_run(tmp_path, [decided(1, 1000, 1)])).rejections == {}


def test_interruptions_and_recovery_times(tmp_path):
    events = [ev(1, 1_000, {"kind": "network_interruption"}), ev(1, 4_000, {"kind": "network_restored"}), ev(2, 5_000, {"kind": "network_interruption"})]
    i = compute(make_run(tmp_path, events)).interruptions
    assert i == {"count": 2, "recoveries_ms": [3_000], "unrecovered": 1}


def test_settlement_outcome_is_read_from_the_run_folder(tmp_path):
    assert compute(make_run(tmp_path, settlement={"settled": 12, "flagged": 1})).settlement == {"settled": 12, "flagged": 1}


def test_metrics_are_json_serialisable_and_name_the_conditions_used(tmp_path):
    folder = make_run(tmp_path, [decided(1, 1000, 1)], [(0, cond()), (5000, cond(delay_ms=80))])
    d = compute(folder).to_dict()
    json.dumps(d)
    assert d["conditions_recorded"] == 2 and d["run_id"] == folder.name

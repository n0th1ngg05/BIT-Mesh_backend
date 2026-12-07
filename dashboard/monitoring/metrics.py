"""Run metrics (phase 7 task 1, master 12): computed only from a run folder, so any past run can be analysed again.

Inputs (written by `dashboard.controls.runs.RunStore`): `run.json`, `config.json`, `conditions.jsonl`, `events.jsonl`, optional `launcher.json`
(node index -> address) and optional `settlement.json` (`{"settled": n, "flagged": n}`, written at the end of a scenario run [OPEN-094]).
Every metric is `None` when the folder holds no data for it; zero is never used for "no data".
Readings the plan leaves open are marked [OPEN-0xx] (see docs/open-items.md and docs/reference/evaluation.md).
"""
from __future__ import annotations

import json
import math
import statistics
from bisect import bisect_left
from dataclasses import dataclass, field
from pathlib import Path

ROLLING_WINDOW_S = 10  # master plan: "rolling 10 s peak and mean"
MS_PER_MINUTE = 60_000


class MetricsError(Exception):
    pass


@dataclass
class Metrics:
    run_id: str
    run_open: bool
    overrides_applied: dict
    conditions_recorded: int
    latency: dict | None = None
    throughput: dict | None = None
    pool_formation_ms: int | None = None
    failover_ms: int | None = None
    validator_replacement_ms: int | None = None
    sync: dict | None = None
    bandwidth: dict | None = None
    decisions: dict | None = None
    rejections: dict | None = None
    interruptions: dict | None = None
    settlement: dict | None = None
    notes: list[str] = field(default_factory=list)

    def to_dict(self) -> dict:
        return {k: getattr(self, k) for k in self.__dataclass_fields__}


def _read_json(path: Path):
    try:
        return json.loads(path.read_text())
    except FileNotFoundError:
        return None
    except json.JSONDecodeError as exc:
        raise MetricsError(f"{path.name} is not valid JSON: {exc}") from exc


def _read_lines(path: Path, notes: list[str]) -> list[dict]:
    if not path.exists():
        return []
    out, bad = [], 0
    for line in path.read_text().splitlines():
        if not line.strip():
            continue
        try:
            out.append(json.loads(line))
        except json.JSONDecodeError:
            bad += 1
    if bad:
        notes.append(f"{path.name}: {bad} unreadable line(s) skipped")
    return out


def compute(run_dir: Path) -> Metrics:
    run_dir = Path(run_dir)
    if not run_dir.is_dir():
        raise MetricsError(f"run folder not found: {run_dir}")
    meta = _read_json(run_dir / "run.json")
    if meta is None:
        raise MetricsError(f"{run_dir.name} has no run.json")
    config = _read_json(run_dir / "config.json") or {}
    values = config.get("values", {})
    notes: list[str] = []
    events = _read_lines(run_dir / "events.jsonl", notes)
    conditions = _read_lines(run_dir / "conditions.jsonl", notes)
    launcher = _read_json(run_dir / "launcher.json")
    addresses = {n["index"]: n["address"] for n in launcher["nodes"]} if launcher else {}
    m = Metrics(run_id=meta["id"], run_open=meta.get("stopped_ms") is None, overrides_applied=config.get("overrides_applied", {}),
                conditions_recorded=len(conditions), notes=notes)

    decided = _decided(events)
    m.latency = _latency(decided, values, notes)
    m.throughput = _throughput(decided)
    m.decisions = {"approved": sum(1 for d in decided if d["approved"]), "rejected": sum(1 for d in decided if not d["approved"])} if decided else None  # approval success [OPEN-098]
    m.rejections = _rejections(decided)
    m.pool_formation_ms = _pool_formation(conditions, events)
    m.failover_ms, m.validator_replacement_ms = _offline_effects(conditions, events, addresses)
    m.sync = _sync(events, values)
    m.bandwidth = _bandwidth(events, values)
    m.interruptions = _interruptions(events)
    m.settlement = _read_json(run_dir / "settlement.json")
    return m


def _decided(events: list[dict]) -> list[dict]:
    """tx_decided events, one per transaction (the first seen) [OPEN-093]."""
    seen, out = set(), []
    for e in events:
        body = e["event"]
        if body["kind"] == "tx_decided" and body["tx_id"] not in seen:
            seen.add(body["tx_id"])
            out.append({"time_ms": e["time_ms"], **body})
    return out


def _percentile(sorted_values: list[float], pct: float) -> float:
    return sorted_values[max(0, math.ceil(pct / 100 * len(sorted_values)) - 1)]  # nearest rank [OPEN-095]


def _latency(decided: list[dict], values: dict, notes: list[str]) -> dict | None:
    if not decided:
        return None
    lat = sorted(float(d["latency_ms"]) for d in decided)
    if all(v == 0.0 for v in lat):
        notes.append("latency_ms is 0.0 in every tx_decided: the nodes did not measure it, so no latency is reported [OPEN-093]")
        return None
    return {"count": len(lat), "median_ms": statistics.median(lat), "p95_ms": _percentile(lat, 95), "max_ms": lat[-1],
            "target_ms": values.get("performance.target_latency_ms")}


def _throughput(decided: list[dict]) -> dict | None:
    if not decided:
        return None
    times = sorted(d["time_ms"] for d in decided)
    window_ms = ROLLING_WINDOW_S * 1000
    peak = 0
    for i, t in enumerate(times):  # the busiest window starts at some decision
        peak = max(peak, bisect_left(times, t + window_ms) - i)
    span_s = (times[-1] - times[0]) / 1000
    return {"decided": len(times), "window_s": ROLLING_WINDOW_S, "peak_per_s": peak / ROLLING_WINDOW_S,
            "mean_per_s": len(times) / max(span_s, ROLLING_WINDOW_S)}  # [OPEN-095]


def _rejections(decided: list[dict]) -> dict | None:
    if not decided:
        return None
    counts: dict[str, int] = {}
    for d in decided:
        if not d["approved"]:
            counts[str(d["reason"])] = counts.get(str(d["reason"]), 0) + 1
    return counts


def _pool_formation(conditions: list[dict], events: list[dict]) -> int | None:
    """From the first recorded outage (`central_reachable["*"]` false) to the first election_result at or after it [OPEN-096]."""
    outage = next((c["time_ms"] for c in conditions if c["conditions"].get("central_reachable", {}).get("*") is False), None)
    if outage is None:
        return None
    later = [e["time_ms"] for e in events if e["event"]["kind"] == "election_result" and e["time_ms"] >= outage]
    return min(later) - outage if later else None


def _role_at(events: list[dict], node: str, time_ms: int) -> list[str]:
    best = None
    for e in events:
        if e["node"] == node and e["time_ms"] <= time_ms and (best is None or e["time_ms"] >= best["time_ms"]):
            best = e
    return best["roles"] if best else []


def _offline_effects(conditions: list[dict], events: list[dict], addresses: dict[int, str]) -> tuple[int | None, int | None]:
    """Failover: the primary goes offline -> first whiteboard_change. Replacement: a validator goes offline -> first role_assigned(validator)
    on another node. Needs `launcher.json` to turn an index into an address [OPEN-096]."""
    failover = replacement = None
    previous: set[int] = set()
    for c in conditions:
        offline = set(c["conditions"].get("offline_nodes", []))
        for index in sorted(offline - previous):
            node, t = addresses.get(index), c["time_ms"]
            if node is None:
                continue
            roles = _role_at(events, node, t)
            if "primary" in roles and failover is None:
                after = [e["time_ms"] for e in events if e["event"]["kind"] == "whiteboard_change" and e["time_ms"] >= t]
                failover = min(after) - t if after else None
            if "validator" in roles and replacement is None:
                after = [e["time_ms"] for e in events if e["event"]["kind"] == "role_assigned" and e["event"].get("role") == "validator"
                         and e["node"] != node and e["time_ms"] >= t]
                replacement = min(after) - t if after else None
        previous = offline
    return failover, replacement


def _sync(events: list[dict], values: dict) -> dict | None:
    """REINTEGRATING -> CENTRAL on a node that is the primary when it starts, on that node's own clock."""
    started: dict[str, int] = {}
    durations = []
    for e in events:
        body = e["event"]
        if body["kind"] != "mode_changed":
            continue
        if body.get("to") == "REINTEGRATING" and "primary" in e["roles"]:
            started[e["node"]] = e["time_ms"]
        elif body.get("to") == "CENTRAL" and e["node"] in started:
            durations.append({"node": e["node"], "ms": e["time_ms"] - started.pop(e["node"])})
    if not durations:
        return None
    lo, hi = values.get("sync.window_min_minutes"), values.get("sync.window_max_minutes")
    return {"durations": durations, "max_ms": max(d["ms"] for d in durations),
            "window_min_ms": lo * MS_PER_MINUTE if lo is not None else None, "window_max_ms": hi * MS_PER_MINUTE if hi is not None else None}


def _bandwidth(events: list[dict], values: dict) -> dict | None:
    """Rate of (bytes_sent + bytes_received) between consecutive events of one node; a counter that went down starts again [OPEN-095]."""
    last: dict[str, tuple[int, int]] = {}
    per_node: dict[str, list[tuple[int, int, int]]] = {}  # (t0, t1, bits)
    for e in events:
        total, t = e["bytes_sent"] + e["bytes_received"], e["time_ms"]
        prev = last.get(e["node"])
        last[e["node"]] = (t, total)
        if prev is None or t <= prev[0] or total < prev[1]:
            continue
        per_node.setdefault(e["node"], []).append((prev[0], t, (total - prev[1]) * 8))
    if not per_node:
        return None
    nodes = {}
    buckets: dict[int, float] = {}
    first = min(i[0] for v in per_node.values() for i in v)
    end = max(i[1] for v in per_node.values() for i in v)
    for node, intervals in per_node.items():
        peak = max(bits / ((t1 - t0) / 1000) for t0, t1, bits in intervals)
        mean = sum(b for _, _, b in intervals) / (sum(t1 - t0 for t0, t1, _ in intervals) / 1000)
        nodes[node] = {"peak_mbps": peak / 1e6, "mean_mbps": mean / 1e6}
        for t0, t1, bits in intervals:  # spread the interval evenly over the seconds it covers
            rate_per_ms = bits / (t1 - t0)
            for s in range(t0 // 1000, (t1 - 1) // 1000 + 1):
                overlap = min(t1, (s + 1) * 1000) - max(t0, s * 1000)
                buckets[s] = buckets.get(s, 0.0) + rate_per_ms * overlap
    total_bits = sum(b for v in per_node.values() for _, _, b in v)
    return {"target_mbps": values.get("performance.max_bandwidth_mbps"), "nodes": nodes,
            "total": {"peak_mbps": max(buckets.values()) / 1e6, "mean_mbps": total_bits / ((end - first) / 1000) / 1e6}}


def _interruptions(events: list[dict]) -> dict | None:
    open_at: dict[str, int] = {}
    count, recoveries = 0, []
    for e in events:
        kind = e["event"]["kind"]
        if kind == "network_interruption":
            count += 1
            open_at[e["node"]] = e["time_ms"]
        elif kind == "network_restored" and e["node"] in open_at:
            recoveries.append(e["time_ms"] - open_at.pop(e["node"]))
    if count == 0:
        return None
    return {"count": count, "recoveries_ms": recoveries, "unrecovered": count - len(recoveries)}

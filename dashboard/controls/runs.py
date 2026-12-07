"""Run recording (master 12, plan task 4): `BITMESH_RUN_DIR/<UTC timestamp>[-<label>]/`.

Files: `run.json` (id, label, started and stopped time), `config.json` (merged configuration and the overrides applied),
`conditions.jsonl` (the conditions at the start, then every accepted change), `events.jsonl` (every telemetry event, one per line)
and `launcher.json` (copied from the newest folder the launcher wrote). A run with no `stopped_ms` is open: after a restart the
store reopens it and `restore(state)` feeds its events back into the live state. Nothing is written in production.
"""
from __future__ import annotations

import json
import re
import shutil
import threading
import time
from pathlib import Path

from bitmesh_contracts.config import Config, Mode
from dashboard.monitoring.metrics import MetricsError, compute

LABEL = re.compile(r"^[A-Za-z0-9._-]{0,40}$")
RUN_ID = re.compile(r"^\d{8}T\d{6}Z(-[A-Za-z0-9._-]{1,40})?$")


class RunActive(Exception):
    pass


class NoRun(Exception):
    pass


def now_ms() -> int:
    return int(time.time() * 1000)


def utc_stamp(time_ms: int) -> str:
    return time.strftime("%Y%m%dT%H%M%SZ", time.gmtime(time_ms / 1000))


class RunStore:
    def __init__(self, run_dir: Path, config: Config, mode: Mode, clock=now_ms):
        self.run_dir, self._config, self._mode, self._clock = Path(run_dir), config, mode, clock
        self._lock = threading.RLock()
        self._open: dict | None = None
        self._restoring = False
        self._events = None  # append handle of the open run
        if mode is Mode.TESTBENCH:
            self._open = self._find_open()

    # ---- state ----
    def active(self) -> bool:
        return self._open is not None

    def _find_open(self) -> dict | None:
        if not self.run_dir.is_dir():
            return None
        found = []
        for folder in self.run_dir.iterdir():
            meta = self._read_meta(folder.name)
            if meta is not None and meta["stopped_ms"] is None:
                found.append(meta)
        return max(found, key=lambda m: m["started_ms"]) if found else None

    def _read_meta(self, run_id: str) -> dict | None:
        if not RUN_ID.match(run_id):
            return None
        try:
            return json.loads((self.run_dir / run_id / "run.json").read_text())
        except (OSError, ValueError):
            return None

    def _count(self, run_id: str, name: str) -> int:
        try:
            return sum(1 for line in (self.run_dir / run_id / name).read_text().splitlines() if line.strip())
        except OSError:
            return 0

    # ---- start and stop ----
    def start(self, label: str, conditions: dict) -> dict:
        with self._lock:
            if self._open is not None:
                raise RunActive(self._open["id"])
            now = self._clock()
            base = utc_stamp(now) + (f"-{label}" if label else "")
            run_id, n = base, 1
            while (self.run_dir / run_id).exists():
                n += 1
                run_id = f"{base}-{n}" if label else f"{base}-{n}"
            folder = self.run_dir / run_id
            folder.mkdir(parents=True)
            (folder / "config.json").write_text(self._config.to_json())
            (folder / "events.jsonl").write_text("")
            self._copy_launcher_json(folder)
            meta = {"id": run_id, "label": label, "mode": self._mode.value, "started_ms": now, "stopped_ms": None}
            (folder / "conditions.jsonl").write_text("")
            self._open = meta
            self._write_meta(meta)
            self.record_conditions(conditions)
            return dict(meta)

    def _copy_launcher_json(self, folder: Path) -> None:
        candidates = sorted(f for f in self.run_dir.iterdir() if f.is_dir() and f != folder and (f / "launcher.json").exists() and not (f / "run.json").exists())
        if candidates:
            shutil.copyfile(candidates[-1] / "launcher.json", folder / "launcher.json")

    def _write_meta(self, meta: dict) -> None:
        (self.run_dir / meta["id"] / "run.json").write_text(json.dumps(meta, indent=2))

    def stop(self) -> dict:
        with self._lock:
            if self._open is None:
                raise NoRun()
            meta = dict(self._open, stopped_ms=self._clock())
            self._write_meta(meta)
            self._open = None
            return meta

    def get(self, run_id: str) -> dict | None:
        """The run record, its counts, its status, and what a scenario run left in its folder: `scenario` (outcome), `report` (report.md text)
        and `metrics` (metrics.json, or computed from the folder when there is none; null when the folder cannot be read)."""
        with self._lock:
            meta = self._read_meta(run_id)
            if meta is None:
                return None
            scenario = self._read_json(run_id, "scenario.json")
            stored = self._read_json(run_id, "metrics.json")
            return dict(meta, active=self._is_open(run_id), status=self._status(meta, scenario),
                        events=self._count(run_id, "events.jsonl"), conditions_recorded=self._count(run_id, "conditions.jsonl"),
                        scenario=scenario, report=self._read_text(run_id, "report.md"),
                        metrics=stored if stored is not None else self._computed_metrics(run_id))

    def list(self) -> list[dict]:
        """Every run folder, newest first: id, label, mode, times, `active`, `status` (running, complete, incomplete, manual), `has_report`,
        and `reason` when a scenario ended early [OPEN-099]."""
        with self._lock:
            if not self.run_dir.is_dir():
                return []
            rows = []
            for folder in self.run_dir.iterdir():
                meta = self._read_meta(folder.name)
                if meta is None:
                    continue
                scenario = self._read_json(folder.name, "scenario.json")
                row = {k: meta.get(k) for k in ("id", "label", "mode", "started_ms", "stopped_ms")}
                row.update(active=self._is_open(folder.name), status=self._status(meta, scenario), has_report=(folder / "report.md").exists())
                if scenario and scenario.get("reason"):
                    row["reason"] = scenario["reason"]
                rows.append(row)
            return sorted(rows, key=lambda r: (r["started_ms"], r["id"]), reverse=True)

    def _is_open(self, run_id: str) -> bool:
        return self._open is not None and self._open["id"] == run_id

    def _status(self, meta: dict, scenario: dict | None) -> str:
        if self._is_open(meta["id"]):
            return "running"
        if meta["stopped_ms"] is None:
            return "incomplete"          # never stopped, and not the run that is open now
        return "manual" if scenario is None else scenario.get("status", "incomplete")

    def _read_text(self, run_id: str, name: str) -> str | None:
        try:
            return (self.run_dir / run_id / name).read_text(encoding="utf-8")
        except OSError:
            return None

    def _read_json(self, run_id: str, name: str):
        text = self._read_text(run_id, name)
        try:
            return None if text is None else json.loads(text)
        except ValueError:
            return None

    def _computed_metrics(self, run_id: str) -> dict | None:
        try:
            return compute(self.run_dir / run_id).to_dict()
        except (MetricsError, ValueError, KeyError, TypeError):
            return None

    # ---- recording ----
    def _append(self, name: str, row: dict) -> None:
        with open(self.run_dir / self._open["id"] / name, "a", encoding="utf-8") as handle:
            handle.write(json.dumps(row, separators=(",", ":")) + "\n")

    def record_event(self, event: dict) -> None:
        with self._lock:
            if self._open is not None and not self._restoring:
                self._append("events.jsonl", event)

    def record_conditions(self, conditions: dict) -> None:
        with self._lock:
            if self._open is not None:
                self._append("conditions.jsonl", {"time_ms": self._clock(), "conditions": conditions})

    def last_conditions(self) -> dict | None:
        """The conditions of the open run's last line (after a restart the testbench continues with them)."""
        with self._lock:
            if self._open is None:
                return None
            try:
                lines = [ln for ln in (self.run_dir / self._open["id"] / "conditions.jsonl").read_text().splitlines() if ln.strip()]
                return json.loads(lines[-1])["conditions"] if lines else None
            except (OSError, ValueError, KeyError):
                return None

    def restore(self, state) -> int:
        """Feeds the open run's events into `state`; returns how many. Does not write them again."""
        with self._lock:
            if self._open is None:
                return 0
            self._restoring = True
            count = 0
            try:
                for line in (self.run_dir / self._open["id"] / "events.jsonl").read_text().splitlines():
                    if line.strip():
                        state.apply(json.loads(line))
                        count += 1
            finally:
                self._restoring = False
            return count

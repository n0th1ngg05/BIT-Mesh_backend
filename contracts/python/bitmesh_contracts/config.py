"""Configuration loading and the production/testbench switch (master blueprint section 9).

Merge order: baseline.toml (team-agreed) -> working.toml (proposals; may not repeat a baseline key)
-> overrides file (testbench only). Keys are dotted, for example ``pool.probe_seconds``.
"""
from __future__ import annotations

import json
import logging
import tomllib
from dataclasses import dataclass, field
from enum import Enum
from pathlib import Path
from typing import Any, Mapping

log = logging.getLogger("bitmesh.config")


class ConfigError(Exception):
    """Startup must stop: bad mode, bad file, repeated or missing key."""


class Mode(Enum):
    PRODUCTION = "production"
    TESTBENCH = "testbench"


def read_mode(env: Mapping[str, str]) -> Mode:
    """``BITMESH_MODE`` unset means production; any value other than the two exact names is an error."""
    if "BITMESH_MODE" not in env:
        return Mode.PRODUCTION
    value = env["BITMESH_MODE"]
    for mode in Mode:
        if value == mode.value:
            return mode
    raise ConfigError(f"BITMESH_MODE must be exactly 'production' or 'testbench', got {value!r}")


def _flatten(table: Mapping[str, Any], prefix: str = "") -> dict[str, Any]:
    flat: dict[str, Any] = {}
    for key, value in table.items():
        dotted = f"{prefix}{key}"
        if isinstance(value, dict):
            flat.update(_flatten(value, dotted + "."))
        else:
            flat[dotted] = value
    return flat


def _read_toml(path: Path) -> dict[str, Any]:
    try:
        with open(path, "rb") as handle:
            return _flatten(tomllib.load(handle))
    except FileNotFoundError as exc:
        raise ConfigError(f"configuration file not found: {path}") from exc
    except tomllib.TOMLDecodeError as exc:
        raise ConfigError(f"configuration file {path} is not valid TOML: {exc}") from exc


@dataclass
class Config:
    mode: Mode
    values: dict[str, Any]
    overrides_applied: dict[str, Any] = field(default_factory=dict)
    warnings: list[str] = field(default_factory=list)

    def get(self, key: str) -> Any:
        # Testbench replaces pool.min_members with testbench.min_members unless overridden (master 9.2).
        if (
            key == "pool.min_members"
            and self.mode is Mode.TESTBENCH
            and "pool.min_members" not in self.overrides_applied
        ):
            key = "testbench.min_members"
        try:
            return self.values[key]
        except KeyError:
            raise ConfigError(f"missing configuration key: {key}") from None

    def to_json(self) -> str:
        return json.dumps(
            {
                "mode": self.mode.value,
                "values": self.values,
                "overrides_applied": self.overrides_applied,
                "warnings": self.warnings,
            },
            sort_keys=True,
            indent=2,
        )


def load_config(config_dir: Path, mode: Mode, overrides: Path | None) -> Config:
    config_dir = Path(config_dir)
    values = _read_toml(config_dir / "baseline.toml")
    for key, value in _read_toml(config_dir / "working.toml").items():
        if key in values:
            raise ConfigError(f"working.toml repeats baseline key: {key}")
        values[key] = value
    config = Config(mode=mode, values=values)
    if overrides is not None:
        if mode is Mode.PRODUCTION:
            message = f"BITMESH_OVERRIDES ({overrides}) ignored in production mode"
            log.warning(message)
            config.warnings.append(message)
        else:
            for key, value in _read_toml(Path(overrides)).items():
                if key not in values:
                    raise ConfigError(f"overrides file sets unknown key: {key}")
                values[key] = value
                config.overrides_applied[key] = value
    return config

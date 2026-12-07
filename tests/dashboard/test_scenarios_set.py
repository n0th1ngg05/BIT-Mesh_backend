"""Phase 7, task 3: the scenario set of proposal P-38 loads, validates and only uses real configuration keys."""
import json
from pathlib import Path

import pytest

from bitmesh_contracts.config import Mode, load_config
from dashboard.controls.scenarios.runner import load_scenario

FOLDER = Path(__file__).resolve().parents[2] / "dashboard" / "controls" / "scenarios"
CONFIG = Path(__file__).resolve().parents[2] / "config"
NAMES = ["normal-load", "outage-formation", "replay-tamper-forge", "validator-failures", "whiteboard-failure", "double-spend", "reconnection", "bandwidth", "scale-50"]


def test_there_is_one_file_per_row_of_proposal_p38_and_nothing_else():
    assert sorted(p.stem for p in FOLDER.glob("*.json") if p.name != "schema.json") == sorted(NAMES)


@pytest.mark.parametrize("name", NAMES)
def test_each_scenario_is_valid_and_named_after_its_file(name):
    sc = load_scenario(FOLDER / f"{name}.json")
    assert sc["name"] == name and sc["description"]


@pytest.mark.parametrize("name", NAMES)
def test_scenario_overrides_are_keys_the_configuration_has(name):
    keys = set(load_config(CONFIG, Mode.TESTBENCH, None).values)
    sc = json.loads((FOLDER / f"{name}.json").read_text())
    assert not set(sc.get("overrides", {})) - keys


@pytest.mark.parametrize("name", NAMES)
def test_every_pooled_scenario_waits_for_the_pool_before_its_first_action(name):
    steps = load_scenario(FOLDER / f"{name}.json")["steps"]
    waits = [i for i, s in enumerate(steps) if s["action"] == "wait_for" and s["args"]["condition"] == "pool_formed"]
    first_action = next(i for i, s in enumerate(steps) if s["action"] in ("tx", "load", "attack", "kill_node"))
    assert waits and waits[0] < first_action


def test_the_security_scenarios_name_what_must_be_rejected():
    assert load_scenario(FOLDER / "replay-tamper-forge.json")["expect"] == {"rejected_reason_counts": {"bad_h2": ">=1", "bad_signature": ">=1"}}
    assert load_scenario(FOLDER / "double-spend.json")["expect"] == {"rejected_reason_counts": {"insufficient_balance": ">=1"}}


def test_validator_failures_goes_to_29_then_40_percent_of_the_validators():
    kills = [s["args"] for s in load_scenario(FOLDER / "validator-failures.json")["steps"] if s["action"] == "kill_node"]
    assert kills == [{"role": "validator", "percent": 29}, {"role": "validator", "percent": 40}]


def test_the_attack_scenario_uses_all_four_attack_kinds():
    kinds = {s["args"]["kind"] for s in load_scenario(FOLDER / "replay-tamper-forge.json")["steps"] if s["action"] == "attack"}
    assert kinds == {"replay", "tamper_h2", "forge_h3", "wrong_epoch"}


def test_scale_50_is_the_only_scenario_with_fifty_nodes_and_double_spend_has_two_partitions():
    assert [n for n in NAMES if load_scenario(FOLDER / f"{n}.json")["nodes"] == 50] == ["scale-50"]
    parts = [s["args"]["partitions"] for s in load_scenario(FOLDER / "double-spend.json")["steps"] if s["action"] == "conditions" and s["args"].get("partitions")]
    assert len(parts) == 1 and len(parts[0]) == 2


def test_reconnection_brings_central_back_and_waits_for_every_node_to_return():
    steps = load_scenario(FOLDER / "reconnection.json")["steps"]
    assert any(s["action"] == "conditions" and s["args"].get("central_reachable") == {"*": True} for s in steps)
    assert steps[-1]["action"] == "wait_for" and steps[-1]["args"]["condition"] == "all_central"

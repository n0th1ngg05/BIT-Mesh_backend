"""Phase 1, task 3: configuration loading and the mode switch (master section 9)."""
import json
import logging
from pathlib import Path

import pytest

from bitmesh_contracts.config import ConfigError, Mode, load_config, read_mode

FIX = Path(__file__).parent / "fixtures" / "config"
REAL = Path(__file__).resolve().parents[1] / "config"

MASTER_9_2_KEYS = """central.check_interval_seconds central.failed_checks pool.probe_seconds pool.start_reports
pool.min_members pool.gather_extend_seconds pool.member_settle_seconds roles.min_validators roles.backup_percent
roles.min_battery_pct_stand roles.min_battery_pct_role election.weight_reliability election.weight_processing
election.weight_battery election.weight_security election.security_score_tee election.security_score_strongbox
election.agreement_percent election.ballot_seconds consensus.vote_deadline_ms consensus.validator_failure_seconds
whiteboard.heartbeat_ms whiteboard.failover_missed clock.beacon_interval_ms clock.max_offset_ms auth.epoch_tolerance
channel.rekey_messages channel.rekey_seconds block.interval_ms block.max_decisions ledger.offline_cap
certs.balance_refresh_seconds certs.device_valid_days certs.issuer_valid_days sync.stable_checks
sync.stable_window_seconds sync.stable_rtt_ms sync.batch_decisions testbench.sim_nodes_default
testbench.min_members testbench.initial_balance""".split()


def test_unset_mode_is_production():
    assert read_mode({}) is Mode.PRODUCTION


def test_testbench_mode():
    assert read_mode({"BITMESH_MODE": "testbench"}) is Mode.TESTBENCH


def test_production_mode_explicit():
    assert read_mode({"BITMESH_MODE": "production"}) is Mode.PRODUCTION


@pytest.mark.parametrize("value", ["Testbench", "", "test", " testbench", "testbench ", "PRODUCTION"])
def test_bad_mode_stops_startup(value):
    with pytest.raises(ConfigError) as err:
        read_mode({"BITMESH_MODE": value})
    assert "BITMESH_MODE" in str(err.value)


def test_working_adds_keys_to_baseline():
    cfg = load_config(FIX / "ok", Mode.PRODUCTION, None)
    assert cfg.get("roles.validator_percent") == 30
    assert cfg.get("pool.probe_seconds") == 60
    assert cfg.get("election.weight_reliability") == 0.30
    assert cfg.get("ledger.enabled") is True


def test_working_repeating_baseline_key_is_an_error():
    with pytest.raises(ConfigError) as err:
        load_config(FIX / "dup", Mode.PRODUCTION, None)
    assert "roles.validator_percent" in str(err.value)


def test_production_ignores_overrides_and_warns(caplog):
    with caplog.at_level(logging.WARNING):
        cfg = load_config(FIX / "ok", Mode.PRODUCTION, FIX / "overrides.toml")
    assert cfg.get("pool.probe_seconds") == 60
    assert cfg.overrides_applied == {}
    assert any("ignored" in r.message for r in caplog.records)


def test_testbench_overrides_win_and_are_listed():
    cfg = load_config(FIX / "ok", Mode.TESTBENCH, FIX / "overrides.toml")
    assert cfg.get("pool.probe_seconds") == 10
    assert cfg.overrides_applied == {"pool.probe_seconds": 10}


def test_testbench_min_members_comes_from_testbench_section():
    cfg = load_config(FIX / "ok", Mode.TESTBENCH, None)
    assert cfg.get("pool.min_members") == 3


def test_production_min_members_is_pool_value():
    cfg = load_config(FIX / "ok", Mode.PRODUCTION, None)
    assert cfg.get("pool.min_members") == 10


def test_testbench_override_of_min_members_wins():
    cfg = load_config(FIX / "ok", Mode.TESTBENCH, FIX / "overrides_min_members.toml")
    assert cfg.get("pool.min_members") == 4


def test_missing_key_names_the_key():
    cfg = load_config(FIX / "ok", Mode.PRODUCTION, None)
    with pytest.raises(ConfigError) as err:
        cfg.get("pool.does_not_exist")
    assert "pool.does_not_exist" in str(err.value)


def test_unknown_override_key_is_an_error():
    with pytest.raises(ConfigError) as err:
        load_config(FIX / "ok", Mode.TESTBENCH, FIX / "overrides_unknown.toml")
    assert "pool.no_such_key" in str(err.value)


def test_to_json_records_values_and_overrides():
    cfg = load_config(FIX / "ok", Mode.TESTBENCH, FIX / "overrides.toml")
    data = json.loads(cfg.to_json())
    assert data["mode"] == "testbench"
    assert data["values"]["pool.probe_seconds"] == 10
    assert data["overrides_applied"] == {"pool.probe_seconds": 10}


def test_real_config_has_every_master_9_2_key():
    cfg = load_config(REAL, Mode.PRODUCTION, None)
    for key in MASTER_9_2_KEYS:
        cfg.get(key)
    assert cfg.get("roles.validator_percent") == 30


def test_example_overrides_file_loads_in_testbench():
    cfg = load_config(REAL, Mode.TESTBENCH, REAL / "testbench.overrides.example.toml")
    assert cfg.get("pool.gather_window_min_minutes") == 0.5
    assert cfg.get("pool.probe_seconds") == 10
    assert cfg.get("pool.member_settle_seconds") == 5
    assert cfg.get("election.ballot_seconds") == 5
    assert cfg.get("sync.stable_window_seconds") == 10

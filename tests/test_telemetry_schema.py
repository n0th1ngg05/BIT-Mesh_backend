"""Phase 1, task 6: telemetry schema (master 11.3) and the message schema document (master 6)."""
import json
from pathlib import Path

import jsonschema
import pytest

from bitmesh_contracts.codes import MsgType

ROOT = Path(__file__).resolve().parents[1] / "contracts"
SCHEMA = json.loads((ROOT / "schema" / "telemetry.schema.json").read_text())
SAMPLES = json.loads((ROOT / "test-vectors" / "telemetry-samples.json").read_text())
KINDS = ["heartbeat", "mode_changed", "role_assigned", "election_result", "tx_decided", "vote_cast", "block_created",
         "sync_progress", "network_interruption", "network_restored", "suspicious", "whiteboard_change",
         "node_joined", "node_left"]


def test_schema_is_valid_draft_2020_12():
    jsonschema.Draft202012Validator.check_schema(SCHEMA)


def test_there_is_one_valid_sample_per_event_kind():
    assert sorted(s["event"]["event"]["kind"] for s in SAMPLES["valid"]) == sorted(KINDS)


@pytest.mark.parametrize("sample", SAMPLES["valid"], ids=lambda s: s["name"])
def test_valid_samples_validate(sample):
    jsonschema.Draft202012Validator(SCHEMA).validate(sample["event"])


def test_two_or_more_invalid_samples_exist():
    assert len(SAMPLES["invalid"]) >= 2


@pytest.mark.parametrize("sample", SAMPLES["invalid"], ids=lambda s: s["name"])
def test_invalid_samples_fail(sample):
    with pytest.raises(jsonschema.ValidationError):
        jsonschema.Draft202012Validator(SCHEMA).validate(sample["event"])


def test_messages_document_names_every_message_type():
    text = (ROOT / "schema" / "messages.md").read_text()
    assert "master wins" in text
    for t in MsgType:
        assert t.name in text, f"{t.name} missing from messages.md"

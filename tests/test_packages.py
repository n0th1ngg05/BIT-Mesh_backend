"""Phase 1, task 2: the approved Python packages import."""
import importlib

import pytest

PACKAGES = [
    "central.processing",
    "central.sync_intake",
    "central.revalidation",
    "central.review",
    "central.records",
    "dashboard.monitoring",
    "dashboard.controls",
    "bitmesh_contracts",
]


@pytest.mark.parametrize("name", PACKAGES)
def test_packages_import(name):
    assert importlib.import_module(name) is not None

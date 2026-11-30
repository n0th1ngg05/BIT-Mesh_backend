"""Repository rules from master blueprint sections 3 and 4 (phase 1, task 1)."""
import importlib.util
import json
import subprocess
import sys
from pathlib import Path

BACKEND = Path(__file__).resolve().parents[1]
APP = BACKEND.parent

RULE_CRATES = [
    "bitmesh-transaction",
    "bitmesh-consensus",
    "bitmesh-ledger",
    "bitmesh-pool",
    "bitmesh-whiteboard",
]
IO_CRATES = {"tokio", "libp2p", "rusqlite", "reqwest", "axum", "tokio-tungstenite"}


def _load_check_deps():
    spec = importlib.util.spec_from_file_location("check_deps", BACKEND / "tools" / "check_deps.py")
    module = importlib.util.module_from_spec(spec)
    spec.loader.exec_module(module)
    return module


def _metadata():
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--no-deps"],
        cwd=BACKEND, check=True, capture_output=True, text=True,
    ).stdout
    return json.loads(out)


def _bitmesh_deps(package):
    return {d["name"] for d in package["dependencies"] if d["name"].startswith("bitmesh-")}


def test_crate_dependencies_follow_master_section4():
    check_deps = _load_check_deps()
    packages = {p["name"]: p for p in _metadata()["packages"] if p["name"].startswith("bitmesh-")}
    # bitmesh-ffi is added in phase 8; every other crate of master section 4 must exist now.
    assert set(packages) <= set(check_deps.ALLOWED), "crate not listed in master section 4"
    assert set(check_deps.ALLOWED) - {"bitmesh-ffi"} <= set(packages), "crate of master section 4 missing"
    for name, package in packages.items():
        extra = _bitmesh_deps(package) - set(check_deps.ALLOWED[name])
        assert not extra, f"{name} may not depend on {sorted(extra)}"


def test_rule_crates_have_no_io_dependencies():
    packages = {p["name"]: p for p in _metadata()["packages"]}
    for name in RULE_CRATES:
        assert name in packages, f"{name} missing from workspace"
        deps = {d["name"] for d in packages[name]["dependencies"]}
        assert not (deps & IO_CRATES), f"{name} depends on I/O crates {sorted(deps & IO_CRATES)}"


def test_exactly_two_readmes():
    skip = {"node_modules", "target", ".git", ".pytest_cache", ".venv"}
    found = sorted(
        str(p.relative_to(APP)).replace("\\", "/")
        for p in APP.rglob("README.md")
        if not (set(p.relative_to(APP).parts) & skip)
    )
    assert found == ["backend/README.md", "frontend/README.md"]


def test_check_deps_script_passes():
    result = subprocess.run([sys.executable, "tools/check_deps.py"], cwd=BACKEND, capture_output=True, text=True)
    assert result.returncode == 0, result.stdout + result.stderr

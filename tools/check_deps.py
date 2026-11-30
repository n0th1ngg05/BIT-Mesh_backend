#!/usr/bin/env python3
"""Enforces master blueprint section 4 (crate dependencies) and rule 5 (Rust and Python never import each other).

Run from app/backend:  python tools/check_deps.py   (exit 0 = clean, 1 = violations printed)
"""
from __future__ import annotations

import json
import re
import subprocess
import sys
from pathlib import Path

BACKEND = Path(__file__).resolve().parents[1]

# Copied from master blueprint section 4 ("May depend on").
ALLOWED: dict[str, list[str]] = {
    "bitmesh-contracts": [],
    "bitmesh-auth": ["bitmesh-contracts"],
    "bitmesh-transaction": ["bitmesh-contracts", "bitmesh-auth"],
    "bitmesh-consensus": ["bitmesh-contracts", "bitmesh-auth"],
    "bitmesh-ledger": ["bitmesh-contracts", "bitmesh-auth", "bitmesh-transaction", "bitmesh-consensus"],
    "bitmesh-pool": ["bitmesh-contracts", "bitmesh-consensus"],
    "bitmesh-whiteboard": ["bitmesh-contracts", "bitmesh-auth", "bitmesh-consensus", "bitmesh-ledger"],
    "bitmesh-storage": ["bitmesh-contracts"],
    "bitmesh-network": ["bitmesh-contracts", "bitmesh-auth"],
    "bitmesh-sync": ["bitmesh-contracts", "bitmesh-auth", "bitmesh-ledger", "bitmesh-storage"],
    "bitmesh-audit": ["bitmesh-contracts"],
    "bitmesh-app": [
        "bitmesh-contracts", "bitmesh-auth", "bitmesh-transaction", "bitmesh-consensus", "bitmesh-ledger",
        "bitmesh-pool", "bitmesh-whiteboard", "bitmesh-storage", "bitmesh-network", "bitmesh-sync",
        "bitmesh-audit",
    ],
    "bitmesh-ffi": ["bitmesh-app", "bitmesh-auth", "bitmesh-contracts"],
}

# Pure rule crates must not depend on any I/O crate (master section 4).
RULE_CRATES = ["bitmesh-transaction", "bitmesh-consensus", "bitmesh-ledger", "bitmesh-pool", "bitmesh-whiteboard"]
IO_CRATES = {"tokio", "libp2p", "rusqlite", "reqwest", "axum", "tokio-tungstenite"}

# Rule 5: no bridge between the two languages.
RUST_PYTHON_BRIDGES = {"pyo3", "cpython", "rust-cpython"}
PYTHON_RUST_BRIDGES = re.compile(r"^\s*(?:import|from)\s+(ctypes|cffi|pyo3|maturin)\b", re.MULTILINE)
PYTHON_DIRS = ["central", "dashboard", "contracts/python", "tools", "tests"]


def cargo_packages() -> list[dict]:
    out = subprocess.run(
        ["cargo", "metadata", "--format-version", "1", "--no-deps"],
        cwd=BACKEND, check=True, capture_output=True, text=True,
    ).stdout
    return json.loads(out)["packages"]


def check() -> list[str]:
    problems: list[str] = []
    for package in cargo_packages():
        name = package["name"]
        deps = {d["name"] for d in package["dependencies"]}
        if name.startswith("bitmesh-"):
            if name not in ALLOWED:
                problems.append(f"{name}: not a crate listed in master section 4")
                continue
            for dep in sorted(d for d in deps if d.startswith("bitmesh-")):
                if dep not in ALLOWED[name]:
                    problems.append(f"{name} may not depend on {dep} (master section 4)")
            if name in RULE_CRATES:
                for dep in sorted(deps & IO_CRATES):
                    problems.append(f"{name} is a rule crate and may not depend on I/O crate {dep}")
            for dep in sorted(deps & RUST_PYTHON_BRIDGES):
                problems.append(f"{name} depends on {dep}: Rust and Python never import each other (rule 5)")
    for folder in PYTHON_DIRS:
        for path in sorted((BACKEND / folder).rglob("*.py")):
            if path.name == "check_deps.py" or path.name == "test_repo_rules.py":
                continue
            for match in PYTHON_RUST_BRIDGES.finditer(path.read_text(encoding="utf-8")):
                problems.append(f"{path.relative_to(BACKEND)}: imports {match.group(1)} (rule 5)")
    return problems


def main() -> int:
    problems = check()
    for problem in problems:
        print(f"VIOLATION: {problem}")
    if problems:
        return 1
    print("check_deps: ok")
    return 0


if __name__ == "__main__":
    sys.exit(main())

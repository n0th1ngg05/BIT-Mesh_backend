# 0001: Split Python and Rust by running component

- **What:** Rust for the pool node; Python for the central server and dashboard service.
  Components interact only through `contracts/`.
- **Why:** one main language per running part, so new code has a clear place.
- **Alternatives:** Python leading with selected Rust parts; Rust leading including the central server.
- **Approved by:** Humza (developer). Approach chosen 2026-11-26; structure approved 2026-11-30.
- **Team check:** not yet recorded.
- **Also in the approved structure:** no separate test bench; `BITMESH_MODE` selects test mode
  (the original option listed a Python test bench, removed before approval).
- **Affected:** `node/`, `central/`, `dashboard/`, `contracts/`.
- **Not decided here:** relay firmware language, frontend framework, Swift/Flutter/Kotlin/C roles.

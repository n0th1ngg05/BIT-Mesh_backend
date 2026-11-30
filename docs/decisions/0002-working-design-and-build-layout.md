# 0002: Adopt proposals as the working design; lock the build blueprint

- **What:**
  1. The proposals in `docs/proposals/2026-11-30-gap-proposals.md`, including N-01 and N-02 and the
     recommended answers to the 61-item list of 2026-11-30, are the **working design** for building.
     Exception: item 49 sets the minimum to **Android 12** (proposal P-21 said Android 10).
     Platform scope: **Android only** for now. Offline cap: placeholder (`ledger.offline_cap`).
  2. Their values live in `config/working.toml`, separate from the team-agreed `config/baseline.toml`.
  3. `docs/blueprints/` (master blueprint plus phase plans 1–11) is the locked build plan.
  4. Layout additions (master blueprint section 3): `Cargo.toml`, `rust-toolchain.toml`, `pyproject.toml`,
     `tools/`, `tests/`, `runs/` (ignored), `contracts/schema/`, `contracts/rust/`, `contracts/python/`,
     `node/crates/ffi/`, `node/android/`, `relay/firmware/`, `frontend/shared/`; `docs/proposals/`, `docs/blueprints/`.
- **Why:** Humza (developer) asked to build the final system now, with every undecided value adjustable later.
- **Approved by:** Humza (developer), 2026-11-30.
- **Team check:** **pending.** Nothing here is a team decision. Items stay in `open-items.md` until the
  team rules; a changed verdict is applied through `change-process.md` and the code locations tagged `[P-xx]`.
- **Affected:** all modules.

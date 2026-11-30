# BIT-Mesh Structure Setup Plan

> Executed inline by Claude. Spec: `2026-11-26-project-structure-design.md` (approved 2026-11-30).

**Goal:** create the approved folders, two READMEs, project documents and baseline settings.
**Tech:** Markdown and TOML. No product code, dependencies or build files. No commit or push.

## Global constraints
- Layout exactly as in design section 4. Exactly two READMEs.
- Documents only in `backend/docs/`. Only baseline-backed values in `backend/config/baseline.toml`.
- Open items stay open.

## Review focus
- A disputed or proposed value presented as agreed.
- An open item or discrepancy missing from `open-items.md`.
- `parameters.md` and `baseline.toml` disagreeing.
- A document citing an OPEN ID that does not exist.
- Empty folders disappearing from Git (`.gitkeep`, added by this plan).

## Tasks
- [x] 1. Create folders; add `.gitkeep` to empty ones. Check: folder list matches section 4.
- [x] 2. Write `parameters.md` and `config/baseline.toml`. Check: every key and value matches.
- [x] 3. Write `open-items.md`. Check: covers both baseline registers and design section 11.
- [x] 4. Write `architecture`, `modules`, `ownership`, `change-process`, decision 0001.
- [x] 5. Write both READMEs.
- [x] 6. Verify: two READMEs, every module listed, OPEN IDs resolve, TOML parses, no code files.

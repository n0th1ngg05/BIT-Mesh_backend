# Phase 1 build log (in progress)

Plan: `docs/blueprints/01-foundations.md`. This file is finished when the phase is done.

## Notes kept while building
- Task 1: pytest's cache folder contains a `README.md`; the "exactly two READMEs" test skips `.pytest_cache`,
  and `pyproject.toml` turns the cache off (`-p no:cacheprovider`).
- Task 3 (Rust) and Task 4: the implementation was written in the same step as its tests, so the "watch the test
  fail first" step was not observed for them. Substitute check: after Task 4 two deliberate breakages
  (version check weakened, Merkle odd-level rule broken) made the matching tests fail, then were reverted.
- Task 3 choice: an overrides file that sets a key that exists nowhere is an error (typo protection); the
  blueprint says only "may override any key".
- Task 4 choices: `decode_frame` also rejects unknown or reserved `msg_type`; `Mac6` (6-byte `B6`) is an
  extra fixed type; contract types derive `serde::Serialize` for the vector generator.
- Task 5: Python `decode_frame` decompresses fully before the size check (cramjam has no bounded read); a
  network-facing service must cap incoming message size itself. A deliberate field-type change in the Python
  `Vote` made 12 vector tests fail, then was reverted.

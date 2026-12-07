# 0006: the Android library lives in `app/android`, outside `backend` and `frontend`

- **What:** the Android library module (plan phase 8 tasks 3 to 5) is written in `app/android`
  (`C:\Users\humza\OneDrive\Desktop\Study\NTCC\app\android`), a sibling of `app/backend` and `app/frontend`, not in
  `backend/node/android` as master section 3 and decision 0002 list it. `backend/node/crates/ffi` (the Rust side) stays
  where it is. `app/android/scripts/build-native.sh` reaches the backend by relative path (`../backend`, or `BITMESH_BACKEND`).
- **Why:** Humza's instruction in the build chat (2026-12-08): the Android application is its own folder and he will build and
  run it later. A Gradle project with its own build tree does not belong in the Python and Rust repository.
- **Approved by:** Humza (developer), 2026-12-08.
- **Affected:** master section 3 and decision 0002 (layout line for `node/android`), `docs/modules.md`
  (`backend/node/android` entry now `app/android`), `docs/reference/installation.md` section 9, `docs/reference/android.md`.
  The folder is not inside a git repository yet; nothing under `app/android` is committed.

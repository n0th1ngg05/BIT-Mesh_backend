# 0004: transactions.status gains `pending`

- **What:** the central `transactions.status` set in master 10.2 grows from `settled|flagged|held|rejected` to
  `settled|flagged|held|rejected|pending`. `pending` is a pool decision that central has verified and stored at sync
  intake but not yet replayed (phase 5 task 2); replay (task 3) moves every `pending` row to `settled`, `flagged` or
  `rejected`. The CHECK constraint `transactions_status` in `central/records/schema.py` is changed to match.
- **Why:** phase 5 blueprint (`05-sync-reconciliation.md`, task 2) stores uploaded decisions with status `pending`, but
  the locked set had no such value. The alternatives were to reuse `held` (it would mean both "awaiting replay" and "held
  by review") or to add a staging table (a larger change to master 10.2).
- **Approved by:** Humza (developer), 2026-12-07 (chosen from three options in the build chat).
- **Affected:** master 10.2 (one value added), `central/records/schema.py`, `central/sync_intake`,
  `central/revalidation`, `docs/reference/central.md`; the dashboard list of transaction states (phase 6) shows `pending`.

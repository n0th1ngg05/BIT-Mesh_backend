# Central server (`backend/central`)

Python (FastAPI, SQLAlchemy Core, PostgreSQL). Built in phase 3 from `docs/blueprints/03-central.md`.
Implements master 8.5, 10.2, 11.2, 11.6. Working answers used: [P-27] central transactions, [P-28] certificates,
[P-37], [N-01] pool lock, [N-02] clearing the pool lock after sync. Depends on OPEN-027, OPEN-028, OPEN-029.

## Database (`central/records`)
`schema.py` defines the eight tables of master 10.2; `repo.py` has the `Records` repository. Every `Records` method
takes an open SQLAlchemy connection, so a request does all its writes in one database transaction:
`with engine.begin() as conn: ...`.

| Table | Columns (types) |
|---|---|
| `accounts` | `address` bytea PK, `balance` numeric(20,0) ≥ 0, `last_nonce` numeric(20,0), `pool_locked_pool_id` bytea NULL |
| `devices` | `address` PK, `signing_key`, `encryption_key`, `attestation` smallint, `issued_ms`, `expires_ms`, `revoked` |
| `transactions` | `tx_id` PK, `source` central/pool, `pool_id`, `height`, `seq`, `status` settled/flagged/held/rejected, `bytes`, `created_ms` |
| `pools` | `pool_id` PK, `formed_ms`, `members` (JSON list of hex addresses), `last_height`, `completed_ms` NULL |
| `reviews` | `id` serial PK, `tx_id`, `reason`, `state` open/approved/rejected/held, `notes`, `created_ms`, `decided_by`, `decided_ms` |
| `holds` | `id` serial PK, `address`, `amount` numeric(20,0), `tx_id`, `active` |
| `audit` | `id` serial PK, `pool_id` NULL, `kind`, `time_ms`, `subject` NULL, `detail` JSON |
| `keys` | `key_id` PK, `kind` root/issuer, `public_key`, `private_key_path`, `valid_until_ms` |

Balances use `numeric(20,0)` because contract amounts are unsigned 64-bit and do not fit a signed `bigint`.

`Records` methods: `get_account`, `lock_account` (`SELECT … FOR UPDATE`; raises `KeyError` if unknown), `upsert_account`,
`insert_device`, `get_device`, `update_device_certificate`, `revoke_device`, `list_revoked`, `insert_transaction`,
`get_transaction`, `list_transactions`, `insert_audit`, `list_audit`, `list_pools`, `list_reviews`, `insert_key`,
`get_key`, `list_keys`. Lists are newest first with `limit` and a `before` cursor: `created_ms` for transactions
(rows sharing one millisecond at a page edge can be skipped), `id` for audit and reviews, `formed_ms` for pools.

## Tests
Tests that use PostgreSQL read `BITMESH_TEST_DB_URL` and give every test its own schema (`tests/central/conftest.py`).
They are required: without the variable they fail, they do not skip. Run them through the helper (see `operations.md`):
```bash
tools/with-postgres.sh python -m pytest tests/central
```

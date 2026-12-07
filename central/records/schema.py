"""PostgreSQL tables of the central server (master blueprint 10.2). SQLAlchemy Core.

Balances and hold amounts are `NUMERIC(20,0)` because the contracts use unsigned 64-bit numbers, which do not fit a
signed `BIGINT`. Times are milliseconds since the Unix epoch in `BIGINT`.
"""
from sqlalchemy import (
    BigInteger, Boolean, CheckConstraint, Column, Integer, LargeBinary, MetaData, Numeric, SmallInteger,
    Table, Text,
)
from sqlalchemy.dialects.postgresql import JSONB

metadata = MetaData()

U64 = Numeric(20, 0)

accounts = Table(
    "accounts", metadata,
    Column("address", LargeBinary, primary_key=True),
    Column("balance", U64, nullable=False),
    Column("last_nonce", U64, nullable=False),
    Column("pool_locked_pool_id", LargeBinary, nullable=True),
    CheckConstraint("balance >= 0", name="balance_not_negative"),
)

devices = Table(
    "devices", metadata,
    Column("address", LargeBinary, primary_key=True),
    Column("signing_key", LargeBinary, nullable=False),
    Column("encryption_key", LargeBinary, nullable=False),
    Column("attestation", SmallInteger, nullable=False),
    Column("issued_ms", BigInteger, nullable=False),
    Column("expires_ms", BigInteger, nullable=False),
    Column("revoked", Boolean, nullable=False, server_default="false"),
)

transactions = Table(
    "transactions", metadata,
    Column("tx_id", LargeBinary, primary_key=True),
    Column("source", Text, nullable=False),
    Column("pool_id", LargeBinary, nullable=True),
    Column("height", BigInteger, nullable=True),
    Column("seq", BigInteger, nullable=True),
    Column("status", Text, nullable=False),
    Column("bytes", LargeBinary, nullable=False),
    Column("created_ms", BigInteger, nullable=False),
    CheckConstraint("source IN ('central','pool')", name="transactions_source"),
    CheckConstraint("status IN ('settled','flagged','held','rejected','pending')", name="transactions_status"),
)

pools = Table(
    "pools", metadata,
    Column("pool_id", LargeBinary, primary_key=True),
    Column("formed_ms", BigInteger, nullable=False),
    Column("members", JSONB, nullable=False),  # list of hex addresses
    Column("last_height", BigInteger, nullable=False, server_default="0"),
    Column("completed_ms", BigInteger, nullable=True),
)

reviews = Table(
    "reviews", metadata,
    Column("id", Integer, primary_key=True, autoincrement=True),
    Column("tx_id", LargeBinary, nullable=False),
    Column("reason", Text, nullable=False),
    Column("state", Text, nullable=False),
    Column("notes", Text, nullable=False, server_default=""),
    Column("created_ms", BigInteger, nullable=False),
    Column("decided_by", Text, nullable=True),
    Column("decided_ms", BigInteger, nullable=True),
    CheckConstraint("state IN ('open','approved','rejected','held')", name="reviews_state"),
)

holds = Table(
    "holds", metadata,
    Column("id", Integer, primary_key=True, autoincrement=True),
    Column("address", LargeBinary, nullable=False),
    Column("amount", U64, nullable=False),
    Column("tx_id", LargeBinary, nullable=False),
    Column("active", Boolean, nullable=False),
)

audit = Table(
    "audit", metadata,
    Column("id", Integer, primary_key=True, autoincrement=True),
    Column("pool_id", LargeBinary, nullable=True),
    Column("kind", Text, nullable=False),
    Column("time_ms", BigInteger, nullable=False),
    Column("subject", LargeBinary, nullable=True),
    Column("detail", JSONB, nullable=False),
)

keys = Table(
    "keys", metadata,
    Column("key_id", LargeBinary, primary_key=True),
    Column("kind", Text, nullable=False),
    Column("public_key", LargeBinary, nullable=False),
    Column("private_key_path", Text, nullable=False),
    Column("valid_until_ms", BigInteger, nullable=False),
    CheckConstraint("kind IN ('root','issuer')", name="keys_kind"),
)

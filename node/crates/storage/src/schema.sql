-- Node database (master 10.1). One file per node.
CREATE TABLE IF NOT EXISTS kv (
    key   TEXT PRIMARY KEY,
    value BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS accounts (
    address       BLOB PRIMARY KEY,
    balance       INTEGER NOT NULL,   -- u64 stored as the same bit pattern in an i64
    last_nonce    INTEGER NOT NULL,
    pending_tx    BLOB,
    session_spent INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS decisions (
    seq      INTEGER PRIMARY KEY,
    tx_id    BLOB NOT NULL UNIQUE,
    approved INTEGER NOT NULL,
    bytes    BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS blocks (
    height           INTEGER PRIMARY KEY,
    hash             BLOB NOT NULL,
    bytes            BLOB NOT NULL,
    acked_by_central INTEGER NOT NULL DEFAULT 0
);
CREATE TABLE IF NOT EXISTS my_txs (
    tx_id      BLOB PRIMARY KEY,
    direction  TEXT NOT NULL,
    status     TEXT NOT NULL,
    bytes      BLOB NOT NULL,
    created_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS directory (
    address    BLOB PRIMARY KEY,
    peer_id    BLOB NOT NULL,
    multiaddrs BLOB NOT NULL,
    mac        BLOB NOT NULL,
    updated_ms INTEGER NOT NULL
);
CREATE TABLE IF NOT EXISTS audit (
    id      INTEGER PRIMARY KEY AUTOINCREMENT,
    kind    INTEGER NOT NULL,
    time_ms INTEGER NOT NULL,
    bytes   BLOB NOT NULL
);
CREATE TABLE IF NOT EXISTS replica (
    seq   INTEGER PRIMARY KEY,
    kind  INTEGER NOT NULL,
    bytes BLOB NOT NULL
);

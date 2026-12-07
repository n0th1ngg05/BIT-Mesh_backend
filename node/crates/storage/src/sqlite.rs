use std::path::Path;

use bitmesh_contracts::{container_hash, tx_id, Address, AuditRecord, Block, Decision, DirectoryResult, Hash32, SignedTx};
use rusqlite::{params, Connection, OptionalExtension};
use ssz::{Decode, Encode};

use crate::{MyTx, NodeStore, Result, StoreError, StoredAccount, TxDirection};

const SCHEMA: &str = include_str!("schema.sql");

/// u64 values are kept as the same 64 bits in SQLite's signed integer.
fn to_i(v: u64) -> i64 {
    v as i64
}
fn from_i(v: i64) -> u64 {
    v as u64
}

fn dec<T: Decode>(bytes: &[u8]) -> Result<T> {
    T::from_ssz_bytes(bytes).map_err(|e| StoreError::Decode(format!("{e:?}")))
}

fn fixed<const N: usize>(bytes: Vec<u8>) -> Result<[u8; N]> {
    bytes.try_into().map_err(|b: Vec<u8>| StoreError::Decode(format!("expected {N} bytes, got {}", b.len())))
}

pub struct SqliteStore {
    conn: Connection,
}

impl SqliteStore {
    /// Opens (creating if needed) the database file in WAL mode and makes sure the schema exists.
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            if !parent.as_os_str().is_empty() {
                std::fs::create_dir_all(parent)?;
            }
        }
        let conn = Connection::open(path)?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "synchronous", "NORMAL")?;
        conn.execute_batch(SCHEMA)?;
        Ok(SqliteStore { conn })
    }

    pub fn journal_mode(&self) -> Result<String> {
        Ok(self.conn.query_row("PRAGMA journal_mode", [], |r| r.get(0))?)
    }
}

impl NodeStore for SqliteStore {
    fn get_kv(&self, key: &str) -> Result<Option<Vec<u8>>> {
        Ok(self.conn.query_row("SELECT value FROM kv WHERE key = ?1", [key], |r| r.get(0)).optional()?)
    }

    fn put_kv(&self, key: &str, value: &[u8]) -> Result<()> {
        self.conn.execute("INSERT INTO kv(key, value) VALUES(?1, ?2) ON CONFLICT(key) DO UPDATE SET value = excluded.value", params![key, value])?;
        Ok(())
    }

    fn load_accounts(&self) -> Result<Vec<(Address, StoredAccount)>> {
        let mut stmt = self.conn.prepare("SELECT address, balance, last_nonce, pending_tx, session_spent FROM accounts ORDER BY address")?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, i64>(1)?, r.get::<_, i64>(2)?, r.get::<_, Option<Vec<u8>>>(3)?, r.get::<_, i64>(4)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (address, balance, last_nonce, pending, spent) = row?;
            let pending_tx = match pending {
                Some(p) => Some(Hash32(fixed::<32>(p)?)),
                None => None,
            };
            out.push((Address(fixed::<20>(address)?), StoredAccount { balance: from_i(balance), last_nonce: from_i(last_nonce), pending_tx, session_spent: from_i(spent) }));
        }
        Ok(out)
    }

    fn save_account(&self, address: &Address, a: &StoredAccount) -> Result<()> {
        self.conn.execute(
            "INSERT INTO accounts(address, balance, last_nonce, pending_tx, session_spent) VALUES(?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(address) DO UPDATE SET balance = excluded.balance, last_nonce = excluded.last_nonce,
             pending_tx = excluded.pending_tx, session_spent = excluded.session_spent",
            params![address.0.as_slice(), to_i(a.balance), to_i(a.last_nonce), a.pending_tx.as_ref().map(|h| h.0.to_vec()), to_i(a.session_spent)],
        )?;
        Ok(())
    }

    fn put_decision(&self, d: &Decision) -> Result<()> {
        let bytes = d.as_ssz_bytes();
        let id = tx_id(&d.tx.body);
        let existing: Option<Vec<u8>> = self.conn.query_row("SELECT bytes FROM decisions WHERE seq = ?1", [to_i(d.seq)], |r| r.get(0)).optional()?;
        if let Some(old) = existing {
            return if old == bytes { Ok(()) } else { Err(StoreError::Conflict(format!("a different decision is already stored at seq {}", d.seq))) };
        }
        let same_tx: Option<i64> = self.conn.query_row("SELECT seq FROM decisions WHERE tx_id = ?1", [id.0.as_slice()], |r| r.get(0)).optional()?;
        if let Some(seq) = same_tx {
            return Err(StoreError::Conflict(format!("transaction is already decided at seq {}", from_i(seq))));
        }
        self.conn.execute("INSERT INTO decisions(seq, tx_id, approved, bytes) VALUES(?1, ?2, ?3, ?4)", params![to_i(d.seq), id.0.as_slice(), d.approved, bytes])?;
        Ok(())
    }

    fn decisions_from(&self, from: u64) -> Result<Vec<Decision>> {
        let mut stmt = self.conn.prepare("SELECT bytes FROM decisions WHERE seq >= ?1 ORDER BY seq")?;
        let rows = stmt.query_map([to_i(from)], |r| r.get::<_, Vec<u8>>(0))?;
        rows.map(|b| dec::<Decision>(&b?)).collect()
    }

    fn put_block(&self, b: &Block) -> Result<()> {
        let bytes = b.as_ssz_bytes();
        let hash = container_hash(b);
        let existing: Option<Vec<u8>> = self.conn.query_row("SELECT bytes FROM blocks WHERE height = ?1", [to_i(b.height)], |r| r.get(0)).optional()?;
        if let Some(old) = existing {
            return if old == bytes { Ok(()) } else { Err(StoreError::Conflict(format!("a different block is already stored at height {}", b.height))) };
        }
        self.conn.execute("INSERT INTO blocks(height, hash, bytes, acked_by_central) VALUES(?1, ?2, ?3, 0)", params![to_i(b.height), hash.0.as_slice(), bytes])?;
        Ok(())
    }

    fn blocks_from(&self, from: u64) -> Result<Vec<Block>> {
        let mut stmt = self.conn.prepare("SELECT bytes FROM blocks WHERE height >= ?1 ORDER BY height")?;
        let rows = stmt.query_map([to_i(from)], |r| r.get::<_, Vec<u8>>(0))?;
        rows.map(|b| dec::<Block>(&b?)).collect()
    }

    fn unacked_blocks(&self) -> Result<Vec<Block>> {
        let mut stmt = self.conn.prepare("SELECT bytes FROM blocks WHERE acked_by_central = 0 ORDER BY height")?;
        let rows = stmt.query_map([], |r| r.get::<_, Vec<u8>>(0))?;
        rows.map(|b| dec::<Block>(&b?)).collect()
    }

    fn mark_blocks_acked(&self, up_to: u64) -> Result<()> {
        self.conn.execute("UPDATE blocks SET acked_by_central = 1 WHERE height <= ?1", [to_i(up_to)])?;
        Ok(())
    }

    fn put_my_tx(&self, id: &Hash32, direction: TxDirection, status: &str, tx: &SignedTx) -> Result<()> {
        let dir = match direction {
            TxDirection::Sent => "sent",
            TxDirection::Received => "received",
        };
        self.conn.execute(
            "INSERT INTO my_txs(tx_id, direction, status, bytes, created_ms) VALUES(?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(tx_id) DO UPDATE SET direction = excluded.direction, status = excluded.status, bytes = excluded.bytes",
            params![id.0.as_slice(), dir, status, tx.as_ssz_bytes(), to_i(tx.body.timestamp_ms)],
        )?;
        Ok(())
    }

    fn my_txs(&self) -> Result<Vec<MyTx>> {
        let mut stmt = self.conn.prepare("SELECT tx_id, direction, status, bytes, created_ms FROM my_txs ORDER BY created_ms, tx_id")?;
        let rows = stmt.query_map([], |r| {
            Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, String>(1)?, r.get::<_, String>(2)?, r.get::<_, Vec<u8>>(3)?, r.get::<_, i64>(4)?))
        })?;
        let mut out = Vec::new();
        for row in rows {
            let (id, direction, status, bytes, created) = row?;
            let direction = match direction.as_str() {
                "sent" => TxDirection::Sent,
                "received" => TxDirection::Received,
                other => return Err(StoreError::Decode(format!("unknown direction {other:?}"))),
            };
            out.push(MyTx { tx_id: Hash32(fixed::<32>(id)?), direction, status, tx: dec::<SignedTx>(&bytes)?, created_ms: from_i(created) });
        }
        Ok(out)
    }

    fn upsert_directory(&self, r: &DirectoryResult, now_ms: u64) -> Result<()> {
        if !r.found {
            return Err(StoreError::Invalid("a directory result that was not found is not stored".into()));
        }
        self.conn.execute(
            "INSERT INTO directory(address, peer_id, multiaddrs, mac, updated_ms) VALUES(?1, ?2, ?3, ?4, ?5)
             ON CONFLICT(address) DO UPDATE SET peer_id = excluded.peer_id, multiaddrs = excluded.multiaddrs,
             mac = excluded.mac, updated_ms = excluded.updated_ms",
            params![r.address.0.as_slice(), r.peer_id.as_slice(), r.multiaddrs.as_ssz_bytes(), r.mac.0.as_slice(), to_i(now_ms)],
        )?;
        Ok(())
    }

    fn lookup_directory(&self, address: &Address) -> Result<Option<DirectoryResult>> {
        let row = self
            .conn
            .query_row("SELECT peer_id, multiaddrs, mac FROM directory WHERE address = ?1", [address.0.as_slice()], |r| {
                Ok((r.get::<_, Vec<u8>>(0)?, r.get::<_, Vec<u8>>(1)?, r.get::<_, Vec<u8>>(2)?))
            })
            .optional()?;
        match row {
            None => Ok(None),
            Some((peer, addrs, mac)) => Ok(Some(DirectoryResult {
                found: true,
                address: *address,
                peer_id: bitmesh_contracts::ByteList::new(peer).map_err(|e| StoreError::Decode(e.to_string()))?,
                multiaddrs: dec(&addrs)?,
                mac: bitmesh_contracts::Mac6(fixed::<6>(mac)?),
            })),
        }
    }

    fn append_audit(&self, rec: &AuditRecord) -> Result<u64> {
        self.conn.execute("INSERT INTO audit(kind, time_ms, bytes) VALUES(?1, ?2, ?3)", params![rec.kind, to_i(rec.time_ms), rec.as_ssz_bytes()])?;
        Ok(from_i(self.conn.last_insert_rowid()))
    }

    fn audit_from(&self, from: u64) -> Result<Vec<(u64, AuditRecord)>> {
        let mut stmt = self.conn.prepare("SELECT id, bytes FROM audit WHERE id >= ?1 ORDER BY id")?;
        let rows = stmt.query_map([to_i(from)], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, Vec<u8>>(1)?)))?;
        rows.map(|row| {
            let (id, bytes) = row?;
            Ok((from_i(id), dec::<AuditRecord>(&bytes)?))
        })
        .collect()
    }

    fn put_replica(&self, seq: u64, kind: u8, bytes: &[u8]) -> Result<()> {
        self.conn.execute(
            "INSERT INTO replica(seq, kind, bytes) VALUES(?1, ?2, ?3) ON CONFLICT(seq) DO UPDATE SET kind = excluded.kind, bytes = excluded.bytes",
            params![to_i(seq), kind, bytes],
        )?;
        Ok(())
    }

    fn replica_from(&self, from: u64) -> Result<Vec<(u64, u8, Vec<u8>)>> {
        let mut stmt = self.conn.prepare("SELECT seq, kind, bytes FROM replica WHERE seq >= ?1 ORDER BY seq")?;
        let rows = stmt.query_map([to_i(from)], |r| Ok((r.get::<_, i64>(0)?, r.get::<_, u8>(1)?, r.get::<_, Vec<u8>>(2)?)))?;
        rows.map(|row| {
            let (seq, kind, bytes) = row?;
            Ok((from_i(seq), kind, bytes))
        })
        .collect()
    }
}

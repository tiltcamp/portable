use crate::{Error, Result};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
};

const SCHEMA_VERSION: i64 = 3;

const SCHEMA: &str = "
CREATE TABLE meta (key TEXT PRIMARY KEY, value TEXT NOT NULL) STRICT;

CREATE TABLE clients (
    id           TEXT PRIMARY KEY,
    name         TEXT NOT NULL,
    scopes       TEXT NOT NULL,
    token_hash   BLOB NOT NULL UNIQUE,
    created_at   TEXT NOT NULL,
    last_used_at TEXT,
    revoked_at   TEXT
) STRICT;

-- Append-only history. `memories` is the current state derived from it, which
-- is what makes undo work today and leaves room for sync later.
CREATE TABLE revisions (
    id          TEXT PRIMARY KEY,
    memory_id   TEXT NOT NULL,
    parent_id   TEXT REFERENCES revisions(id),
    project     TEXT,
    title       TEXT NOT NULL,
    summary     TEXT NOT NULL,
    body        TEXT NOT NULL,
    deleted     INTEGER NOT NULL,
    client_id   TEXT NOT NULL,
    client_name TEXT NOT NULL,
    device_id   TEXT NOT NULL,
    created_at  TEXT NOT NULL
) STRICT;
CREATE INDEX revisions_by_memory ON revisions(memory_id, id);

CREATE TABLE memories (
    id         TEXT PRIMARY KEY,
    revision   TEXT NOT NULL REFERENCES revisions(id),
    project    TEXT,
    title      TEXT NOT NULL,
    summary    TEXT NOT NULL,
    body       TEXT NOT NULL,
    deleted    INTEGER NOT NULL,
    updated_by TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
) STRICT;
CREATE INDEX memories_by_project ON memories(deleted, project, updated_at DESC);

CREATE VIRTUAL TABLE memories_fts USING fts5(
    memory_id UNINDEXED, title, summary, body, tokenize = 'porter unicode61'
);
";

/// Erasing removes a memory's text for good. The id stays so that, once devices
/// sync, one that missed the erasure can't bring the memory back.
const SCHEMA_V2: &str = "
CREATE TABLE erased (memory_id TEXT PRIMARY KEY, erased_at TEXT NOT NULL) STRICT;
INSERT INTO memories_fts (memories_fts, rank) VALUES ('secure-delete', 1);
";

/// Numbers each memory and files its search entry under the same number, so
/// saving finds the old entry directly instead of reading the whole index.
/// The number is an explicit column because SQLite may renumber hidden ones.
const SCHEMA_V3: &str = "
CREATE TABLE numbered (
    number     INTEGER PRIMARY KEY,
    id         TEXT NOT NULL UNIQUE,
    revision   TEXT NOT NULL REFERENCES revisions(id),
    project    TEXT,
    title      TEXT NOT NULL,
    summary    TEXT NOT NULL,
    body       TEXT NOT NULL,
    deleted    INTEGER NOT NULL,
    updated_by TEXT NOT NULL,
    created_at TEXT NOT NULL,
    updated_at TEXT NOT NULL
) STRICT;
INSERT INTO numbered (id, revision, project, title, summary, body, deleted,
                      updated_by, created_at, updated_at)
    SELECT id, revision, project, title, summary, body, deleted,
           updated_by, created_at, updated_at FROM memories ORDER BY id;
DROP TABLE memories;
ALTER TABLE numbered RENAME TO memories;
CREATE INDEX memories_by_project ON memories(deleted, project, updated_at DESC);

DROP TABLE memories_fts;
CREATE VIRTUAL TABLE memories_fts USING fts5(
    title, summary, body, tokenize = 'porter unicode61'
);
INSERT INTO memories_fts (memories_fts, rank) VALUES ('secure-delete', 1);
INSERT INTO memories_fts (rowid, title, summary, body)
    SELECT number, title, summary, body FROM memories WHERE deleted = 0;
";

/// What unlocks the database.
pub enum Key {
    /// Full-entropy key, normally held in the OS keychain.
    Raw([u8; 32]),
    /// Human passphrase, stretched by SQLCipher.
    Passphrase(String),
}

pub struct Store {
    conn: Mutex<Connection>,
    pub(crate) device_id: String,
}

impl Store {
    pub fn open(path: &Path, key: &Key) -> Result<Self> {
        Self::init(Connection::open(path)?, key)
    }

    fn init(mut conn: Connection, key: &Key) -> Result<Self> {
        match key {
            Key::Raw(bytes) => {
                let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
                conn.pragma_update(None, "key", format!("x'{hex}'"))?;
            }
            Key::Passphrase(phrase) if phrase.is_empty() => {
                // SQLCipher treats an empty key as "no encryption".
                return Err(Error::Invalid("the passphrase must not be empty".into()));
            }
            Key::Passphrase(phrase) => conn.pragma_update(None, "key", phrase)?,
        }
        // Refuse to run if this build somehow lacks encryption.
        let cipher: Option<String> = conn
            .query_row("PRAGMA cipher_version", [], |r| r.get(0))
            .optional()?;
        if cipher.is_none_or(|v| v.is_empty()) {
            return Err(Error::Invalid(
                "this build has no database encryption".into(),
            ));
        }
        // The first real read is what proves the key is right.
        conn.query_row("SELECT count(*) FROM sqlite_master", [], |r| {
            r.get::<_, i64>(0)
        })
        .map_err(|e| match e.sqlite_error_code() {
            Some(rusqlite::ErrorCode::NotADatabase) => Error::Locked,
            _ => Error::Storage(e),
        })?;
        conn.pragma_update(None, "journal_mode", "WAL")?;
        conn.pragma_update(None, "foreign_keys", true)?;
        conn.pragma_update(None, "temp_store", "MEMORY")?;
        conn.pragma_update(None, "secure_delete", true)?;

        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let version: i64 = tx.query_row("PRAGMA user_version", [], |r| r.get(0))?;
        if version > SCHEMA_VERSION {
            return Err(Error::TooNew);
        }
        if version < 1 {
            tx.execute_batch(SCHEMA)?;
            tx.execute("INSERT INTO meta VALUES ('device_id', ?1)", [new_id()])?;
        }
        if version < 2 {
            tx.execute_batch(SCHEMA_V2)?;
        }
        if version < 3 {
            tx.execute_batch(SCHEMA_V3)?;
        }
        tx.pragma_update(None, "user_version", SCHEMA_VERSION)?;
        let device_id =
            tx.query_row("SELECT value FROM meta WHERE key = 'device_id'", [], |r| {
                r.get(0)
            })?;
        tx.commit()?;
        Ok(Self {
            conn: Mutex::new(conn),
            device_id,
        })
    }

    /// A panic mid-transaction rolls back, so a poisoned lock is safe to reuse.
    pub(crate) fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub(crate) fn write<T>(&self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let value = f(&tx)?;
        tx.commit()?;
        Ok(value)
    }
}

/// Time-ordered and globally unique, so ids stay valid once devices sync.
pub(crate) fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

pub(crate) const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ','now')";

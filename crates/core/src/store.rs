use crate::{Error, Result};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
};

const SCHEMA_VERSION: i64 = 4;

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

/// `keywords` are other words someone might search for, and `pinned` memories
/// always appear in the index. Dreaming records each change it made and why, so
/// that it can be looked over and undone.
const SCHEMA_V4: &str = "
ALTER TABLE revisions ADD COLUMN keywords TEXT NOT NULL DEFAULT '';
ALTER TABLE revisions ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;
ALTER TABLE memories ADD COLUMN keywords TEXT NOT NULL DEFAULT '';
ALTER TABLE memories ADD COLUMN pinned INTEGER NOT NULL DEFAULT 0;

DROP TABLE memories_fts;
CREATE VIRTUAL TABLE memories_fts USING fts5(
    title, summary, body, keywords, tokenize = 'porter unicode61'
);
INSERT INTO memories_fts (memories_fts, rank) VALUES ('secure-delete', 1);
INSERT INTO memories_fts (rowid, title, summary, body, keywords)
    SELECT number, title, summary, body, keywords FROM memories WHERE deleted = 0;

CREATE TABLE dreams (
    id      TEXT PRIMARY KEY,
    thinker TEXT NOT NULL,
    -- The newest revision it knew about. NULL if it failed.
    as_of   TEXT,
    error   TEXT,
    at      TEXT NOT NULL
) STRICT;
CREATE TABLE dream_items (
    number    INTEGER PRIMARY KEY,
    dream_id  TEXT NOT NULL REFERENCES dreams(id),
    kind      TEXT NOT NULL,
    text      TEXT NOT NULL,
    undone_at TEXT,
    -- For questions: what the user said, or empty if they dismissed it.
    answer    TEXT,
    used      INTEGER NOT NULL DEFAULT 0
) STRICT;
-- The memories each item is about, and the revisions it took them between.
CREATE TABLE dream_effects (
    item          INTEGER NOT NULL REFERENCES dream_items(number) ON DELETE CASCADE,
    memory_id     TEXT NOT NULL,
    before        TEXT,
    after         TEXT
) STRICT;
CREATE INDEX dream_effects_by_item ON dream_effects(item);
CREATE INDEX dream_effects_by_memory ON dream_effects(memory_id);
CREATE INDEX dream_effects_by_after ON dream_effects(after);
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
        if version < 4 {
            tx.execute_batch(SCHEMA_V4)?;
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

    /// Portable's own settings. They can hold keys, which is why they live in here.
    pub fn setting<T: DeserializeOwned>(&self, name: &str) -> Result<Option<T>> {
        let text: Option<String> = self
            .conn()
            .query_row(
                "SELECT value FROM meta WHERE key = 'setting:' || ?1",
                [name],
                |r| r.get(0),
            )
            .optional()?;
        // One written by a newer version may not make sense to us.
        Ok(text.and_then(|t| serde_json::from_str(&t).ok()))
    }

    pub fn set_setting(&self, name: &str, value: &impl Serialize) -> Result<()> {
        let text = serde_json::to_string(value).map_err(|e| Error::Invalid(e.to_string()))?;
        self.write(|tx| {
            tx.execute(
                "INSERT INTO meta VALUES ('setting:' || ?1, ?2)
                 ON CONFLICT(key) DO UPDATE SET value = excluded.value",
                [name, &text],
            )?;
            Ok(())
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

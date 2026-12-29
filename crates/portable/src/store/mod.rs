//! The encrypted database. Each feature keeps its own queries.

mod schema;
#[cfg(test)]
mod tests;

use crate::{
    error::{Error, Result},
    text,
};
use rusqlite::{Connection, OptionalExtension, Transaction, TransactionBehavior};
use serde::{Serialize, de::DeserializeOwned};
use std::{
    path::Path,
    sync::{Mutex, MutexGuard},
};

/// What unlocks the database.
pub enum Key {
    /// Full-entropy key, normally held in the OS keychain.
    Raw([u8; 32]),
    /// Human passphrase, stretched by SQLCipher.
    Passphrase(String),
}

pub struct Store {
    conn: Mutex<Connection>,
    pub device_id: String,
    /// Told after every change.
    pub changed: tokio::sync::Notify,
}

impl Store {
    pub fn open(path: &Path, key: &Key) -> Result<Self> {
        Self::init(Connection::open(path)?, key)
    }

    fn init(mut conn: Connection, key: &Key) -> Result<Self> {
        match key {
            Key::Raw(bytes) => {
                conn.pragma_update(None, "key", format!("x'{}'", text::hex(bytes)))?;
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
        match version {
            0 => {
                tx.execute_batch(schema::SCHEMA)?;
                tx.execute("INSERT INTO meta VALUES ('device_id', ?1)", [new_id()])?;
            }
            schema::OLDEST..=schema::VERSION => {
                for (to, upgrade) in schema::UPGRADES {
                    if version < *to {
                        tx.execute_batch(upgrade)?;
                    }
                }
            }
            ..schema::OLDEST => return Err(Error::Invalid("this database is too old".into())),
            _ => return Err(Error::TooNew),
        }
        tx.pragma_update(None, "user_version", schema::VERSION)?;
        let device_id =
            tx.query_row("SELECT value FROM meta WHERE key = 'device_id'", [], |r| {
                r.get(0)
            })?;
        tx.commit()?;
        Ok(Self {
            conn: Mutex::new(conn),
            device_id,
            changed: Default::default(),
        })
    }

    /// One of Portable's own settings, or its default. They can hold keys,
    /// which is why they live in here.
    pub fn setting<T: DeserializeOwned + Default>(&self, name: &str) -> Result<T> {
        read_setting(&self.conn(), name)
    }

    /// Changes a setting in one step, so that two changes at once both count.
    pub fn update_setting<T: DeserializeOwned + Default + Serialize>(
        &self,
        name: &str,
        change: impl FnOnce(&mut T) -> Result<()>,
    ) -> Result<()> {
        self.write(|tx| {
            let mut value = read_setting(tx, name)?;
            change(&mut value)?;
            write_setting(tx, name, &value)
        })
    }

    /// A panic mid-transaction rolls back, so a poisoned lock is safe to reuse.
    pub fn conn(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn write<T>(&self, f: impl FnOnce(&Transaction) -> Result<T>) -> Result<T> {
        let mut conn = self.conn();
        let tx = conn.transaction_with_behavior(TransactionBehavior::Immediate)?;
        let value = f(&tx)?;
        tx.commit()?;
        self.changed.notify_one();
        Ok(value)
    }
}

/// Notes something for other computers to hear of. False if it was known.
pub fn log(tx: &Transaction, kind: &str, subject: &str, arrived: &str) -> Result<bool> {
    let added = tx.execute(
        "INSERT OR IGNORE INTO log (kind, subject, arrived) VALUES (?1, ?2, ?3)",
        [kind, subject, arrived],
    )?;
    Ok(added > 0)
}

/// Notes that something which can change has done so.
pub fn log_again(tx: &Transaction, kind: &str, subject: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM log WHERE kind = ?1 AND subject = ?2",
        [kind, subject],
    )?;
    log(tx, kind, subject, &new_id())?;
    Ok(())
}

/// Fails rather than fall back to the default if it can't be read, or the next
/// change would replace everything in it.
pub fn read_setting<T: DeserializeOwned + Default>(conn: &Connection, name: &str) -> Result<T> {
    let text: Option<String> = conn
        .query_row("SELECT value FROM settings WHERE name = ?1", [name], |r| {
            r.get(0)
        })
        .optional()?;
    match text {
        Some(text) => serde_json::from_str(&text)
            .map_err(|e| Error::Failed(format!("can't read the setting \"{name}\": {e}"))),
        None => Ok(T::default()),
    }
}

pub fn write_setting(tx: &Transaction, name: &str, value: &impl Serialize) -> Result<()> {
    tx.execute(
        "INSERT INTO settings VALUES (?1, ?2)
         ON CONFLICT(name) DO UPDATE SET value = excluded.value",
        [name, &serde_json::to_string(value).expect("plain data")],
    )?;
    Ok(())
}

/// Time-ordered and globally unique, so ids stay valid on every computer.
pub fn new_id() -> String {
    uuid::Uuid::now_v7().to_string()
}

/// 256 random bits, as hex.
pub fn secret() -> Result<String> {
    let mut bytes = [0u8; 32];
    getrandom::fill(&mut bytes).map_err(|e| Error::Failed(format!("no random numbers: {e}")))?;
    Ok(text::hex(&bytes))
}

pub const NOW: &str = "strftime('%Y-%m-%dT%H:%M:%fZ','now')";

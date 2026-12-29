//! What computers tell each other, and what they make of it.

use crate::{
    error::{Error, Result},
    memory::{Draft, erase, settle},
    store::{NOW, Store, log, new_id},
    text::short,
    tools::{Shared, read_shared, take_removal, take_shared},
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;

/// Roughly how much text goes into one batch.
const BATCH: usize = 512 * 1024;

#[derive(Debug, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Entry {
    Revision(Box<Revision>),
    Erased {
        memory: String,
        at: String,
    },
    /// Dreaming has thought about this revision.
    Tidied(String),
    /// A tool server, with the user's sign-in or key.
    Tool(Box<Shared>),
    #[serde(rename = "tool_removed")]
    ToolRemoved(String),
    /// Another of the user's computers.
    Computer {
        id: String,
        name: String,
    },
    /// One that no longer is.
    Removed(String),
}

#[derive(Debug, Serialize, Deserialize)]
pub struct Revision {
    id: String,
    memory: String,
    parent: Option<String>,
    project: Option<String>,
    title: String,
    summary: String,
    body: String,
    keywords: String,
    pinned: bool,
    deleted: bool,
    dreamt: bool,
    author_id: String,
    author: String,
    device: String,
    created_at: String,
    ended: Vec<String>,
}

/// Part of one computer's log.
#[derive(Debug, Serialize, Deserialize)]
pub struct Batch {
    pub entries: Vec<Entry>,
    /// The number of the last one.
    pub upto: i64,
}

/// One of the user's other computers.
#[derive(Clone, Debug, Serialize)]
pub struct Computer {
    pub id: String,
    pub name: String,
    pub synced_at: Option<String>,
}

fn revision(r: &Row) -> rusqlite::Result<Revision> {
    Ok(Revision {
        id: r.get(0)?,
        memory: r.get(1)?,
        parent: r.get(2)?,
        project: r.get(3)?,
        title: r.get(4)?,
        summary: r.get(5)?,
        body: r.get(6)?,
        keywords: r.get(7)?,
        pinned: r.get(8)?,
        deleted: r.get(9)?,
        dreamt: r.get(10)?,
        author_id: r.get(11)?,
        author: r.get(12)?,
        device: r.get(13)?,
        created_at: r.get(14)?,
        ended: serde_json::from_str(&r.get::<_, String>(15)?).unwrap_or_default(),
    })
}

fn entry(conn: &Connection, kind: &str, subject: String) -> Result<Option<Entry>> {
    Ok(match kind {
        "revision" => conn
            .query_row(
                "SELECT id, memory_id, parent_id, project, title, summary, body, keywords, pinned,
                    deleted, dream_item IS NOT NULL, author_id, author, device_id, created_at,
                    ended
                 FROM revisions WHERE id = ?1",
                [&subject],
                revision,
            )
            .optional()?
            .map(|r| Entry::Revision(r.into())),
        "erased" => conn
            .query_row(
                "SELECT erased_at FROM erased WHERE memory_id = ?1",
                [&subject],
                |r| r.get(0),
            )
            .optional()?
            .map(|at| Entry::Erased {
                memory: subject,
                at,
            }),
        "tidied" => Some(Entry::Tidied(subject)),
        "computer" => conn
            .query_row(
                "SELECT name FROM computers WHERE id = ?1",
                [&subject],
                |r| r.get(0),
            )
            .optional()?
            .map(|name| Entry::Computer { id: subject, name }),
        "tool" => read_shared(conn, &subject)?.map(|s| Entry::Tool(s.into())),
        "tool_removed" => Some(Entry::ToolRemoved(subject)),
        "removed" => Some(Entry::Removed(subject)),
        _ => None,
    })
}

/// Another program wrote these, so they are checked before they are kept.
fn check_id(id: &str) -> Result<()> {
    match uuid::Uuid::parse_str(id) {
        Ok(parsed) if parsed.to_string() == id => Ok(()),
        _ => Err(Error::Invalid("the other computer sent a bad id".into())),
    }
}

fn check_time(at: &str) -> Result<()> {
    let shape = at.len() == 24 && at.ends_with('Z');
    let digits = at
        .bytes()
        .all(|b| b.is_ascii_digit() || b"-:.TZ".contains(&b));
    if shape && digits {
        return Ok(());
    }
    Err(Error::Invalid("the other computer sent a bad time".into()))
}

pub fn check_computer(id: &str) -> Result<iroh::EndpointId> {
    id.parse()
        .map_err(|_| Error::Invalid("that isn't one of your computers".into()))
}

/// Keeps a revision from elsewhere, unless it is known or was erased.
fn keep(tx: &Transaction, r: Revision) -> Result<bool> {
    check_id(&r.id)?;
    check_id(&r.memory)?;
    r.parent
        .iter()
        .chain(&r.ended)
        .try_for_each(|p| check_id(p))?;
    check_time(&r.created_at)?;
    let known = "SELECT 1 FROM revisions WHERE id = ?1
                 UNION ALL SELECT 1 FROM erased WHERE memory_id = ?2";
    let known = tx.query_row(known, [&r.id, &r.memory], |_| Ok(()));
    if known.optional()?.is_some() {
        return Ok(false);
    }
    let draft = Draft {
        project: r.project,
        title: r.title,
        summary: r.summary,
        body: r.body,
        keywords: r.keywords,
        pinned: r.pinned,
    }
    .clean()?;
    tx.execute(
        "INSERT INTO revisions (id, memory_id, parent_id, project, title, summary, body, keywords,
            pinned, deleted, dream_item, author_id, author, device_id, created_at, ended)
         VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16)",
        params![
            r.id,
            r.memory,
            r.parent,
            draft.project,
            draft.title,
            draft.summary,
            draft.body,
            draft.keywords,
            draft.pinned,
            r.deleted,
            r.dreamt.then_some(0),
            r.author_id,
            r.author,
            r.device,
            r.created_at,
            serde_json::to_string(&r.ended).expect("plain data"),
        ],
    )?;
    log(tx, "revision", &r.id, &new_id())
}

/// `me` is this computer, which isn't one of its own others.
pub fn add_computer(tx: &Transaction, me: &str, id: &str, name: &str) -> Result<()> {
    check_computer(id)?;
    if id != me {
        let name = short(name, 60);
        tx.execute(
            &format!("INSERT OR IGNORE INTO computers (id, name, added_at) VALUES (?1, ?2, {NOW})"),
            [id, &name],
        )?;
        log(tx, "computer", id, &new_id())?;
    }
    Ok(())
}

pub fn remove_computer(tx: &Transaction, id: &str) -> Result<()> {
    check_computer(id)?;
    // Even one not heard of yet, so that hearing of it later doesn't add it.
    tx.execute(
        &format!(
            "INSERT INTO computers (id, name, added_at, removed_at) VALUES (?1, '', {NOW}, {NOW})
             ON CONFLICT(id) DO UPDATE SET removed_at = coalesce(removed_at, {NOW})"
        ),
        [id],
    )?;
    log(tx, "removed", id, &new_id())?;
    Ok(())
}

impl Store {
    /// The last number in the log.
    pub fn logged(&self) -> Result<i64> {
        Ok(self
            .conn()
            .query_row("SELECT coalesce(max(number), 0) FROM log", [], |r| r.get(0))?)
    }

    /// What came after a number. Nothing, if that was all.
    pub fn log_after(&self, after: i64) -> Result<Option<Batch>> {
        let conn = self.conn();
        let mut rows = conn
            .prepare("SELECT number, kind, subject FROM log WHERE number > ?1 ORDER BY number")?;
        let mut rows = rows.query([after])?;
        let (mut entries, mut size, mut upto) = (Vec::new(), 0, after);
        while let Some(row) = rows.next()? {
            upto = row.get(0)?;
            if let Some(entry) = entry(&conn, &row.get::<_, String>(1)?, row.get(2)?)? {
                size += match &entry {
                    Entry::Revision(r) => 500 + r.title.len() + r.summary.len() + r.body.len(),
                    _ => 100,
                };
                entries.push(entry);
            }
            if size > BATCH {
                break;
            }
        }
        Ok((upto > after).then_some(Batch { entries, upto }))
    }

    /// Takes in part of another computer's log.
    pub fn take(&self, me: &str, from: &str, batch: Batch) -> Result<()> {
        let mut erased = false;
        self.write(|tx| {
            let mut touched = BTreeSet::new();
            for entry in batch.entries {
                match entry {
                    Entry::Revision(r) => {
                        let memory = r.memory.clone();
                        if keep(tx, *r)? {
                            touched.insert(memory);
                        }
                    }
                    Entry::Erased { memory, at } => {
                        check_id(&memory)?;
                        check_time(&at)?;
                        let known = "SELECT 1 FROM erased WHERE memory_id = ?1";
                        let known = tx.query_row(known, [&memory], |_| Ok(())).optional()?;
                        if known.is_none() {
                            erase(tx, &memory, &at)?;
                            touched.remove(&memory);
                            erased = true;
                        }
                    }
                    Entry::Tidied(id) => {
                        let known = "SELECT 1 FROM revisions WHERE id = ?1";
                        if tx.query_row(known, [&id], |_| Ok(())).optional()?.is_some() {
                            log(tx, "tidied", &id, &new_id())?;
                        }
                    }
                    Entry::Tool(server) => take_shared(tx, *server)?,
                    Entry::ToolRemoved(uid) => take_removal(tx, &uid)?,
                    Entry::Computer { id, name } => add_computer(tx, me, &id, &name)?,
                    Entry::Removed(id) => remove_computer(tx, &id)?,
                }
            }
            for memory in &touched {
                settle(tx, memory)?;
            }
            tx.execute(
                "UPDATE computers SET seen = ?2 WHERE id = ?1",
                params![from, batch.upto],
            )?;
            Ok(())
        })?;
        if erased {
            self.empty_log()?;
        }
        Ok(())
    }

    pub fn computers(&self) -> Result<Vec<Computer>> {
        Ok(self
            .conn()
            .prepare(
                "SELECT id, name, synced_at FROM computers WHERE removed_at IS NULL
                 ORDER BY added_at, id",
            )?
            .query_map([], |r| {
                Ok(Computer {
                    id: r.get(0)?,
                    name: r.get(1)?,
                    synced_at: r.get(2)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Whether a computer is one of the user's. Nothing if it was never heard of.
    pub fn computer_known(&self, id: &str) -> Result<Option<bool>> {
        let sql = "SELECT removed_at IS NULL FROM computers WHERE id = ?1";
        Ok(self.conn().query_row(sql, [id], |r| r.get(0)).optional()?)
    }

    /// Whether a computer was in touch lately, allowing for a check that was missed.
    pub fn synced_lately(&self, computer: &str) -> Result<bool> {
        let sql = "SELECT julianday('now') - julianday(synced_at) < 40.0 / 1440
                   FROM computers WHERE id = ?1";
        let lately = self.conn().query_row(sql, [computer], |r| r.get(0));
        Ok(lately.optional()?.flatten().unwrap_or(false))
    }

    pub fn seen(&self, computer: &str) -> Result<i64> {
        let sql = "SELECT seen FROM computers WHERE id = ?1";
        Ok(self.conn().query_row(sql, [computer], |r| r.get(0))?)
    }

    pub fn synced(&self, computer: &str, name: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                &format!("UPDATE computers SET name = ?2, synced_at = {NOW} WHERE id = ?1"),
                [computer, &short(name, 60)],
            )?;
            Ok(())
        })
    }

    /// Back to being the only one. What it knows stays.
    pub fn forget_computers(&self) -> Result<()> {
        self.write(|tx| {
            tx.execute("DELETE FROM computers", [])?;
            tx.execute("DELETE FROM log WHERE kind IN ('computer', 'removed')", [])?;
            Ok(())
        })
    }

    /// How many of the user's computers get to dream first. They take turns, so
    /// that two don't do the same work.
    pub fn ahead(&self, me: &str) -> Result<i64> {
        Ok(self.conn().query_row(
            "SELECT count(*) FROM computers WHERE removed_at IS NULL AND id < ?1
             AND julianday('now') - julianday(synced_at) < 40.0 / 1440",
            [me],
            |r| r.get(0),
        )?)
    }
}

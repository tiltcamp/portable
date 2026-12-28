//! Keeping memories, and every version of each.

use super::{
    Filter, IndexEntry, Listing, Memory, MemoryIndex, ProjectCount, Revision, project::normalize,
    search::similar,
};
use crate::{
    access::Caller,
    dream,
    error::{Error, Result},
    store::{NOW, Store, new_id},
    text::line,
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};

const MAX_TITLE: usize = 120;
const MAX_SUMMARY: usize = 300;
const MAX_BODY: usize = 64 * 1024;
const MAX_KEYWORDS: usize = 300;
const INDEX_ENTRIES: usize = 100;
/// Roughly 4,000 tokens, since agents load the index into every conversation.
const INDEX_CHARS: usize = 16_000;
/// Memories that apply everywhere are shown whole in the index if they are no
/// longer than this. Agents often act on the index alone.
const INDEX_BODY: usize = 240;

#[derive(PartialEq)]
pub struct Draft {
    pub project: Option<String>,
    pub title: String,
    pub summary: String,
    pub body: String,
    pub keywords: String,
    pub pinned: bool,
}

impl From<Memory> for Draft {
    fn from(m: Memory) -> Self {
        Draft {
            project: m.project,
            title: m.title,
            summary: m.summary,
            body: m.body,
            keywords: m.keywords,
            pinned: m.pinned,
        }
    }
}

impl Draft {
    /// Titles and summaries go into one-line index entries, so they are
    /// flattened to a single line.
    pub fn clean(self) -> Result<Self> {
        let draft = Draft {
            project: self.project.as_deref().and_then(normalize),
            title: line(&self.title),
            summary: line(&self.summary),
            body: self.body.trim().to_string(),
            keywords: line(&self.keywords),
            pinned: self.pinned,
        };
        for (name, value, max) in [
            ("title", &draft.title, MAX_TITLE),
            ("summary", &draft.summary, MAX_SUMMARY),
        ] {
            if value.is_empty() || value.chars().count() > max {
                return Err(Error::Invalid(format!(
                    "{name} must be 1 to {max} characters"
                )));
            }
        }
        if draft.keywords.chars().count() > MAX_KEYWORDS {
            return Err(Error::Invalid(format!(
                "keywords must be at most {MAX_KEYWORDS} characters"
            )));
        }
        if draft.body.is_empty() || draft.body.len() > MAX_BODY {
            return Err(Error::Invalid(format!(
                "body must be 1 to {MAX_BODY} bytes"
            )));
        }
        Ok(draft)
    }
}

pub const SELECT: &str = "SELECT id, revision, project, title, summary, body, keywords,
    pinned, updated_by, created_at, updated_at FROM memories";
pub const ENTRY: &str = "id, project, title, summary, pinned, updated_at, updated_by";

pub fn memory(r: &Row) -> rusqlite::Result<Memory> {
    Ok(Memory {
        id: r.get(0)?,
        revision: r.get(1)?,
        project: r.get(2)?,
        title: r.get(3)?,
        summary: r.get(4)?,
        body: r.get(5)?,
        keywords: r.get(6)?,
        pinned: r.get(7)?,
        updated_by: r.get(8)?,
        created_at: r.get(9)?,
        updated_at: r.get(10)?,
    })
}

pub fn index_entry(r: &Row) -> rusqlite::Result<IndexEntry> {
    Ok(IndexEntry {
        id: r.get(0)?,
        project: r.get(1)?,
        title: r.get(2)?,
        summary: r.get(3)?,
        body: None,
        pinned: r.get(4)?,
        updated_at: r.get(5)?,
        updated_by: Some(r.get(6)?),
    })
}

pub fn live(conn: &Connection, id: &str) -> Result<Memory> {
    conn.query_row(
        &format!("{SELECT} WHERE id = ?1 AND deleted = 0"),
        [id],
        memory,
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("memory {id}")))
}

/// What one version of a memory said.
pub fn version(conn: &Connection, id: &str, revision: &str) -> Result<Draft> {
    conn.query_row(
        "SELECT project, title, summary, body, keywords, pinned FROM revisions
         WHERE memory_id = ?1 AND id = ?2",
        [id, revision],
        |r| {
            Ok(Draft {
                project: r.get(0)?,
                title: r.get(1)?,
                summary: r.get(2)?,
                body: r.get(3)?,
                keywords: r.get(4)?,
                pinned: r.get(5)?,
            })
        },
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("revision {revision} of memory {id}")))
}

/// Loads a memory for changing, rejecting the change if it was based on an
/// older version.
fn checked(conn: &Connection, id: &str, base_revision: &str) -> Result<Memory> {
    let current = live(conn, id)?;
    if current.revision != base_revision {
        return Err(Error::Conflict(Box::new(current)));
    }
    Ok(current)
}

impl Store {
    /// Appends a revision and brings the current state and search index in line.
    pub fn commit(
        &self,
        tx: &Transaction,
        caller: &Caller,
        id: &str,
        parent: Option<&str>,
        draft: &Draft,
        deleted: bool,
    ) -> Result<Memory> {
        let revision = new_id();
        let Draft {
            project,
            title,
            summary,
            body,
            keywords,
            pinned,
        } = draft;
        tx.execute(
            &format!(
                "INSERT INTO revisions (id, memory_id, parent_id, project, title, summary, body,
                    keywords, pinned, deleted, author_id, author, device_id, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, {NOW})"
            ),
            params![
                revision,
                id,
                parent,
                project,
                title,
                summary,
                body,
                keywords,
                pinned,
                deleted,
                caller.id,
                caller.name,
                self.device_id
            ],
        )?;
        // Who said it, and when, stay as they were if it still says the same.
        // Otherwise pinning something, or a dream making everything easier to
        // find, would hide where it came from.
        tx.execute(
            "INSERT INTO memories (id, revision, project, title, summary, body, keywords,
                pinned, deleted, updated_by, created_at, updated_at)
             SELECT memory_id, id, project, title, summary, body, keywords, pinned, deleted, author,
                created_at, created_at FROM revisions WHERE id = ?1
             ON CONFLICT(id) DO UPDATE SET revision = excluded.revision,
                project = excluded.project, title = excluded.title, summary = excluded.summary,
                body = excluded.body, keywords = excluded.keywords, pinned = excluded.pinned,
                deleted = excluded.deleted,
                (updated_by, updated_at) = (SELECT
                    iif(same, memories.updated_by, excluded.updated_by),
                    iif(same, memories.updated_at, excluded.updated_at)
                    FROM (SELECT (memories.project, memories.title, memories.summary,
                            memories.body, memories.deleted)
                        IS (excluded.project, excluded.title, excluded.summary,
                            excluded.body, excluded.deleted) AS same))",
            [&revision],
        )?;
        tx.execute(
            "DELETE FROM memories_fts WHERE rowid = (SELECT number FROM memories WHERE id = ?1)",
            [id],
        )?;
        if !deleted {
            tx.execute(
                "INSERT INTO memories_fts (rowid, title, summary, body, keywords)
                 SELECT number, title, summary, body, keywords FROM memories WHERE id = ?1",
                [id],
            )?;
        }
        Ok(tx.query_row(&format!("{SELECT} WHERE id = ?1"), [id], memory)?)
    }

    pub fn create_memory(&self, caller: &Caller, draft: Draft) -> Result<Memory> {
        let draft = draft.clean()?;
        self.write(|tx| self.commit(tx, caller, &new_id(), None, &draft, false))
    }

    pub fn similar_to(&self, id: &str) -> Result<Vec<IndexEntry>> {
        similar(&self.conn(), id)
    }

    pub fn read_memory(&self, id: &str) -> Result<Memory> {
        live(&self.conn(), id)
    }

    /// `edit` turns the current contents into the new ones.
    pub fn update_memory(
        &self,
        caller: &Caller,
        id: &str,
        base_revision: &str,
        edit: impl FnOnce(Memory) -> Result<Draft>,
    ) -> Result<Memory> {
        self.write(|tx| {
            let current = checked(tx, id, base_revision)?;
            let draft = edit(current)?.clean()?;
            self.commit(tx, caller, id, Some(base_revision), &draft, false)
        })
    }

    /// Hides a memory. Its history stays, so this can be undone.
    pub fn delete_memory(&self, caller: &Caller, id: &str, base: &str) -> Result<()> {
        self.write(|tx| {
            let draft = checked(tx, id, base)?.into();
            self.commit(tx, caller, id, Some(base), &draft, true)
                .map(drop)
        })
    }

    pub fn history(&self, id: &str) -> Result<Vec<Revision>> {
        let conn = self.conn();
        // rowid is insertion order; ids made in the same millisecond may not be.
        let mut stmt = conn.prepare(
            "SELECT id, parent_id, project, title, summary, body, keywords, pinned, deleted, author,
                    created_at
             FROM revisions WHERE memory_id = ?1 ORDER BY rowid DESC",
        )?;
        let rows = stmt.query_map([id], |r| {
            Ok(Revision {
                revision: r.get(0)?,
                parent: r.get(1)?,
                project: r.get(2)?,
                title: r.get(3)?,
                summary: r.get(4)?,
                body: r.get(5)?,
                keywords: r.get(6)?,
                pinned: r.get(7)?,
                deleted: r.get(8)?,
                written_by: r.get(9)?,
                created_at: r.get(10)?,
            })
        })?;
        let revisions: Vec<_> = rows.collect::<rusqlite::Result<_>>()?;
        if revisions.is_empty() {
            return Err(Error::NotFound(format!("memory {id}")));
        }
        Ok(revisions)
    }

    /// Makes an old version current again by appending a copy of it. Nothing
    /// is lost, so no base revision is needed. Also brings back deleted ones.
    pub fn restore(&self, caller: &Caller, id: &str, revision: &str) -> Result<Memory> {
        self.write(|tx| {
            let draft = version(tx, id, revision)?;
            let head: String =
                tx.query_row("SELECT revision FROM memories WHERE id = ?1", [id], |r| {
                    r.get(0)
                })?;
            self.commit(tx, caller, id, Some(&head), &draft, false)
        })
    }

    /// Pinned memories first. Then, with a project, its memories and the ones
    /// that apply everywhere take turns, so neither crowds out the other.
    /// Without one, those that apply everywhere come before any project's.
    pub fn memory_index(&self, project: Option<&str>) -> Result<MemoryIndex> {
        let project = project.and_then(normalize);
        let conn = self.conn();
        let visible = "deleted = 0 AND (?1 IS NULL OR project IS NULL OR project = ?1)";
        let candidates = conn
            .prepare(&format!(
                "WITH ranked AS (
                    SELECT {ENTRY}, iif(project IS NULL AND length(body) <= ?3, body, NULL) AS short,
                        (project IS NULL) = (?1 IS NULL) AS first,
                        row_number() OVER (
                            PARTITION BY pinned, project IS NULL ORDER BY updated_at DESC
                        ) AS turn
                    FROM memories WHERE {visible})
                 SELECT {ENTRY}, short FROM ranked
                 ORDER BY pinned DESC, iif(?1 IS NULL, NOT first, 0), turn, NOT first LIMIT ?2"
            ))?
            .query_map(
                params![project, INDEX_ENTRIES as i64, INDEX_BODY as i64],
                |r| {
                    Ok(IndexEntry {
                        body: r.get(7)?,
                        updated_by: None,
                        ..index_entry(r)?
                    })
                },
            )?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        // The extra is what an id, a date and punctuation take up.
        let mut left = INDEX_CHARS;
        let memories: Vec<_> = candidates
            .into_iter()
            .take_while(|m| {
                let project = m.project.as_deref().unwrap_or_default();
                let body = m.body.as_deref().unwrap_or_default();
                let size = 130
                    + [&m.title, &m.summary, project, body]
                        .iter()
                        .map(|s| s.chars().count())
                        .sum::<usize>();
                let fits = left.checked_sub(size);
                left = fits.unwrap_or(0);
                fits.is_some()
            })
            .collect();
        let total: i64 = conn.query_row(
            &format!("SELECT count(*) FROM memories WHERE {visible}"),
            [&project],
            |r| r.get(0),
        )?;
        let projects = conn
            .prepare(
                "SELECT DISTINCT project FROM memories
                 WHERE deleted = 0 AND project IS NOT NULL ORDER BY project",
            )?
            .query_map([], |r| r.get(0))?
            .collect::<rusqlite::Result<_>>()?;
        let omitted = total as usize - memories.len();
        Ok(MemoryIndex {
            note: (omitted > 0).then(|| {
                format!(
                    "{omitted} more memories are not listed here. Use memory_search before you \
                     conclude that something isn't known, and when the user tells you something \
                     that may change what is saved."
                )
            }),
            omitted,
            memories,
            projects,
        })
    }

    /// Everything matching a filter, pinned first and then most recently changed.
    pub fn list(&self, filter: &Filter, limit: u32, offset: u32) -> Result<Listing> {
        let (condition, project) = match filter {
            Filter::All => ("deleted = 0 AND ?1 IS NULL", None),
            Filter::General => ("deleted = 0 AND project IS ?1", None),
            Filter::Project(p) => ("deleted = 0 AND project = ?1", normalize(p)),
            Filter::Deleted => ("deleted = 1 AND ?1 IS NULL", None),
        };
        let conn = self.conn();
        let memories = conn
            .prepare(&format!(
                "SELECT {ENTRY} FROM memories WHERE {condition}
                 ORDER BY pinned DESC, updated_at DESC, id DESC LIMIT ?2 OFFSET ?3"
            ))?
            .query_map(params![project, limit, offset], index_entry)?
            .collect::<rusqlite::Result<_>>()?;
        let total = conn.query_row(
            &format!("SELECT count(*) FROM memories WHERE {condition}"),
            [&project],
            |r| r.get(0),
        )?;
        let (all, general, deleted) = conn.query_row(
            "SELECT count(*) FILTER (WHERE deleted = 0),
                    count(*) FILTER (WHERE deleted = 0 AND project IS NULL),
                    count(*) FILTER (WHERE deleted = 1) FROM memories",
            [],
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)),
        )?;
        let projects = conn
            .prepare(
                "SELECT project, count(*) FROM memories
                 WHERE deleted = 0 AND project IS NOT NULL GROUP BY project ORDER BY project",
            )?
            .query_map([], |r| {
                Ok(ProjectCount {
                    name: r.get(0)?,
                    count: r.get(1)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        Ok(Listing {
            memories,
            total,
            all,
            general,
            deleted,
            projects,
        })
    }

    /// Destroys a memory and its whole history. This can't be undone.
    pub fn erase(&self, id: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute("DELETE FROM memories_fts WHERE rowid = (SELECT number FROM memories WHERE id = ?1)", [id])?;
            if tx.execute("DELETE FROM memories WHERE id = ?1", [id])? == 0 {
                return Err(Error::NotFound(format!("memory {id}")));
            }
            tx.execute("DELETE FROM revisions WHERE memory_id = ?1", [id])?;
            // Dreaming's reasons can quote the memories they are about.
            dream::forget(tx, id)?;
            tx.execute(&format!("INSERT INTO erased VALUES (?1, {NOW})"), [id])?;
            // Drops words left in the search index by earlier edits.
            tx.execute(
                "INSERT INTO memories_fts (memories_fts) VALUES ('optimize')",
                [],
            )?;
            Ok(())
        })?;
        // Old pages also linger in the write-ahead log until it is emptied.
        self.conn()
            .query_row("PRAGMA wal_checkpoint(TRUNCATE)", [], |_| Ok(()))?;
        Ok(())
    }
}

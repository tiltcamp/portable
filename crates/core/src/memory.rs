use crate::{
    Caller, Error, Result, Store,
    project::normalize,
    store::{NOW, new_id},
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::Serialize;

const MAX_TITLE: usize = 120;
const MAX_SUMMARY: usize = 300;
const MAX_BODY: usize = 64 * 1024;
const INDEX_ENTRIES: usize = 100;

#[derive(Clone, Debug, PartialEq, Serialize)]
pub struct Memory {
    pub id: String,
    /// Identifies this exact version; pass it back when changing the memory.
    pub revision: String,
    /// `None` means it applies everywhere.
    pub project: Option<String>,
    pub title: String,
    pub summary: String,
    pub body: String,
    pub updated_by: String,
    pub created_at: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct IndexEntry {
    pub id: String,
    pub project: Option<String>,
    pub title: String,
    pub summary: String,
    pub updated_at: String,
}

#[derive(Debug, Serialize)]
pub struct MemoryIndex {
    pub memories: Vec<IndexEntry>,
    /// Matching memories left out of `memories`; search still finds them.
    pub omitted: usize,
    /// Every project that has memories, so callers can reuse exact names.
    pub projects: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct SearchHit {
    #[serde(flatten)]
    pub entry: IndexEntry,
    pub snippet: String,
}

#[derive(Debug, Serialize)]
pub struct Revision {
    pub revision: String,
    pub parent: Option<String>,
    pub project: Option<String>,
    pub title: String,
    pub summary: String,
    pub body: String,
    pub deleted: bool,
    pub written_by: String,
    pub created_at: String,
}

pub(crate) struct Draft {
    pub project: Option<String>,
    pub title: String,
    pub summary: String,
    pub body: String,
}

impl Draft {
    /// Titles and summaries go into one-line index entries, so they are
    /// flattened to a single line.
    fn clean(self) -> Result<Self> {
        let line = |s: &str| {
            s.split(|c: char| c.is_whitespace() || c.is_control())
                .filter(|w| !w.is_empty())
                .collect::<Vec<_>>()
                .join(" ")
        };
        let draft = Draft {
            project: self.project.as_deref().and_then(normalize),
            title: line(&self.title),
            summary: line(&self.summary),
            body: self.body.trim().to_string(),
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
        if draft.body.is_empty() || draft.body.len() > MAX_BODY {
            return Err(Error::Invalid(format!(
                "body must be 1 to {MAX_BODY} bytes"
            )));
        }
        Ok(draft)
    }
}

const MEMORY: &str = "SELECT id, revision, project, title, summary, body, updated_by,
    created_at, updated_at FROM memories";

fn memory(r: &Row) -> rusqlite::Result<Memory> {
    Ok(Memory {
        id: r.get(0)?,
        revision: r.get(1)?,
        project: r.get(2)?,
        title: r.get(3)?,
        summary: r.get(4)?,
        body: r.get(5)?,
        updated_by: r.get(6)?,
        created_at: r.get(7)?,
        updated_at: r.get(8)?,
    })
}

fn index_entry(r: &Row) -> rusqlite::Result<IndexEntry> {
    Ok(IndexEntry {
        id: r.get(0)?,
        project: r.get(1)?,
        title: r.get(2)?,
        summary: r.get(3)?,
        updated_at: r.get(4)?,
    })
}

fn live(conn: &Connection, id: &str) -> Result<Memory> {
    conn.query_row(
        &format!("{MEMORY} WHERE id = ?1 AND deleted = 0"),
        [id],
        memory,
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("memory {id}")))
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
    fn commit(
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
        } = draft;
        tx.execute(
            &format!(
                "INSERT INTO revisions (id, memory_id, parent_id, project, title, summary, body,
                    deleted, client_id, client_name, device_id, created_at)
                 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, {NOW})"
            ),
            params![
                revision,
                id,
                parent,
                project,
                title,
                summary,
                body,
                deleted,
                caller.id,
                caller.name,
                self.device_id
            ],
        )?;
        tx.execute(
            "INSERT INTO memories (id, revision, project, title, summary, body, deleted,
                updated_by, created_at, updated_at)
             SELECT memory_id, id, project, title, summary, body, deleted, client_name,
                created_at, created_at FROM revisions WHERE id = ?1
             ON CONFLICT(id) DO UPDATE SET revision = excluded.revision,
                project = excluded.project, title = excluded.title, summary = excluded.summary,
                body = excluded.body, deleted = excluded.deleted,
                updated_by = excluded.updated_by, updated_at = excluded.updated_at",
            [&revision],
        )?;
        tx.execute("DELETE FROM memories_fts WHERE memory_id = ?1", [id])?;
        if !deleted {
            tx.execute(
                "INSERT INTO memories_fts (memory_id, title, summary, body) VALUES (?1, ?2, ?3, ?4)",
                params![id, title, summary, body],
            )?;
        }
        Ok(tx.query_row(&format!("{MEMORY} WHERE id = ?1"), [id], memory)?)
    }

    pub(crate) fn create_memory(&self, caller: &Caller, draft: Draft) -> Result<Memory> {
        let draft = draft.clean()?;
        self.write(|tx| self.commit(tx, caller, &new_id(), None, &draft, false))
    }

    pub(crate) fn read_memory(&self, id: &str) -> Result<Memory> {
        live(&self.conn(), id)
    }

    /// `edit` turns the current contents into the new ones.
    pub(crate) fn update_memory(
        &self,
        caller: &Caller,
        id: &str,
        base_revision: &str,
        edit: impl FnOnce(Memory) -> Draft,
    ) -> Result<Memory> {
        self.write(|tx| {
            let current = checked(tx, id, base_revision)?;
            let draft = edit(current).clean()?;
            self.commit(tx, caller, id, Some(base_revision), &draft, false)
        })
    }

    /// Hides a memory. Its history stays, so this can be undone.
    pub(crate) fn delete_memory(&self, caller: &Caller, id: &str, base: &str) -> Result<()> {
        self.write(|tx| {
            let Memory {
                project,
                title,
                summary,
                body,
                ..
            } = checked(tx, id, base)?;
            let draft = Draft {
                project,
                title,
                summary,
                body,
            };
            self.commit(tx, caller, id, Some(base), &draft, true)
                .map(drop)
        })
    }

    pub(crate) fn history(&self, id: &str) -> Result<Vec<Revision>> {
        let conn = self.conn();
        // rowid is insertion order; ids made in the same millisecond may not be.
        let mut stmt = conn.prepare(
            "SELECT id, parent_id, project, title, summary, body, deleted, client_name, created_at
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
                deleted: r.get(6)?,
                written_by: r.get(7)?,
                created_at: r.get(8)?,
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
    pub(crate) fn restore(&self, caller: &Caller, id: &str, revision: &str) -> Result<Memory> {
        self.write(|tx| {
            let draft = tx
                .query_row(
                    "SELECT project, title, summary, body FROM revisions
                     WHERE memory_id = ?1 AND id = ?2",
                    [id, revision],
                    |r| {
                        Ok(Draft {
                            project: r.get(0)?,
                            title: r.get(1)?,
                            summary: r.get(2)?,
                            body: r.get(3)?,
                        })
                    },
                )
                .optional()?
                .ok_or_else(|| Error::NotFound(format!("revision {revision} of memory {id}")))?;
            let head: String =
                tx.query_row("SELECT revision FROM memories WHERE id = ?1", [id], |r| {
                    r.get(0)
                })?;
            self.commit(tx, caller, id, Some(&head), &draft, false)
        })
    }

    /// With a project: its memories first, then the ones that apply everywhere.
    /// Without: general memories first, then every project's.
    pub(crate) fn memory_index(&self, project: Option<&str>) -> Result<MemoryIndex> {
        let project = project.and_then(normalize);
        let conn = self.conn();
        let visible = "deleted = 0 AND (?1 IS NULL OR project IS NULL OR project = ?1)";
        let memories: Vec<_> = conn
            .prepare(&format!(
                "SELECT id, project, title, summary, updated_at FROM memories WHERE {visible}
                 ORDER BY (project IS NULL) = (?1 IS NULL) DESC, updated_at DESC LIMIT ?2"
            ))?
            .query_map(params![project, INDEX_ENTRIES as i64], index_entry)?
            .collect::<rusqlite::Result<_>>()?;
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
        Ok(MemoryIndex {
            omitted: total as usize - memories.len(),
            memories,
            projects,
        })
    }

    pub(crate) fn search(
        &self,
        query: &str,
        project: Option<&str>,
        limit: usize,
    ) -> Result<Vec<SearchHit>> {
        let Some(query) = fts_query(query) else {
            return Err(Error::Invalid(
                "query needs at least one letter or number".into(),
            ));
        };
        let conn = self.conn();
        let mut stmt = conn.prepare(
            "SELECT m.id, m.project, m.title, m.summary, m.updated_at,
                    snippet(memories_fts, 3, '', '', ' … ', 32)
             FROM memories_fts JOIN memories m ON m.id = memories_fts.memory_id
             WHERE memories_fts MATCH ?1 AND (?2 IS NULL OR m.project IS NULL OR m.project = ?2)
             ORDER BY bm25(memories_fts, 0, 5, 3, 1) LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            params![query, project.and_then(normalize), limit as i64],
            |r| {
                Ok(SearchHit {
                    entry: index_entry(r)?,
                    snippet: r.get(5)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// Quotes each word so user text can't be read as FTS5 syntax. Any word may
/// match; ranking puts the memories matching more of them first.
fn fts_query(raw: &str) -> Option<String> {
    let words: Vec<_> = raw
        .split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .take(32)
        .map(|w| format!("\"{w}\"*"))
        .collect();
    (!words.is_empty()).then(|| words.join(" OR "))
}

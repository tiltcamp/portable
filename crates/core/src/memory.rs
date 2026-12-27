use crate::{
    Caller, Error, Result, Store,
    project::normalize,
    store::{NOW, new_id},
};
use rusqlite::{Connection, OptionalExtension, Row, Transaction, params};
use serde::Serialize;
use std::collections::HashSet;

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
    /// Other words someone might search for.
    #[serde(skip_serializing_if = "String::is_empty")]
    pub keywords: String,
    /// Always in the index, however many memories there are.
    #[serde(skip_serializing_if = "is_false")]
    pub pinned: bool,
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
    /// Only in the index, and only for short memories that apply everywhere.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub body: Option<String>,
    #[serde(skip_serializing_if = "is_false")]
    pub pinned: bool,
    pub updated_at: String,
}

fn is_false(b: &bool) -> bool {
    !b
}

#[derive(Debug, Serialize)]
pub struct MemoryIndex {
    /// Says there is more, for agents that would take this to be everything.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
    pub memories: Vec<IndexEntry>,
    /// Matching memories left out of `memories`; search still finds them.
    pub omitted: usize,
    /// Every project that has memories, so callers can reuse exact names.
    pub projects: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ProjectCount {
    pub name: String,
    pub count: i64,
}

/// One page of a full listing, with the totals needed to navigate it.
#[derive(Debug, Serialize)]
pub struct Listing {
    pub memories: Vec<IndexEntry>,
    /// Memories matching the filter, across all pages.
    pub total: i64,
    pub all: i64,
    pub general: i64,
    pub deleted: i64,
    pub projects: Vec<ProjectCount>,
}

pub(crate) enum Filter {
    All,
    General,
    Project(String),
    Deleted,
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
    pub keywords: String,
    pub pinned: bool,
    pub deleted: bool,
    pub written_by: String,
    pub created_at: String,
}

#[derive(PartialEq)]
pub(crate) struct Draft {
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
    pub(crate) fn clean(self) -> Result<Self> {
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

pub(crate) const MEMORY: &str = "SELECT id, revision, project, title, summary, body, keywords,
    pinned, updated_by, created_at, updated_at FROM memories";
const ENTRY: &str = "id, project, title, summary, pinned, updated_at";

pub(crate) fn memory(r: &Row) -> rusqlite::Result<Memory> {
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

fn index_entry(r: &Row) -> rusqlite::Result<IndexEntry> {
    Ok(IndexEntry {
        id: r.get(0)?,
        project: r.get(1)?,
        title: r.get(2)?,
        summary: r.get(3)?,
        body: None,
        pinned: r.get(4)?,
        updated_at: r.get(5)?,
    })
}

pub(crate) fn live(conn: &Connection, id: &str) -> Result<Memory> {
    conn.query_row(
        &format!("{MEMORY} WHERE id = ?1 AND deleted = 0"),
        [id],
        memory,
    )
    .optional()?
    .ok_or_else(|| Error::NotFound(format!("memory {id}")))
}

/// What one version of a memory said.
pub(crate) fn version(conn: &Connection, id: &str, revision: &str) -> Result<Draft> {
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
    pub(crate) fn commit(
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
                    keywords, pinned, deleted, client_id, client_name, device_id, created_at)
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
        tx.execute(
            "INSERT INTO memories (id, revision, project, title, summary, body, keywords,
                pinned, deleted, updated_by, created_at, updated_at)
             SELECT memory_id, id, project, title, summary, body, keywords, pinned, deleted, client_name,
                created_at, created_at FROM revisions WHERE id = ?1
             ON CONFLICT(id) DO UPDATE SET revision = excluded.revision,
                project = excluded.project, title = excluded.title, summary = excluded.summary,
                body = excluded.body, keywords = excluded.keywords, pinned = excluded.pinned,
                deleted = excluded.deleted,
                updated_by = excluded.updated_by, updated_at = excluded.updated_at",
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
        Ok(tx.query_row(&format!("{MEMORY} WHERE id = ?1"), [id], memory)?)
    }

    pub(crate) fn create_memory(&self, caller: &Caller, draft: Draft) -> Result<Memory> {
        let draft = draft.clean()?;
        self.write(|tx| self.commit(tx, caller, &new_id(), None, &draft, false))
    }

    pub(crate) fn similar_to(&self, id: &str) -> Result<Vec<IndexEntry>> {
        similar(&self.conn(), id)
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
        edit: impl FnOnce(Memory) -> Result<Draft>,
    ) -> Result<Memory> {
        self.write(|tx| {
            let current = checked(tx, id, base_revision)?;
            let draft = edit(current)?.clean()?;
            self.commit(tx, caller, id, Some(base_revision), &draft, false)
        })
    }

    /// Hides a memory. Its history stays, so this can be undone.
    pub(crate) fn delete_memory(&self, caller: &Caller, id: &str, base: &str) -> Result<()> {
        self.write(|tx| {
            let draft = checked(tx, id, base)?.into();
            self.commit(tx, caller, id, Some(base), &draft, true)
                .map(drop)
        })
    }

    pub(crate) fn history(&self, id: &str) -> Result<Vec<Revision>> {
        let conn = self.conn();
        // rowid is insertion order; ids made in the same millisecond may not be.
        let mut stmt = conn.prepare(
            "SELECT id, parent_id, project, title, summary, body, keywords, pinned, deleted, client_name,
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
    pub(crate) fn restore(&self, caller: &Caller, id: &str, revision: &str) -> Result<Memory> {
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
    pub(crate) fn memory_index(&self, project: Option<&str>) -> Result<MemoryIndex> {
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
                        body: r.get(6)?,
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

    /// Everything matching a filter, most recently changed first.
    pub(crate) fn list(&self, filter: &Filter, limit: u32, offset: u32) -> Result<Listing> {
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
                 ORDER BY updated_at DESC, id DESC LIMIT ?2 OFFSET ?3"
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
    pub(crate) fn erase(&self, id: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute("DELETE FROM memories_fts WHERE rowid = (SELECT number FROM memories WHERE id = ?1)", [id])?;
            if tx.execute("DELETE FROM memories WHERE id = ?1", [id])? == 0 {
                return Err(Error::NotFound(format!("memory {id}")));
            }
            tx.execute("DELETE FROM revisions WHERE memory_id = ?1", [id])?;
            // Dreaming's reasons can quote the memories they are about.
            tx.execute(
                "DELETE FROM dream_items WHERE number IN
                    (SELECT item FROM dream_effects WHERE memory_id = ?1)",
                [id],
            )?;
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
            "SELECT m.id, m.project, m.title, m.summary, m.pinned, m.updated_at,
                    snippet(memories_fts, 2, '', '', ' … ', 32)
             FROM memories_fts JOIN memories m ON m.number = memories_fts.rowid
             WHERE memories_fts MATCH ?1 AND (?2 IS NULL OR m.project IS NULL OR m.project = ?2)
             ORDER BY bm25(memories_fts, 5, 3, 1, 3) LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            params![query, project.and_then(normalize), limit as i64],
            |r| {
                Ok(SearchHit {
                    entry: index_entry(r)?,
                    snippet: r.get(6)?,
                })
            },
        )?;
        Ok(rows.collect::<rusqlite::Result<_>>()?)
    }
}

/// Words too common in questions to say what someone is looking for. Most
/// memories are about the user, so that says nothing either.
const COMMON: &str = " a about am an and any are as at be been but by can could did do does for from \
    had has have he her his how i if in into is it its me my of on or our she should so some than \
    that the their them then there these they this to us user users was we were what when where \
    which who whom whose why will with would you your ";

fn words(text: &str) -> Vec<String> {
    text.split(|c: char| !c.is_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_lowercase)
        .collect()
}

fn telling(words: Vec<String>) -> Vec<String> {
    let is_telling = |w: &String| !COMMON.contains(&format!(" {w} "));
    if words.iter().any(is_telling) {
        words.into_iter().filter(is_telling).collect()
    } else {
        words
    }
}

/// Quotes each word so user text can't be read as FTS5 syntax. Any word may
/// match; ranking puts the memories matching more of them first.
fn fts_query(raw: &str) -> Option<String> {
    let words: Vec<_> = telling(words(raw))
        .into_iter()
        .take(32)
        // One letter would match everything that starts with it.
        .map(|w| {
            if w.chars().count() > 1 {
                format!("\"{w}\"*")
            } else {
                format!("\"{w}\"")
            }
        })
        .collect();
    (!words.is_empty()).then(|| words.join(" OR "))
}

/// The words a memory is about, cut short so that "deploys" matches "deploying".
fn gist(title: &str, summary: &str) -> HashSet<String> {
    telling(words(&format!("{title} {summary}")))
        .into_iter()
        .map(|w| w.chars().take(5).collect())
        .collect()
}

/// Other memories that look like they cover the same subject.
pub(crate) fn similar(conn: &Connection, id: &str) -> Result<Vec<IndexEntry>> {
    let m = live(conn, id)?;
    let Some(query) = fts_query(&format!("{} {}", m.title, m.summary)) else {
        return Ok(Vec::new());
    };
    let near: Vec<_> = conn
        .prepare(
            "SELECT m.id, m.project, m.title, m.summary, m.pinned, m.updated_at
             FROM memories_fts JOIN memories m ON m.number = memories_fts.rowid
             WHERE memories_fts MATCH ?1 AND m.id <> ?2
                AND (?3 IS NULL OR m.project IS NULL OR m.project = ?3)
             ORDER BY bm25(memories_fts, 5, 3, 1, 3) LIMIT 10",
        )?
        .query_map(params![query, id, m.project], index_entry)?
        .collect::<rusqlite::Result<_>>()?;
    let about = gist(&m.title, &m.summary);
    Ok(near
        .into_iter()
        .filter(|other| {
            let theirs = gist(&other.title, &other.summary);
            let shared = about.intersection(&theirs).count();
            shared >= 2 && shared * 2 >= about.len().min(theirs.len())
        })
        .take(3)
        .collect())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Key;

    /// Looks through every table, including the search index's own storage.
    fn anywhere(store: &Store, needle: &str) -> bool {
        let conn = store.conn();
        let tables: Vec<String> = conn
            .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
            .unwrap()
            .query_map([], |r| r.get(0))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap();
        tables.iter().any(|table| {
            let mut stmt = conn.prepare(&format!("SELECT * FROM {table}")).unwrap();
            let columns = stmt.column_count();
            let mut rows = stmt.query([]).unwrap();
            while let Some(row) = rows.next().unwrap() {
                for i in 0..columns {
                    let bytes = match row.get_ref(i).unwrap() {
                        rusqlite::types::ValueRef::Text(b) | rusqlite::types::ValueRef::Blob(b) => {
                            b
                        }
                        _ => continue,
                    };
                    if bytes.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                        return true;
                    }
                }
            }
            false
        })
    }

    #[test]
    fn erase_leaves_no_trace_of_any_version() {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("t.db"), &Key::Raw([1; 32])).unwrap();
        let me = Caller::owner();
        let draft = |body: &str| Draft {
            project: None,
            title: "t".into(),
            summary: "s".into(),
            body: body.into(),
            keywords: String::new(),
            pinned: false,
        };
        let kept = store.create_memory(&me, draft("keepsake")).unwrap();
        let m = store.create_memory(&me, draft("zanzibar")).unwrap();
        store
            .update_memory(&me, &m.id, &m.revision, |_| Ok(draft("quixotic")))
            .unwrap();
        let material = store.gather(1_000).unwrap().memories;
        let number = material
            .iter()
            .find(|i| i.body == "quixotic")
            .unwrap()
            .memory;
        let plan = serde_json::from_value(serde_json::json!({ "changes": [], "questions": [
            { "memories": [number], "question": "Is wombat right?" }] }));
        store
            .apply(&me, "Test", &crate::store::new_id(), plan.unwrap())
            .unwrap();
        assert!(anywhere(&store, "wombat"));
        // The index stores whole words, so this also proves the check can see them.
        assert!(anywhere(&store, "zanzibar") && anywhere(&store, "quixot"));

        store.erase(&m.id).unwrap();
        assert!(!anywhere(&store, "zanzibar") && !anywhere(&store, "quixot"));
        assert!(!anywhere(&store, "wombat"));
        assert!(matches!(store.history(&m.id), Err(Error::NotFound(_))));
        assert!(matches!(store.erase(&m.id), Err(Error::NotFound(_))));
        assert_eq!(store.read_memory(&kept.id).unwrap().body, "keepsake");
        assert_eq!(store.search("keepsake", None, 5).unwrap().len(), 1);
        let wal = std::fs::metadata(dir.path().join("t.db-wal"))
            .unwrap()
            .len();
        assert_eq!(wal, 0);
    }
}

//! Finding memories by the words in them.

use super::{
    IndexEntry, SearchHit,
    project::normalize,
    storage::{index_entry, live},
};
use crate::{
    error::{Error, Result},
    store::Store,
};
use rusqlite::{Connection, params};
use std::collections::HashSet;

impl Store {
    pub fn search(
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
                    m.updated_by, snippet(memories_fts, 2, '', '', ' … ', 32)
             FROM memories_fts JOIN memories m ON m.number = memories_fts.rowid
             WHERE memories_fts MATCH ?1 AND (?2 IS NULL OR m.project IS NULL OR m.project = ?2)
             ORDER BY bm25(memories_fts, 5, 3, 1, 3) LIMIT ?3",
        )?;
        let rows = stmt.query_map(
            params![query, project.and_then(normalize), limit as i64],
            |r| {
                Ok(SearchHit {
                    entry: index_entry(r)?,
                    snippet: r.get(7)?,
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
pub fn similar(conn: &Connection, id: &str) -> Result<Vec<IndexEntry>> {
    let m = live(conn, id)?;
    let Some(query) = fts_query(&format!("{} {}", m.title, m.summary)) else {
        return Ok(Vec::new());
    };
    let near: Vec<_> = conn
        .prepare(
            "SELECT m.id, m.project, m.title, m.summary, m.pinned, m.updated_at, m.updated_by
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

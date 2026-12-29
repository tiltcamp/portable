//! What dreaming did and asked, and what the user says about it.

use super::plan::{CHANGED, UNUSED_ANSWERS};
use crate::{
    access::Caller,
    error::{Error, Result},
    memory::version,
    store::{NOW, Store, new_id},
    text::short,
};
use rusqlite::{Transaction, params};
use serde::Serialize;

/// Enough to decide whether it is worth dreaming.
#[derive(Debug, Serialize)]
pub struct State {
    pub memories: i64,
    /// Memories changed since it last succeeded, other than by dreaming.
    pub changed: i64,
    /// Questions answered but not yet acted on.
    pub answered: i64,
    /// Questions waiting for the user.
    pub questions: i64,
    /// Seconds since anything changed.
    pub quiet: Option<f64>,
    /// Seconds since the last attempt.
    pub last: Option<f64>,
}

#[derive(Debug, Serialize)]
pub struct Dream {
    pub id: String,
    pub created_at: String,
    /// Which AI did the thinking.
    pub ai: String,
    pub error: Option<String>,
    pub items: Vec<Item>,
}

/// One change, or one question.
#[derive(Debug, Serialize)]
pub struct Item {
    pub number: i64,
    pub kind: String,
    /// Why, or what it asks.
    pub text: String,
    pub undone: bool,
    /// For a question: waiting for the user.
    pub open: bool,
    pub answer: Option<String>,
    pub memories: Vec<Subject>,
}

#[derive(Debug, Serialize)]
pub struct Subject {
    pub id: String,
    pub title: String,
    pub deleted: bool,
    /// What a change replaced, and what with. Nothing, if it removed it.
    pub before: Option<Text>,
    pub after: Option<Text>,
}

/// Enough of a memory to recognise it.
#[derive(Debug, Serialize)]
pub struct Text {
    pub title: String,
    pub summary: String,
    pub body: String,
}

/// Erases every item about a memory, as they can quote it.
pub fn forget(tx: &Transaction, memory: &str) -> Result<()> {
    tx.execute(
        "DELETE FROM dream_items WHERE number IN
            (SELECT item FROM dream_subjects WHERE memory_id = ?1)",
        [memory],
    )?;
    Ok(())
}

impl Store {
    pub fn dream_failed(&self, error: &str) -> Result<()> {
        self.write(|tx| {
            tx.execute(
                &format!(
                    "INSERT INTO dreams (id, ai, error, created_at) VALUES (?1, '', ?2, {NOW})"
                ),
                [&new_id(), error],
            )?;
            Ok(())
        })
    }

    pub fn dream_state(&self) -> Result<State> {
        let since = |table: &str| {
            // Another computer's clock may be ahead.
            format!(
                "(SELECT abs(julianday('now') - julianday(max(created_at))) * 86400 FROM {table})"
            )
        };
        Ok(self.conn().query_row(
            &format!(
                "SELECT (SELECT count(*) FROM memories WHERE deleted = 0),
                    (SELECT count(*) FROM ({CHANGED})),
                    (SELECT count(*) FROM dream_items WHERE {UNUSED_ANSWERS}), {}, {},
                    (SELECT count(*) FROM dream_items i WHERE kind = 'question' AND answer IS NULL
                        AND NOT EXISTS (SELECT 1 FROM dream_subjects s JOIN memories m
                            ON m.id = s.memory_id WHERE s.item = i.number AND m.deleted))",
                since("revisions"),
                since("dreams"),
            ),
            [],
            |r| {
                Ok(State {
                    memories: r.get(0)?,
                    changed: r.get(1)?,
                    answered: r.get(2)?,
                    quiet: r.get(3)?,
                    last: r.get(4)?,
                    questions: r.get(5)?,
                })
            },
        )?)
    }

    pub fn dreams(&self, limit: u32) -> Result<Vec<Dream>> {
        let conn = self.conn();
        let mut dreams: Vec<Dream> = conn
            .prepare("SELECT id, created_at, ai, error FROM dreams ORDER BY rowid DESC LIMIT ?1")?
            .query_map([limit], |r| {
                Ok(Dream {
                    id: r.get(0)?,
                    created_at: r.get(1)?,
                    ai: r.get(2)?,
                    error: r.get(3)?,
                    items: Vec::new(),
                })
            })?
            .collect::<rusqlite::Result<_>>()?;
        let mut items = conn.prepare(
            "SELECT number, kind, text, undone_at IS NOT NULL, answer FROM dream_items
             WHERE dream_id = ?1 ORDER BY number",
        )?;
        // The revision an item made says what came of it, and its parent what was there.
        let mut subjects = conn.prepare(
            "SELECT m.id, m.title, m.deleted,
                    b.title, b.summary, substr(b.body, 1, 1000),
                    a.title, a.summary, substr(a.body, 1, 1000), a.deleted
             FROM dream_subjects s JOIN memories m ON m.id = s.memory_id
             LEFT JOIN revisions a ON a.dream_item = s.item AND a.memory_id = m.id
             LEFT JOIN revisions b ON b.id = a.parent_id
             WHERE s.item = ?1 ORDER BY s.rowid",
        )?;
        for dream in &mut dreams {
            dream.items = items
                .query_map([&dream.id], |r| {
                    Ok(Item {
                        number: r.get(0)?,
                        kind: r.get(1)?,
                        text: r.get(2)?,
                        undone: r.get(3)?,
                        open: false,
                        answer: r.get(4)?,
                        memories: Vec::new(),
                    })
                })?
                .collect::<rusqlite::Result<_>>()?;
            for item in &mut dream.items {
                item.memories = subjects
                    .query_map([item.number], |r| {
                        let text = |at: usize| -> rusqlite::Result<Option<Text>> {
                            let Some(title) = r.get(at)? else {
                                return Ok(None);
                            };
                            Ok(Some(Text {
                                title,
                                summary: r.get(at + 1)?,
                                body: r.get(at + 2)?,
                            }))
                        };
                        let removed: Option<bool> = r.get(9)?;
                        Ok(Subject {
                            id: r.get(0)?,
                            title: r.get(1)?,
                            deleted: r.get(2)?,
                            before: text(3)?,
                            after: if removed == Some(true) {
                                None
                            } else {
                                text(6)?
                            },
                        })
                    })?
                    .collect::<rusqlite::Result<_>>()?;
                item.open = item.kind == "question"
                    && item.answer.is_none()
                    && item.memories.iter().all(|m| !m.deleted);
            }
        }
        Ok(dreams)
    }

    /// Puts back what one change replaced, unless something has changed since.
    pub fn undo_dream(&self, caller: &Caller, item: i64) -> Result<()> {
        self.write(|tx| {
            let changes: Vec<(String, String, String, String)> = tx
                .prepare(
                    "SELECT r.memory_id, r.parent_id, r.id, m.revision
                     FROM revisions r JOIN memories m ON m.id = r.memory_id
                     JOIN dream_items i ON i.number = r.dream_item
                     WHERE i.number = ?1 AND i.undone_at IS NULL ORDER BY r.rowid",
                )?
                .query_map([item], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)))?
                .collect::<rusqlite::Result<_>>()?;
            if changes.is_empty() {
                return Err(Error::NotFound("a change that can be undone".into()));
            }
            for (id, before, after, current) in &changes {
                if current != after {
                    return Err(Error::Invalid(
                        "A memory it touched has changed since. Use that memory's history instead."
                            .into(),
                    ));
                }
                let draft = version(tx, id, before)?;
                self.commit(tx, caller, id, Some(after), &draft, false)?;
            }
            tx.execute(
                &format!("UPDATE dream_items SET undone_at = {NOW} WHERE number = ?1"),
                [item],
            )?;
            Ok(())
        })
    }

    /// Answers a question, for the next dream to act on. An empty answer dismisses it.
    pub fn answer_dream(&self, item: i64, answer: &str) -> Result<()> {
        self.write(|tx| {
            let changed = tx.execute(
                "UPDATE dream_items SET answer = ?2, answer_id = ?3
                 WHERE number = ?1 AND kind = 'question' AND used = 0",
                params![item, short(answer, 1_000), new_id()],
            )?;
            if changed == 0 {
                return Err(Error::NotFound("question".into()));
            }
            Ok(())
        })
    }
}

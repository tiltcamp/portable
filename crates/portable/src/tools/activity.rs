//! Which app used which tool, so that the user can see what was done in their
//! name. It doesn't hold what was sent or what came back, except for errors.

use super::Server;
use crate::{
    access::Caller,
    error::Result,
    store::{NOW, Store, new_id},
    text,
};
use rmcp::model::Tool;
use rusqlite::params;
use serde::Serialize;
use std::sync::Arc;

const KEPT: &str = "-30 days";
const CUT_OFF: &str = "It was stopped before it answered.";

/// Names are kept as they were, since apps and servers come and go.
#[derive(Serialize)]
pub struct Use {
    id: String,
    app: String,
    server: String,
    tool: String,
    /// Why it didn't work, if it didn't.
    error: Option<String>,
    /// Nothing while it is still going.
    finished_at: Option<String>,
    created_at: String,
}

/// A use that is still going. It is on record before the tool is asked to do
/// anything, and stays there if nobody waits for the answer.
pub struct Going {
    store: Arc<Store>,
    id: String,
    finished: bool,
}

pub fn begin(store: &Arc<Store>, app: &Caller, server: &Server, tool: &Tool) -> Result<Going> {
    let id = new_id();
    let notes = tool.annotations.as_ref();
    let title = tool.title.as_ref();
    let title = title.or(notes.and_then(|n| n.title.as_ref()));
    let shown = title.map_or(&*tool.name, |t| t);
    let conn = store.conn();
    conn.execute(
        &format!(
            "DELETE FROM tool_uses WHERE created_at < strftime('%Y-%m-%dT%H:%M:%fZ','now','{KEPT}')"
        ),
        [],
    )?;
    conn.execute(
        &format!(
            "INSERT INTO tool_uses (id, app, server, tool, created_at)
             VALUES (?1, ?2, ?3, ?4, {NOW})"
        ),
        params![id, app.name, server.name, text::short(shown, 100)],
    )?;
    Ok(Going {
        store: store.clone(),
        id,
        finished: false,
    })
}

impl Going {
    pub fn finish(mut self, error: Option<&str>) {
        self.end(error);
    }

    fn end(&mut self, error: Option<&str>) {
        self.finished = true;
        // The tool has done its work, so its answer matters more than this.
        let _ = self.store.conn().execute(
            &format!("UPDATE tool_uses SET error = ?2, finished_at = {NOW} WHERE id = ?1"),
            params![self.id, error.map(|e| text::short(e, 300))],
        );
    }
}

impl Drop for Going {
    fn drop(&mut self) {
        if !self.finished {
            self.end(Some(CUT_OFF));
        }
    }
}

/// For when Portable starts: nothing from before can still be going.
pub fn close(store: &Store) -> Result<()> {
    store.conn().execute(
        &format!("UPDATE tool_uses SET error = ?1, finished_at = {NOW} WHERE finished_at IS NULL"),
        [CUT_OFF],
    )?;
    Ok(())
}

/// The latest first, and whether there are more.
pub fn latest(store: &Store, limit: usize) -> Result<(Vec<Use>, bool)> {
    let conn = store.conn();
    let mut stmt = conn.prepare(
        "SELECT id, app, server, tool, error, finished_at, created_at
         FROM tool_uses ORDER BY id DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map([limit as i64 + 1], |r| {
        Ok(Use {
            id: r.get(0)?,
            app: r.get(1)?,
            server: r.get(2)?,
            tool: r.get(3)?,
            error: r.get(4)?,
            finished_at: r.get(5)?,
            created_at: r.get(6)?,
        })
    })?;
    let mut uses = rows.collect::<rusqlite::Result<Vec<_>>>()?;
    let more = uses.len() > limit;
    uses.truncate(limit);
    Ok((uses, more))
}

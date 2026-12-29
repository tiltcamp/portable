//! What the user's AI apps remember about them, and the user's say over it.

mod project;
mod search;
mod storage;
#[cfg(test)]
mod tests;

pub use search::similar;
pub use storage::{Draft, SELECT, erase, live, memory, settle, version};

use crate::{
    error::{Error, Result},
    operation::{Operation, op},
    store::Store,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::json;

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
    /// Who last changed what it says, which leaves out pinning it and `keywords`.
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
    /// Left out of the index to keep it short.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub updated_by: Option<String>,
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

pub enum Filter {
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

/// For an app that has just connected: how to use memory, and as much of the
/// index as fits. Apps may only show the start, so the first lines must stand
/// alone.
pub const INTRODUCTION: &str = "\
Portable is the user's memory, shared across all of their AI apps. At the start of a \
conversation, call memory_open to see what is known (pass the project you are working in, if \
any), then memory_read whatever is relevant. Save what the user asks you to remember, and what \
they would otherwise have to tell you again, with memory_create or memory_update. If you learn \
that a memory is wrong, correct it.";

pub fn introduction(store: &Store, limit: usize) -> Result<String> {
    let mut text = INTRODUCTION.to_string();
    let mut length = text.chars().count();
    let mut heading = "\n\nSome of what is known (memory_open has the rest):";
    for m in store.memory_index(None)?.memories {
        let scope = match m.project {
            // Which project they are in isn't known yet, so leave out the rest.
            Some(_) if !m.pinned => continue,
            Some(project) => format!("[{project}] "),
            None => String::new(),
        };
        let line = format!(
            "{heading}\n- {scope}{}: {} (id {})",
            m.title, m.summary, m.id
        );
        length += line.chars().count();
        if length > limit {
            break;
        }
        text.push_str(&line);
        heading = "";
    }
    Ok(text)
}

pub static OPERATIONS: &[Operation] = &[
    op!(
        "memory.open",
        Open,
        MemoryRead,
        [agent_tool, read_only],
        "Load the index of the user's shared memory: a title and one-line summary of what is \
         known, with the body too when it is short and applies everywhere. Call this at the start \
         of a conversation, then use memory_read for anything else that could affect what you do, \
         including how the user likes things done. This memory is shared across all of the user's \
         AI apps.",
        |p, caller, i| p.store.memory_index(i.project.as_deref())?
    ),
    op!(
        "memory.search",
        Search,
        MemoryRead,
        [agent_tool, read_only],
        "Search the full text of the user's shared memory. Best results first. It matches words, \
         not meaning, so include other words the memory might use.",
        |p, caller, i| {
            let limit = i.limit.unwrap_or(10).clamp(1, 50) as usize;
            let results = p.store.search(&i.query, i.project.as_deref(), limit)?;
            let mut found = json!({ "results": results });
            if results.is_empty() {
                found["hint"] = json!("Nothing has these words. Try others that mean the same.");
            }
            found
        }
    ),
    op!(
        "memory.read",
        Read,
        MemoryRead,
        [agent_tool, read_only],
        "Read one memory in full, including the revision needed to change it.",
        |p, caller, i| p.store.read_memory(&i.id)?
    ),
    op!(
        "memory.create",
        Create,
        MemoryWrite,
        [agent_tool],
        "Save something that will still matter in future conversations, in any of the user's AI \
         apps: what the user asks you to remember, and what they would otherwise have to tell you \
         again. Leave out what can easily be looked up. Say how you know it (such as \"said on 2 \
         May\"), and mark guesses as guesses. If a memory on the subject already exists, update \
         that instead.",
        |p, caller, i| {
            let saved = p.store.create_memory(
                caller,
                Draft {
                    project: i.project,
                    title: i.title,
                    summary: i.summary,
                    body: i.body,
                    keywords: i.keywords.unwrap_or_default(),
                    pinned: i.pinned.unwrap_or_default(),
                },
            )?;
            let similar = p.store.similar_to(&saved.id)?;
            let mut result = json!(saved);
            if !similar.is_empty() {
                result["similar"] = json!(similar);
                result["hint"] = json!(
                    "If one of `similar` covers the same thing, add this to it and delete this one."
                );
            }
            result
        }
    ),
    op!(
        "memory.update",
        Update,
        MemoryWrite,
        [agent_tool],
        "Correct or extend a memory, for instance when it turns out to be wrong. Fields you leave \
         out stay the same. For small changes use `append` or `replace`, so that nothing else is \
         lost. If it changed since you read it, you get the current version back to merge with.",
        |p, caller, i| p
            .store
            .update_memory(caller, &i.id, &i.base_revision, |m| {
                let body = match (i.body, i.append, i.replace) {
                    (body, None, None) => body.unwrap_or(m.body),
                    (None, Some(more), None) => format!("{}\n\n{}", m.body, more.trim()),
                    (None, None, Some(r)) => r.within(&m.body)?,
                    _ => {
                        return Err(Error::Invalid(
                            "use only one of body, append and replace".into(),
                        ));
                    }
                };
                Ok(Draft {
                    project: i.project.or(m.project),
                    title: i.title.unwrap_or(m.title),
                    summary: i.summary.unwrap_or(m.summary),
                    body,
                    keywords: i.keywords.unwrap_or(m.keywords),
                    pinned: i.pinned.unwrap_or(m.pinned),
                })
            })?
    ),
    op!(
        "memory.delete",
        Delete,
        MemoryWrite,
        [agent_tool, destructive],
        "Remove a memory that is wrong or no longer useful. The user can restore it.",
        |p, caller, i| {
            p.store.delete_memory(caller, &i.id, &i.base_revision)?;
            json!({ "deleted": i.id })
        }
    ),
    op!(
        "memory.history",
        Read,
        MemoryRead,
        [read_only],
        "List every version of a memory, newest first, including deleted ones.",
        |p, caller, i| json!({ "revisions": p.store.history(&i.id)? })
    ),
    op!(
        "memory.restore",
        Restore,
        MemoryWrite,
        [],
        "Make an earlier version of a memory current again.",
        |p, caller, i| p.store.restore(caller, &i.id, &i.revision)?
    ),
    op!(
        "memory.list",
        List,
        MemoryRead,
        [read_only],
        "Page through all memories, pinned first and then most recently changed, with totals.",
        |p, caller, i| {
            let filter = match (i.filter, i.project) {
                (_, Some(project)) => Filter::Project(project),
                (ListFilter::All, None) => Filter::All,
                (ListFilter::General, None) => Filter::General,
                (ListFilter::Deleted, None) => Filter::Deleted,
            };
            p.store
                .list(&filter, i.limit.unwrap_or(100).clamp(1, 500), i.offset)?
        }
    ),
    op!(
        "memory.erase",
        Read,
        Admin,
        [destructive],
        "Permanently destroy a memory and its history.",
        |p, caller, i| {
            p.store.erase(&i.id)?;
            json!({ "erased": i.id })
        }
    ),
];

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Open {
    /// The project you are working in: its git remote (e.g. github.com/owner/repo) if it
    /// has one, otherwise a short name. Omit when not working in a project.
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Search {
    /// Words to look for.
    query: String,
    /// Limit to this project plus general memories. Omit to search everything.
    project: Option<String>,
    /// Maximum results, 1 to 50. Defaults to 10.
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Read {
    /// The memory's id.
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Create {
    /// Short, specific name. At most 120 characters.
    title: String,
    /// One line giving the gist itself, such as "Flat white, oat milk" and not "How the user
    /// takes coffee". It may be all that gets read. At most 300 characters.
    summary: String,
    /// The memory itself, in Markdown.
    body: String,
    /// Set only if this matters to one project: its git remote (e.g. github.com/owner/repo)
    /// if it has one, otherwise a short name. Omit for anything true everywhere, such as
    /// the user's preferences.
    project: Option<String>,
    /// Other words someone might search for, such as "drink, espresso, morning" for a coffee
    /// order. At most 300 characters.
    keywords: Option<String>,
    /// Always show it in the index. Only when the user asks for that.
    pinned: Option<bool>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Update {
    /// The memory's id.
    id: String,
    /// The `revision` you got when you last read this memory.
    base_revision: String,
    /// New title.
    title: Option<String>,
    /// New one-line summary.
    summary: Option<String>,
    /// New body. Replaces the whole body.
    body: Option<String>,
    /// Text to add to the end of the body, as a new paragraph.
    append: Option<String>,
    /// Change one part of the body and leave the rest alone.
    replace: Option<Replace>,
    /// New search words. Replaces the old ones.
    keywords: Option<String>,
    /// Whether it is always in the index. Only change this when the user asks.
    pinned: Option<bool>,
    /// Move to this project. An empty string makes it apply everywhere.
    project: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Replace {
    /// Text now in the body, exactly. It must appear only once.
    old: String,
    /// What to put there instead.
    new: String,
}

impl Replace {
    fn within(&self, body: &str) -> Result<String> {
        match body.matches(&self.old).count() {
            _ if self.old.is_empty() => Err(Error::Invalid("replace.old is empty".into())),
            1 => Ok(body.replacen(&self.old, &self.new, 1)),
            0 => Err(Error::Invalid("replace.old isn't in the body".into())),
            n => Err(Error::Invalid(format!(
                "replace.old appears {n} times; include more of the text around it"
            ))),
        }
    }
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Delete {
    /// The memory's id.
    id: String,
    /// The `revision` you got when you last read this memory.
    base_revision: String,
}

#[derive(Default, Deserialize, JsonSchema)]
#[serde(rename_all = "lowercase")]
enum ListFilter {
    #[default]
    All,
    /// Not tied to a project.
    General,
    Deleted,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct List {
    #[serde(default)]
    filter: ListFilter,
    /// Only this project's memories. Overrides `filter`.
    project: Option<String>,
    /// Page size, 1 to 500. Defaults to 100.
    limit: Option<u32>,
    #[serde(default)]
    offset: u32,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Restore {
    /// The memory's id.
    id: String,
    /// The revision to bring back.
    revision: String,
}

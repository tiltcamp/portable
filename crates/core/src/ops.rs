//! Every operation Portable offers, defined once.

use crate::{
    Caller, Error, Result, Scope, Store, dream,
    memory::{Draft, Filter},
};
use schemars::{JsonSchema, schema_for};
use serde::{Deserialize, de::DeserializeOwned};
use serde_json::{Value, json};

pub struct Operation {
    /// Dotted name, e.g. `memory.search`.
    pub name: &'static str,
    /// Written for the agent deciding whether to call it.
    pub description: &'static str,
    pub scope: Scope,
    /// Whether agents see it as an MCP tool. Keep this set small.
    pub agent_tool: bool,
    pub read_only: bool,
    pub destructive: bool,
    pub input_schema: fn() -> Value,
    handler: fn(&Store, &Caller, Value) -> Result<Value>,
}

impl Operation {
    /// The only way to run an operation, so the permission check can't be skipped.
    pub fn run(&self, store: &Store, caller: &Caller, input: Value) -> Result<Value> {
        caller.require(self.scope)?;
        (self.handler)(store, caller, input)
    }
}

pub fn all() -> &'static [Operation] {
    OPERATIONS
}

pub fn find(name: &str) -> Option<&'static Operation> {
    OPERATIONS.iter().find(|op| op.name == name)
}

fn parse<T: DeserializeOwned>(input: Value) -> Result<T> {
    serde_json::from_value(input).map_err(|e| Error::Invalid(e.to_string()))
}

macro_rules! op {
    ($name:literal, $input:ty, $scope:ident, [$($flag:ident),*], $description:literal,
     |$store:ident, $caller:ident, $in:ident| $body:expr) => {
        Operation {
            name: $name,
            description: $description,
            scope: Scope::$scope,
            input_schema: || schema_for!($input).to_value(),
            handler: |$store, $caller, input| {
                let _ = $caller;
                let $in: $input = parse(input)?;
                Ok(json!($body))
            },
            $($flag: true,)*
            ..DEFAULTS
        }
    };
}

const DEFAULTS: Operation = Operation {
    name: "",
    description: "",
    scope: Scope::Admin,
    agent_tool: false,
    read_only: false,
    destructive: false,
    input_schema: || Value::Null,
    handler: |_, _, _| Ok(Value::Null),
};

static OPERATIONS: &[Operation] = &[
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
        |store, caller, i| store.memory_index(i.project.as_deref())?
    ),
    op!(
        "memory.search",
        Search,
        MemoryRead,
        [agent_tool, read_only],
        "Search the full text of the user's shared memory. Best results first. It matches words, \
         not meaning, so include other words the memory might use.",
        |store, caller, i| {
            let limit = i.limit.unwrap_or(10).clamp(1, 50) as usize;
            let results = store.search(&i.query, i.project.as_deref(), limit)?;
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
        |store, caller, i| store.read_memory(&i.id)?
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
        |store, caller, i| {
            let saved = store.create_memory(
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
            let similar = store.similar_to(&saved.id)?;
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
        |store, caller, i| store.update_memory(caller, &i.id, &i.base_revision, |m| {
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
        |store, caller, i| {
            store.delete_memory(caller, &i.id, &i.base_revision)?;
            json!({ "deleted": i.id })
        }
    ),
    op!(
        "memory.tidy",
        Nothing,
        MemoryWrite,
        [agent_tool, read_only],
        "Get everything needed to tidy the user's memory, when they ask for that: merging \
         duplicates, fixing unclear memories and removing worthless ones. Then call \
         memory_tidy_apply.",
        |store, caller, _i| json!({
            "instructions": dream::INSTRUCTIONS,
            "material": store.gather(100_000)?,
        })
    ),
    op!(
        "memory.tidy_apply",
        TidyApply,
        MemoryWrite,
        [agent_tool, destructive],
        "Carry out a plan made with memory_tidy. The user can undo each change in Portable. \
         Afterwards tell them briefly what changed, and ask them anything only they can settle.",
        |store, caller, i| store.apply(caller, &caller.name, &i.as_of, i.plan)?
    ),
    op!(
        "memory.history",
        Read,
        MemoryRead,
        [read_only],
        "List every version of a memory, newest first, including deleted ones.",
        |store, caller, i| json!({ "revisions": store.history(&i.id)? })
    ),
    op!(
        "memory.restore",
        Restore,
        MemoryWrite,
        [],
        "Make an earlier version of a memory current again.",
        |store, caller, i| store.restore(caller, &i.id, &i.revision)?
    ),
    op!(
        "memory.list",
        List,
        MemoryRead,
        [read_only],
        "Page through all memories, most recently changed first, with totals.",
        |store, caller, i| {
            let filter = match (i.filter, i.project) {
                (_, Some(project)) => Filter::Project(project),
                (ListFilter::All, None) => Filter::All,
                (ListFilter::General, None) => Filter::General,
                (ListFilter::Deleted, None) => Filter::Deleted,
            };
            store.list(&filter, i.limit.unwrap_or(100).clamp(1, 500), i.offset)?
        }
    ),
    op!(
        "memory.erase",
        Read,
        Admin,
        [destructive],
        "Permanently destroy a memory and its history.",
        |store, caller, i| {
            store.erase(&i.id)?;
            json!({ "erased": i.id })
        }
    ),
    op!(
        "dream.list",
        Limit,
        Admin,
        [read_only],
        "List what dreaming changed and why, newest first.",
        |store, caller, i| json!({ "dreams": store.dreams(i.limit.unwrap_or(20).clamp(1, 100))? })
    ),
    op!(
        "dream.undo",
        DreamItem,
        Admin,
        [],
        "Undo one change made by dreaming.",
        |store, caller, i| {
            store.undo_dream(caller, i.item)?;
            json!({ "undone": i.item })
        }
    ),
    op!(
        "dream.answer",
        Answer,
        Admin,
        [],
        "Answer a question from dreaming, or dismiss it with an empty answer.",
        |store, caller, i| {
            store.answer_dream(i.item, &i.answer)?;
            json!({ "answered": i.item })
        }
    ),
    op!(
        "client.create",
        CreateClient,
        Admin,
        [],
        "Register an AI app and issue its access token.",
        |store, caller, i| store.create_client(&i.name, i.read_only)?
    ),
    op!(
        "client.list",
        Nothing,
        Admin,
        [read_only],
        "List registered AI apps.",
        |store, caller, _i| json!({ "clients": store.list_clients()? })
    ),
    op!(
        "client.revoke",
        RevokeClient,
        Admin,
        [destructive],
        "Permanently disable an AI app's access token.",
        |store, caller, i| {
            store.revoke_client(&i.id)?;
            json!({ "revoked": i.id })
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
struct TidyApply {
    /// The `as_of` you got from memory_tidy.
    as_of: String,
    #[serde(flatten)]
    plan: dream::Plan,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Limit {
    /// 1 to 100. Defaults to 20.
    limit: Option<u32>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct DreamItem {
    item: i64,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Answer {
    item: i64,
    answer: String,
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

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct CreateClient {
    /// Display name, e.g. "Claude Code".
    name: String,
    /// Allow reading but not changing memory.
    #[serde(default)]
    read_only: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct RevokeClient {
    /// The client's id.
    id: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Nothing {}

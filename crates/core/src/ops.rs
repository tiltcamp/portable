//! Every operation Portable offers, defined once.

use crate::{
    Caller, Error, Result, Scope, Store,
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
         known. Call this at the start of a conversation, then use memory_read for anything \
         relevant. This memory is shared across all of the user's AI apps.",
        |store, caller, i| store.memory_index(i.project.as_deref())?
    ),
    op!(
        "memory.search",
        Search,
        MemoryRead,
        [agent_tool, read_only],
        "Search the full text of the user's shared memory. Best results first.",
        |store, caller, i| json!({
            "results": store.search(&i.query, i.project.as_deref(), i.limit.unwrap_or(10).clamp(1, 50) as usize)?
        })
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
        "Save something worth remembering in future conversations, in any of the user's AI \
         apps. Use it when the user asks you to remember something, or when something is \
         clearly worth keeping. If a memory on the subject already exists, update that instead.",
        |store, caller, i| store.create_memory(
            caller,
            Draft {
                project: i.project,
                title: i.title,
                summary: i.summary,
                body: i.body,
            }
        )?
    ),
    op!(
        "memory.update",
        Update,
        MemoryWrite,
        [agent_tool],
        "Correct or extend a memory. Fields you leave out stay the same. If it changed since \
         you read it, you get the current version back to merge with.",
        |store, caller, i| store.update_memory(caller, &i.id, &i.base_revision, |m| Draft {
            project: i.project.or(m.project),
            title: i.title.unwrap_or(m.title),
            summary: i.summary.unwrap_or(m.summary),
            body: i.body.unwrap_or(m.body),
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
    /// One line saying what this memory tells you, shown in the index. At most 300 characters.
    summary: String,
    /// The memory itself, in Markdown.
    body: String,
    /// Set only if this matters to one project: its git remote (e.g. github.com/owner/repo)
    /// if it has one, otherwise a short name. Omit for anything true everywhere, such as
    /// the user's preferences.
    project: Option<String>,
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
    /// Move to this project. An empty string makes it apply everywhere.
    project: Option<String>,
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

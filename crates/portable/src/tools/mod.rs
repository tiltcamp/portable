//! Tools from other MCP servers, which every connected app gets through
//! Portable. A server is set up once, here, and its tools are offered next to
//! Portable's own. What each offers is remembered, so listing never waits.

mod activity;
mod connection;
mod how;
mod icon;
mod shared;
mod sign_in;
#[cfg(test)]
mod tests;

pub use activity::close as close_activity;
pub use connection::{Running, stop_unused};
pub use shared::{
    Shared, catch_up, leave as leave_shared, prepare as prepare_shared, read as read_shared,
    take as take_shared, take_removal,
};
pub use sign_in::{PATH as SIGNED_IN, finish as finish_sign_in};

use crate::{
    access::{Caller, Scope},
    apps::{self, Kind},
    error::{Error, Result},
    operation::{Nothing, Operation, Portable, op},
    store::Store,
    text,
};
use connection::Failure;
use how::{How, Pasted};
use icon::Icons;
use rmcp::{
    ErrorData,
    model::{CallToolRequestParams, CallToolResult, ContentBlock, Tool},
    service::ServiceError,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};

/// The setting that holds [`Servers`], keys included.
const SETTING: &str = "tools";
/// Apps put their own name for Portable in front, and some allow 64 in all.
const MAX_NAME: usize = 48;
const MAX_ID: usize = 24;

#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
struct Servers(Vec<Server>);

#[derive(Clone, Serialize, Deserialize)]
struct Server {
    /// Goes in front of its tools' names, so it never changes.
    id: String,
    /// What it is known by on all of the user's computers.
    #[serde(default)]
    uid: String,
    name: String,
    how: How,
    on: bool,
    /// What it said it has when last asked.
    tools: Vec<Tool>,
    /// Those the user has switched off.
    off: BTreeSet<String>,
    /// Why it didn't work the last time it was needed.
    error: Option<String>,
    #[serde(default)]
    pass: Option<sign_in::Pass>,
    /// Set if signing in goes by way of an app of the user's own.
    #[serde(default)]
    own: Option<sign_in::OwnApp>,
    /// Whether it is waiting for the user to sign in.
    #[serde(default)]
    signed_out: bool,
    #[serde(default)]
    setup_version: shared::Version,
    #[serde(default)]
    pass_version: shared::Version,
}

impl Servers {
    fn load(store: &Store) -> Result<Self> {
        store.setting(SETTING)
    }

    fn get(&mut self, id: &str) -> Result<&mut Server> {
        self.0
            .iter_mut()
            .find(|s| s.id == id)
            .ok_or_else(|| Error::NotFound(format!("tool server \"{id}\"")))
    }
}

fn update(store: &Store, change: impl FnOnce(&mut Servers) -> Result<()>) -> Result<()> {
    shared::change(store, change)
}

/// Notes how a server last answered. It may have been removed meanwhile.
fn note(store: &Store, id: &str, outcome: std::result::Result<Vec<Tool>, String>) -> Result<()> {
    update(store, |servers| {
        if let Ok(server) = servers.get(id) {
            match outcome {
                Ok(tools) => {
                    server.tools = tools;
                    server.error = None;
                    server.signed_out = false;
                }
                Err(e) => server.error = Some(e),
            }
        }
        Ok(())
    })
}

fn note_signed_out(store: &Store, id: &str) -> Result<()> {
    update(store, |servers| {
        if let Ok(server) = servers.get(id) {
            server.signed_out = true;
            server.error = None;
        }
        Ok(())
    })
}

impl Server {
    /// What apps know a tool as. It holds only what every AI service accepts,
    /// and two underscores, which none of Portable's own tools have.
    fn public(&self, tool: &str) -> String {
        let plain: String = tool
            .chars()
            .map(|c| match c {
                'a'..='z' | 'A'..='Z' | '0'..='9' | '_' | '-' => c,
                _ => '_',
            })
            .collect();
        let name = format!("{}__{plain}", self.id);
        if plain == tool && name.len() <= MAX_NAME {
            return name;
        }
        // Tools that would now look the same still have to differ.
        let hash = &text::hex(&Sha256::digest(tool))[..8];
        format!("{:.*}_{hash}", MAX_NAME - 9, name)
    }

    fn offered(&self) -> impl Iterator<Item = &Tool> {
        let usable = |t: &&Tool| self.on && !self.off.contains(&*t.name);
        self.tools.iter().filter(usable)
    }

    /// Leaves out the keys: nobody needs to see them again.
    fn to_json(&self) -> Value {
        let tools: Vec<_> = self
            .tools
            .iter()
            .map(|t| {
                let notes = t.annotations.as_ref();
                let title = t.title.as_ref().or(notes.and_then(|n| n.title.as_ref()));
                json!({
                    "name": t.name,
                    "title": title,
                    "description": t.description,
                    "read_only": notes.and_then(|n| n.read_only_hint) == Some(true),
                    "on": !self.off.contains(&*t.name),
                })
            })
            .collect();
        json!({
            "id": self.id,
            "name": self.name,
            "runs": self.how.summary(),
            "on": self.on,
            "error": self.error,
            "signed_out": self.signed_out,
            "tools": tools,
        })
    }
}

/// The tools an app gets besides Portable's own.
pub fn offered(store: &Store, caller: &Caller) -> Result<Vec<Tool>> {
    if caller.require(Scope::Tools).is_err() {
        return Ok(Vec::new());
    }
    let mut all = Vec::new();
    for server in Servers::load(store)?.0 {
        all.extend(server.offered().map(|tool| {
            let mut shown = tool.clone();
            shown.name = server.public(&tool.name).into();
            shown
        }));
    }
    Ok(all)
}

/// One line on whose tools there are, for apps that look for a tool only when
/// they have reason to think it exists.
pub fn introduction(store: &Store, caller: &Caller) -> Result<Option<String>> {
    if caller.require(Scope::Tools).is_err() {
        return Ok(None);
    }
    let names: Vec<_> = Servers::load(store)?
        .0
        .iter()
        .filter(|s| s.offered().next().is_some())
        .map(|s| s.name.clone())
        .collect();
    let names = text::short(&names.join(", "), 400);
    Ok((!names.is_empty()).then(|| {
        format!("\n\nPortable also passes on tools from the user's other services: {names}.")
    }))
}

/// Uses a tool by the name apps know it as. What the server says comes back as
/// it is. Nothing, if there is no such tool.
pub async fn call(
    p: &Portable,
    caller: &Caller,
    request: CallToolRequestParams,
) -> Result<Option<CallToolResult>> {
    caller.require(Scope::Tools)?;
    let servers = Servers::load(&p.store)?.0;
    let Some((server, tool)) = servers.iter().find_map(|s| {
        let tool = s.offered().find(|t| s.public(&t.name) == request.name)?;
        Some((s, tool))
    }) else {
        return Ok(None);
    };
    let going = activity::begin(&p.store, caller, server, tool)?;
    let mut passed_on = CallToolRequestParams::new(tool.name.clone());
    passed_on.arguments = request.arguments;
    match pass_on(p, server, passed_on).await {
        Ok(result) => {
            let failed = result.is_error == Some(true);
            let said = result.content.iter().find_map(|c| c.as_text());
            let why = said.map_or("it didn't say why", |t| &t.text);
            going.finish(failed.then_some(why));
            Ok(Some(result))
        }
        Err(why) => {
            going.finish(Some(&why));
            let text = format!("{}: {why}", server.name);
            Ok(Some(CallToolResult::error(vec![ContentBlock::text(text)])))
        }
    }
}

async fn pass_on(
    p: &Portable,
    server: &Server,
    request: CallToolRequestParams,
) -> std::result::Result<CallToolResult, String> {
    let connection = p.tools.get(p, &server.id, &server.how).await;
    let connection = connection.map_err(|e| e.to_string())?;
    match connection.peer().call_tool(request).await {
        Ok(result) => Ok(result),
        // Trying again could do whatever it does twice.
        Err(ServiceError::McpError(ErrorData { message, .. })) => Err(message.into()),
        Err(e) if e.is_authorization_required() => {
            note_signed_out(&p.store, &server.id).map_err(|e| e.to_string())?;
            p.tools.stop(&server.id).await;
            Err(Failure::SignedOut(None).to_string())
        }
        Err(e) => Err(connection.explain(&e.to_string())),
    }
}

pub static OPERATIONS: &[Operation] = &[
    op!(
        "tool.list",
        Nothing,
        Admin,
        [read_only],
        "List the servers whose tools apps can use, and those found in other apps' settings.",
        async |p, _i| list(&p)?
    ),
    op!(
        "tool.add",
        Add,
        Admin,
        [],
        "Add a server, once it has answered. A command given here is run on this computer.",
        async |p, i| add(&p, i).await?
    ),
    op!(
        "tool.catalog",
        Nothing,
        Admin,
        [read_only],
        "List well-known servers, each run by the company it is for, that can be added.",
        |p, _caller, _i| catalog(p)?
    ),
    op!(
        "tool.import",
        Import,
        Admin,
        [],
        "Add a server that another app is already set up to use. The app keeps its own copy.",
        async |p, i| import(&p, i).await?
    ),
    op!(
        "tool.sign_in",
        One,
        Admin,
        [],
        "Get an address where the user can sign in to a server, in their browser.",
        async |p, i| {
            let server = Servers::load(&p.store)?.get(&i.server)?.clone();
            let How::Web { url, .. } = &server.how else {
                return Err(Error::Invalid("there is nothing to sign in to".into()));
            };
            let attempt = sign_in::prepare(&p, url, None, server.own.as_ref())
                .await
                .map_err(Error::Failed)?;
            json!({ "url": p.tools.attempts.expect(&i.server, attempt) })
        }
    ),
    op!(
        "tool.switch",
        Switch,
        Admin,
        [],
        "Turn a server, or one of its tools, on or off for every app.",
        async |p, i| switch(&p, i).await?
    ),
    op!(
        "tool.refresh",
        One,
        Admin,
        [],
        "Connect to a server afresh, and see what tools it has now.",
        async |p, i| refresh(&p, &i.server).await?
    ),
    op!(
        "tool.icon",
        One,
        Admin,
        [read_only],
        "Get the picture a server goes by, if it has one.",
        async |p, i| json!({ "image": Icons::load(&p.store)?.image(&i.server) })
    ),
    op!(
        "tool.activity",
        Latest,
        Admin,
        [read_only],
        "List which app used which tool, and whether it worked, for the last 30 days.",
        |p, caller, i| {
            let (uses, more) = activity::latest(&p.store, i.limit.clamp(1, 1000))?;
            json!({ "uses": uses, "more": more })
        }
    ),
    op!(
        "tool.remove",
        One,
        Admin,
        [destructive],
        "Forget a server, and any keys it was given.",
        async |p, i| remove(&p, &i.server).await?
    ),
];

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Add {
    /// As its instructions give it: a web address, a command, or JSON settings.
    what: String,
    /// Worked out if left out.
    #[serde(default)]
    name: Option<String>,
    /// Environment variables for a command, or headers for a web address.
    #[serde(default)]
    keys: BTreeMap<String, String>,
    /// For a service that only lets in apps it knows: one the user made there.
    #[serde(default)]
    app: Option<GivenApp>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct GivenApp {
    client_id: String,
    #[serde(default)]
    client_secret: Option<String>,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Import {
    app: Kind,
    /// What it is called there.
    name: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Switch {
    server: String,
    /// The whole server if left out.
    #[serde(default)]
    tool: Option<String>,
    on: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct One {
    server: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Latest {
    #[serde(default = "twenty")]
    limit: usize,
}

fn twenty() -> usize {
    20
}

fn list(p: &Portable) -> Result<Value> {
    let servers = Servers::load(&p.store)?.0;
    let mut seen: Vec<_> = servers.iter().map(|s| s.how.clone()).collect();
    let mut found = Vec::new();
    for (app, name, entry) in apps::servers(p)? {
        let how = How::read(&entry).and_then(|how| not_us(p, how));
        if let Ok(how) = &how {
            if seen.contains(how) {
                continue;
            }
            seen.push(how.clone());
        }
        found.push(json!({
            "app": app,
            "app_name": app.name(),
            "name": name,
            "runs": how.as_ref().map(How::summary).ok(),
            "problem": how.err().map(|e| e.to_string()),
        }));
    }
    let icons = Icons::load(&p.store)?;
    let shown = |s: &Server| {
        let mut shown = s.to_json();
        shown["icon"] = json!(icons.version(&s.id));
        shown
    };
    let servers: Vec<_> = servers.iter().map(shown).collect();
    Ok(json!({ "servers": servers, "found": found }))
}

/// A server that is easy to add because Portable already knows where it is.
/// `mise run catalog` checks that they are still there.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct Known {
    name: String,
    about: String,
    url: String,
    access: Access,
    /// Where to get a key, if it needs one.
    key_page: Option<String>,
    /// Whose app it takes. The same one does for everything from one company.
    app: Option<String>,
    /// What to ask for when signing in, if the server doesn't say.
    #[serde(default, skip_serializing)]
    scopes: Vec<String>,
}

#[derive(PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "kebab-case")]
enum Access {
    SignIn,
    Key,
    Open,
    /// It only lets in apps it knows, so the user has to make one there.
    OwnApp,
}

/// The best known first. It is part of the program, so that looking through it
/// tells nobody anything.
fn known() -> Vec<Known> {
    serde_json::from_str(include_str!("catalog.json")).expect("checked by a test")
}

fn catalog(p: &Portable) -> Result<Value> {
    let servers = Servers::load(&p.store)?.0;
    let has = |known: &Known| {
        let same = |s: &Server| matches!(&s.how, How::Web { url, .. } if *url == known.url);
        servers.iter().any(same)
    };
    let made = |family: &String| {
        let mut own = servers.iter().filter_map(|s| s.own.as_ref());
        own.any(|o| o.family == *family)
    };
    let known = known().into_iter().map(|k| {
        let mut shown = json!(k);
        shown["added"] = json!(has(&k));
        shown["app_made"] = json!(k.app.as_ref().is_some_and(made));
        shown
    });
    Ok(json!({ "servers": known.collect::<Vec<_>>(), "back": sign_in::back(p) }))
}

async fn add(p: &Portable, input: Add) -> Result<Value> {
    let Pasted { name, mut how } = how::parse(&input.what)?;
    how.give(input.keys);
    let name = match input.name.as_deref().map(text::line) {
        Some(given) if !given.is_empty() => given,
        _ => name,
    };
    connect(p, &name, how, input.app).await
}

async fn import(p: &Portable, input: Import) -> Result<Value> {
    let (_, name, entry) = apps::servers(p)?
        .into_iter()
        .find(|(app, name, _)| *app == input.app && *name == input.name)
        .ok_or_else(|| Error::NotFound(format!("\"{}\"", input.name)))?;
    connect(p, &name, How::read(&entry)?, None).await
}

/// Portable's tools by way of Portable would only be there twice.
fn not_us(p: &Portable, how: How) -> Result<How> {
    for key in how.keys() {
        let key = key.strip_prefix("Bearer ").unwrap_or(key);
        if p.store.identify(key)?.is_some() {
            return Err(Error::Invalid("that is Portable itself".into()));
        }
    }
    Ok(how)
}

/// The app of the user's own to sign in with: the one given, or the one they
/// made for something else from the same company.
fn own_app(
    how: &How,
    given: Option<GivenApp>,
    servers: &[Server],
) -> Result<Option<sign_in::OwnApp>> {
    let How::Web { url, headers } = how else {
        return Ok(None);
    };
    let known = known().into_iter().find(|k| k.url == *url);
    let family = known.as_ref().and_then(|k| k.app.clone());
    if let Some(given) = given {
        let id = given.client_id.trim().to_string();
        if id.is_empty() {
            return Err(Error::Invalid("the client ID is missing".into()));
        }
        let secret = given.client_secret.map(|s| s.trim().to_string());
        return Ok(Some(sign_in::OwnApp {
            family: family.unwrap_or_else(|| url.clone()),
            id,
            secret: secret.filter(|s| !s.is_empty()),
        }));
    }
    let (Some(known), Some(family)) = (known, family) else {
        return Ok(None);
    };
    if !headers.is_empty() {
        return Ok(None);
    }
    let mut made = servers.iter().filter_map(|s| s.own.as_ref());
    match made.find(|o| o.family == family) {
        Some(own) => Ok(Some(own.clone())),
        None => Err(Error::Invalid(format!(
            "{} only lets in apps it knows, so it takes some setting up first. The Tools page \
             in Portable shows how",
            known.name
        ))),
    }
}

/// Adds a server if it works, so that a typing mistake is never saved. One that
/// wants the user to sign in is added too, with the address for that.
async fn connect(p: &Portable, name: &str, how: How, app: Option<GivenApp>) -> Result<Value> {
    let how = not_us(p, how)?;
    let name = text::short(name, 60);
    let servers = Servers::load(&p.store)?.0;
    if let Some(same) = servers.iter().find(|s| s.how == how) {
        return Err(Error::Invalid(format!(
            "you already have this, as \"{}\"",
            same.name
        )));
    }
    let own = own_app(&how, app, &servers)?;
    let id = unique(&name, &servers);
    let opened = match own {
        // Some answer before anyone signs in, but then do nothing.
        Some(_) => Err(Failure::SignedOut(None)),
        None => connection::open(p, &id, &how).await,
    };
    let (connection, tools, attempt) = match opened {
        Ok((connection, tools)) => (Some(connection), tools, None),
        Err(Failure::SignedOut(challenge)) => {
            let How::Web { url, headers } = &how else {
                unreachable!("programs can't ask for this")
            };
            if !headers.is_empty() {
                return Err(Error::Failed("it didn't accept the key".into()));
            }
            let attempt = sign_in::prepare(p, url, challenge.as_deref(), own.as_ref());
            let attempt = attempt.await.map_err(Error::Failed)?;
            (None, Vec::new(), Some(attempt))
        }
        Err(e) => return Err(Error::Failed(e.to_string())),
    };
    let server_how = how.clone();
    let server = Server {
        id: id.clone(),
        uid: String::new(),
        name,
        how,
        on: true,
        tools,
        off: BTreeSet::new(),
        error: None,
        pass: None,
        own,
        signed_out: attempt.is_some(),
        setup_version: Default::default(),
        pass_version: Default::default(),
    };
    let mut shown = server.to_json();
    update(&p.store, |servers| {
        // Another may have been added while this one was starting.
        if servers.0.iter().any(|s| s.id == id) {
            return Err(Error::Invalid(
                "it was added twice at once; try again".into(),
            ));
        }
        servers.0.push(server);
        Ok(())
    })?;
    if let Some(connection) = connection {
        let info = connection.peer().peer_info();
        icon::look(&p.store, &id, &server_how, info);
        p.tools.keep(&id, connection).await;
    }
    if let Some(attempt) = attempt {
        shown["sign_in_url"] = json!(p.tools.attempts.expect(&id, attempt));
    }
    Ok(shown)
}

/// Short and plain, as it becomes part of every tool's name.
fn unique(name: &str, taken: &[Server]) -> String {
    let words: Vec<_> = name
        .split(|c: char| !c.is_ascii_alphanumeric())
        .filter(|w| !w.is_empty())
        .map(str::to_ascii_lowercase)
        .collect();
    let mut id = words.join("-");
    id.truncate(MAX_ID);
    let id = id.trim_end_matches('-');
    let id = if id.is_empty() { "tools" } else { id };
    let free = |id: &String| taken.iter().all(|s| s.id != *id);
    std::iter::once(id.to_string())
        .chain((2..).map(|n| format!("{id}-{n}")))
        .find(free)
        .expect("numbers don't run out")
}

async fn switch(p: &Portable, input: Switch) -> Result<Value> {
    update(&p.store, |servers| {
        let server = servers.get(&input.server)?;
        match input.tool.clone() {
            None => server.on = input.on,
            Some(tool) if !server.tools.iter().any(|t| t.name == tool) => {
                return Err(Error::NotFound(format!("tool \"{tool}\"")));
            }
            Some(tool) if input.on => drop(server.off.remove(&tool)),
            Some(tool) => drop(server.off.insert(tool)),
        }
        Ok(())
    })?;
    if input.tool.is_none() && !input.on {
        p.tools.stop(&input.server).await;
    }
    Ok(json!({ "server": input.server, "on": input.on }))
}

async fn refresh(p: &Portable, id: &str) -> Result<Value> {
    let how = Servers::load(&p.store)?.get(id)?.how.clone();
    p.tools.stop(id).await;
    let looked = Icons::load(&p.store)?.looked(id);
    match p.tools.get(p, id, &how).await {
        // Otherwise that has just begun.
        Ok(c) if looked => icon::look(&p.store, id, &how, c.peer().peer_info()),
        // Which shows in what comes back.
        Ok(_) | Err(Failure::SignedOut(_)) => {}
        Err(e) => return Err(Error::Failed(e.to_string())),
    }
    Ok(Servers::load(&p.store)?.get(id)?.to_json())
}

async fn remove(p: &Portable, id: &str) -> Result<Value> {
    update(&p.store, |servers| {
        servers.get(id)?;
        servers.0.retain(|s| s.id != id);
        Ok(())
    })?;
    icon::forget(&p.store, id)?;
    p.tools.stop(id).await;
    Ok(json!({ "removed": id }))
}

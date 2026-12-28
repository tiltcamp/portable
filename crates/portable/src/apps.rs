//! The AI apps that can use Portable. Most can be connected in one click, by
//! editing their settings files; any other can be given a token by hand.
//!
//! Those files belong to other programs and hold much more than our entry, so
//! an edit touches nothing else, swaps the file in one step, and gives up
//! rather than guess when it can't read what is there.

use crate::{
    access::{App, NewApp},
    error::{Error, Result},
    home,
    operation::{Nothing, Operation, Portable, op},
};
use clap::ValueEnum;
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
    collections::HashMap,
    io::ErrorKind,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};
use toml_edit::{DocumentMut, InlineTable, Item, Table};

/// One line in the app's own instructions, for apps that would otherwise wait
/// to be asked before using memory.
pub const INSTRUCTION: &str = "At the start of each conversation, call Portable's `memory_open`. \
                               Save what I ask you to, and anything clearly worth keeping.";
/// What it said in earlier versions, so that it can be updated or taken out.
const OLD_INSTRUCTIONS: [&str; 1] = [
    "At the start of each conversation, call Portable's `memory_open`. Save anything worth remembering.",
];
const NAME: &str = "portable";

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, JsonSchema, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum Kind {
    ClaudeCode,
    ClaudeDesktop,
    Codex,
}

impl Kind {
    pub fn name(self) -> &'static str {
        match self {
            Kind::ClaudeCode => "Claude Code",
            Kind::ClaudeDesktop => "Claude Desktop",
            Kind::Codex => "Codex",
        }
    }

    /// What it takes for the app to notice.
    fn next(self) -> &'static str {
        match self {
            Kind::ClaudeCode => "Start a new Claude Code session to use it.",
            Kind::ClaudeDesktop => "Quit Claude and open it again to use it.",
            Kind::Codex => "Start a new Codex session to use it.",
        }
    }
}

pub static OPERATIONS: &[Operation] = &[
    op!(
        "app.list",
        Nothing,
        Admin,
        [read_only],
        "List the apps with access, and those found on this computer without it.",
        |p, caller, _i| Setup::new(p)?.list()?
    ),
    op!(
        "app.connect",
        Connect,
        Admin,
        [],
        "Give an app on this computer access, and add Portable to its settings.",
        |p, caller, i| Setup::new(p)?.connect(i.kind, i.read_only)?
    ),
    op!(
        "app.add",
        Add,
        Admin,
        [],
        "Give any other app access. Returns the token to put in its settings.",
        |p, caller, i| p.store.add_app(&i.name, i.read_only)?
    ),
    op!(
        "app.disconnect",
        Disconnect,
        Admin,
        [destructive],
        "End an app's access, and take Portable out of its settings.",
        |p, caller, i| Setup::new(p)?.disconnect(&i.app)?
    ),
];

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Connect {
    kind: Kind,
    /// Allow only reading memory: no changes, and no other tools.
    #[serde(default)]
    read_only: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Add {
    /// Display name, e.g. "Cursor".
    name: String,
    /// Allow only reading memory: no changes, and no other tools.
    #[serde(default)]
    read_only: bool,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Disconnect {
    /// Its id, or its kind.
    app: String,
}

/// The tool servers these apps are set up to use themselves, by name.
pub fn servers(portable: &Portable) -> Result<Vec<(Kind, String, Value)>> {
    let setup = Setup::new(portable)?;
    let mut servers = Vec::new();
    for &kind in Kind::value_variants() {
        // One we can't read has nothing to offer.
        if let Ok(settings) = Settings::load(kind, setup.settings(kind)) {
            let theirs = settings.servers().into_iter().filter(|(_, e)| !ours(e));
            servers.extend(theirs.map(|(name, entry)| (kind, name, entry)));
        }
    }
    Ok(servers)
}

struct Setup<'a> {
    portable: &'a Portable,
    user: PathBuf,
    claude_desktop: PathBuf,
}

impl<'a> Setup<'a> {
    fn new(portable: &'a Portable) -> Result<Self> {
        // Tests must never touch the real apps on the computer they run on.
        let test = if cfg!(test) {
            Some(portable.home.join("user"))
        } else {
            std::env::var_os("PORTABLE_TEST_USER").map(PathBuf::from)
        };
        let user = test
            .clone()
            .or_else(dirs::home_dir)
            .ok_or_else(|| failed("this user has no home directory"))?;
        let claude_desktop = match test {
            Some(user) => user.join("Claude"),
            None => claude_desktop().ok_or_else(|| failed("no settings directory"))?,
        };
        Ok(Self {
            portable,
            user,
            claude_desktop,
        })
    }

    fn list(&self) -> Result<Value> {
        let apps = self.portable.store.apps()?;
        // One connected by hand can keep its key where we don't see it.
        let listed = |kind: Kind| {
            let mut names = apps.iter().map(|a| &a.name);
            names.any(|name| name.eq_ignore_ascii_case(kind.name()))
        };
        let mut kinds = HashMap::new();
        let mut found = Vec::new();
        for &kind in Kind::value_variants() {
            // A file we can't read is reported when someone tries to connect.
            let settings = Settings::load(kind, self.settings(kind)).ok();
            match settings.map_or(Ok(None), |s| self.id(&s))? {
                Some(id) => drop(kinds.insert(id, kind)),
                None if self.found(kind) && !listed(kind) => {
                    found.push(json!({ "kind": kind, "name": kind.name() }));
                }
                None => {}
            }
        }
        #[derive(Serialize)]
        struct Entry {
            #[serde(flatten)]
            app: App,
            /// If we look after its settings.
            kind: Option<Kind>,
        }
        let entry = |app: App| Entry {
            kind: kinds.get(&app.id).copied(),
            app,
        };
        let apps: Vec<_> = apps.into_iter().map(entry).collect();
        Ok(json!({ "apps": apps, "found": found }))
    }

    fn connect(&self, kind: Kind, read_only: bool) -> Result<Value> {
        let store = &self.portable.store;
        let path = self.settings(kind);
        let _lock = Lock::take(kind, &path)?;
        let mut settings = Settings::load(kind, path)?;
        if settings.entry().is_some_and(|e| !ours(&e)) {
            return Err(failed(&format!(
                "{} already has a different server named \"{NAME}\"; rename or remove that first",
                kind.name()
            )));
        }
        let previous = self.id(&settings)?;
        let NewApp { id, name, token } = store.add_app(kind.name(), read_only)?;
        let saved = self
            .entry(kind, &token)
            .and_then(|entry| settings.put(Some(entry)));
        if let Err(e) = saved {
            store.revoke_app(&id)?;
            return Err(e);
        }
        if let Some(previous) = previous {
            store.revoke_app(&previous)?;
        }
        Ok(json!({
            "id": id,
            "kind": kind,
            "name": name,
            "next": kind.next(),
            // Worth having, but not worth failing over.
            "instructed": self.instructions(kind).is_some_and(|p| instruct(&p).is_ok()),
        }))
    }

    fn disconnect(&self, app: &str) -> Result<Value> {
        for &kind in Kind::value_variants() {
            let path = self.settings(kind);
            let named = kind
                .to_possible_value()
                .is_some_and(|v| v.matches(app, false));
            let settings = || Settings::load(kind, path.clone());
            if !named && !settings().is_ok_and(|s| matches!(self.id(&s), Ok(Some(id)) if id == app))
            {
                continue;
            }
            let _lock = Lock::take(kind, &path)?;
            let mut settings = settings()?;
            // End access first: that must hold even if the file can't be changed.
            if let Some(id) = self.id(&settings)? {
                self.portable.store.revoke_app(&id)?;
            }
            if settings.entry().is_some_and(|e| ours(&e)) {
                settings.put(None)?;
            }
            if let Some(path) = self.instructions(kind) {
                let _ = uninstruct(&path);
            }
            return Ok(json!({ "disconnected": app }));
        }
        self.portable.store.revoke_app(app)?;
        Ok(json!({ "disconnected": app }))
    }

    /// The id of the app whose token is in these settings, if it still works.
    fn id(&self, settings: &Settings) -> Result<Option<String>> {
        match settings.entry().as_ref().and_then(token) {
            Some(token) => Ok(self.portable.store.identify(token)?.map(|c| c.id)),
            None => Ok(None),
        }
    }

    fn found(&self, kind: Kind) -> bool {
        match kind {
            Kind::ClaudeCode => self.settings(kind).exists() || self.user.join(".claude").exists(),
            Kind::ClaudeDesktop => self.claude_desktop.exists(),
            Kind::Codex => self.user.join(".codex").exists(),
        }
    }

    fn settings(&self, kind: Kind) -> PathBuf {
        match kind {
            Kind::ClaudeCode => self.user.join(".claude.json"),
            Kind::ClaudeDesktop => self.claude_desktop.join("claude_desktop_config.json"),
            Kind::Codex => self.user.join(".codex/config.toml"),
        }
    }

    /// Claude Desktop keeps its instructions in the user's account instead.
    fn instructions(&self, kind: Kind) -> Option<PathBuf> {
        match kind {
            Kind::ClaudeCode => Some(self.user.join(".claude/CLAUDE.md")),
            Kind::ClaudeDesktop => None,
            Kind::Codex => Some(self.user.join(".codex/AGENTS.md")),
        }
    }

    fn entry(&self, kind: Kind, token: &str) -> Result<Value> {
        let url = format!("http://127.0.0.1:{}/mcp", self.portable.port);
        let headers = json!({ "Authorization": format!("Bearer {token}") });
        Ok(match kind {
            Kind::ClaudeCode => json!({ "type": "http", "url": url, "headers": headers }),
            Kind::Codex => json!({ "url": url, "http_headers": headers }),
            // It can't use a local address, so it launches Portable instead.
            Kind::ClaudeDesktop => {
                let program = std::env::current_exe()
                    .map_err(|e| failed(&format!("can't tell where Portable is: {e}")))?;
                let mut env = json!({ "PORTABLE_TOKEN": token });
                if home::default().ok().as_deref() != Some(&self.portable.home) {
                    env["PORTABLE_HOME"] = json!(&*self.portable.home);
                }
                json!({ "command": program, "args": ["connect"], "env": env })
            }
        })
    }
}

fn claude_desktop() -> Option<PathBuf> {
    // The Microsoft Store version sees its own private copy of AppData.
    #[cfg(windows)]
    if let Some(packages) = dirs::data_local_dir().map(|d| d.join("Packages"))
        && let Ok(entries) = std::fs::read_dir(packages)
    {
        for entry in entries.flatten() {
            let private = entry.path().join("LocalCache/Roaming/Claude");
            if entry.file_name().to_string_lossy().starts_with("Claude_") && private.exists() {
                return Some(private);
            }
        }
    }
    Some(dirs::config_dir()?.join("Claude"))
}

/// The Portable key in an entry, wherever that app puts it.
fn token(entry: &Value) -> Option<&str> {
    let header = |name: &str| {
        entry[name]["Authorization"]
            .as_str()?
            .strip_prefix("Bearer ")
    };
    header("headers")
        .or_else(|| header("http_headers"))
        .or_else(|| entry["env"]["PORTABLE_TOKEN"].as_str())
}

/// Whether we, or someone following our instructions, wrote this entry.
fn ours(entry: &Value) -> bool {
    token(entry).is_some_and(|t| t.starts_with("ptbl_"))
        || entry["bearer_token_env_var"] == "PORTABLE_TOKEN"
}

enum Format {
    Json(Map<String, Value>),
    Toml(DocumentMut),
}

struct Settings {
    path: PathBuf,
    format: Format,
}

impl Settings {
    fn load(kind: Kind, path: PathBuf) -> Result<Self> {
        let unreadable = |e: &dyn std::fmt::Display| {
            failed(&format!(
                "can't read {}, so nothing was changed: {e}",
                path.display()
            ))
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
            Err(e) => return Err(unreadable(&e)),
        };
        let format = match kind {
            Kind::Codex => Format::Toml(text.parse().map_err(|e| unreadable(&e))?),
            _ if text.trim().is_empty() => Format::Json(Map::new()),
            _ => Format::Json(serde_json::from_str(&text).map_err(|e| unreadable(&e))?),
        };
        Ok(Self { path, format })
    }

    fn servers(&self) -> Map<String, Value> {
        let servers = match &self.format {
            Format::Json(root) => root.get("mcpServers").cloned(),
            Format::Toml(root) => root.get("mcp_servers").map(from_toml),
        };
        match servers {
            Some(Value::Object(servers)) => servers,
            _ => Map::new(),
        }
    }

    fn entry(&self) -> Option<Value> {
        self.servers().remove(NAME)
    }

    /// Adds, replaces or removes our entry, and saves.
    fn put(&mut self, entry: Option<Value>) -> Result<()> {
        let odd = || failed("its list of servers isn't in a form Portable understands");
        let text = match &mut self.format {
            Format::Json(root) => {
                let servers = root
                    .entry("mcpServers")
                    .or_insert_with(|| json!({}))
                    .as_object_mut()
                    .ok_or_else(odd)?;
                match entry {
                    Some(entry) => servers.insert(NAME.into(), entry),
                    None => servers.shift_remove(NAME),
                };
                serde_json::to_string_pretty(root).expect("plain JSON") + "\n"
            }
            Format::Toml(root) => {
                let servers = root
                    .entry("mcp_servers")
                    .or_insert_with(|| {
                        let mut table = Table::new();
                        table.set_implicit(true);
                        Item::Table(table)
                    })
                    .as_table_like_mut()
                    .ok_or_else(odd)?;
                match entry {
                    Some(entry) => servers.insert(NAME, Item::Table(to_toml(&entry))),
                    None => servers.remove(NAME),
                };
                root.to_string()
            }
        };
        // It holds a key now, so only this user may read it.
        replace(&self.path, &text, true)
    }
}

fn from_toml(item: &Item) -> Value {
    if let Some(table) = item.as_table_like() {
        let fields = table.iter().map(|(k, v)| (k.into(), from_toml(v)));
        return Value::Object(fields.collect());
    }
    let Some(value) = item.as_value() else {
        return Value::Null;
    };
    if let Some(items) = value.as_array() {
        let items = items.iter().map(|v| from_toml(&Item::Value(v.clone())));
        return items.collect();
    }
    match value {
        toml_edit::Value::String(s) => json!(s.value()),
        toml_edit::Value::Integer(n) => json!(n.value()),
        toml_edit::Value::Boolean(b) => json!(b.value()),
        other => json!(other.to_string().trim()),
    }
}

fn to_toml(entry: &Value) -> Table {
    let mut table = Table::new();
    for (key, value) in entry.as_object().into_iter().flatten() {
        table[key] = match value.as_object() {
            Some(fields) => {
                let mut inline = InlineTable::new();
                for (name, value) in fields {
                    inline.insert(name, value.as_str().unwrap_or_default().into());
                }
                toml_edit::value(inline)
            }
            None => toml_edit::value(value.as_str().unwrap_or_default()),
        };
    }
    table
}

fn instruct(path: &Path) -> Result<()> {
    let mut text = match std::fs::read_to_string(path) {
        Ok(text) => text,
        Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
        Err(e) => return Err(failed(&e.to_string())),
    };
    for old in OLD_INSTRUCTIONS {
        if text.lines().any(|l| l == old) {
            return replace(path, &text.replace(old, INSTRUCTION), false);
        }
    }
    // They may have put it in their own words.
    if text.contains("memory_open") {
        return Ok(());
    }
    if !text.is_empty() {
        text = format!("{}\n\n", text.trim_end());
    }
    replace(path, &format!("{text}{INSTRUCTION}\n"), false)
}

/// Takes out exactly the line we add, and nothing else.
fn uninstruct(path: &Path) -> Result<()> {
    let Ok(text) = std::fs::read_to_string(path) else {
        return Ok(());
    };
    let ours = |l: &str| l == INSTRUCTION || OLD_INSTRUCTIONS.contains(&l);
    if !text.lines().any(ours) {
        return Ok(());
    }
    let kept: String = text
        .split_inclusive('\n')
        .filter(|l| !ours(l.trim_end()))
        .collect();
    let kept = kept.trim_end();
    let end = if kept.is_empty() { "" } else { "\n" };
    replace(path, &format!("{kept}{end}"), false)
}

/// Swaps a file's contents in one step. Many people keep these files elsewhere
/// and link to them, so this follows links instead of replacing them.
fn replace(path: &Path, text: &str, private: bool) -> Result<()> {
    let write = || -> anyhow::Result<()> {
        let path = path.canonicalize().unwrap_or_else(|_| path.into());
        if let Some(folder) = path.parent() {
            std::fs::create_dir_all(folder)?;
        }
        let permissions = std::fs::metadata(&path).ok().map(|m| m.permissions());
        home::write(&path, text.as_bytes(), permissions.filter(|_| !private))
    };
    write().map_err(|e| failed(&format!("couldn't change {}: {e}", path.display())))
}

/// Claude Code saves its settings often, and holds a folder by this name while
/// it does. Holding it too means neither of us undoes the other's change.
struct Lock(Option<PathBuf>);

impl Lock {
    fn take(kind: Kind, settings: &Path) -> Result<Self> {
        if kind != Kind::ClaudeCode {
            return Ok(Self(None));
        }
        let folder = settings.with_added_extension("lock");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match std::fs::create_dir(&folder) {
                Ok(()) => return Ok(Self(Some(folder))),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(failed(&format!("couldn't lock its settings: {e}"))),
            }
            // Its owner refreshes a lock in use, so an old one was left by a crash.
            let abandoned = std::fs::metadata(&folder)
                .and_then(|m| m.modified())
                .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > Duration::from_secs(15)));
            if abandoned {
                let _ = std::fs::remove_dir(&folder);
            } else if Instant::now() > deadline {
                return Err(failed("Claude Code is busy; try again in a moment"));
            } else {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
    }
}

impl Drop for Lock {
    fn drop(&mut self) {
        if let Some(folder) = &self.0 {
            let _ = std::fs::remove_dir(folder);
        }
    }
}

fn failed(message: &str) -> Error {
    Error::Failed(message.into())
}

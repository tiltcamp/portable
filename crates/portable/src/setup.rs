//! Connects the AI apps on this computer by editing their settings files.
//!
//! These files belong to other programs and hold much more than our entry, so
//! an edit touches nothing else, swaps the file in one step, and gives up
//! rather than guess when it can't read what is there.

use crate::{runtime, vault};
use clap::ValueEnum;
use portable_core::{Caller, Error, Result, Store, ops};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};
use std::{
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

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize, ValueEnum)]
#[serde(rename_all = "kebab-case")]
pub enum App {
    ClaudeCode,
    ClaudeDesktop,
    Codex,
}

impl App {
    fn name(self) -> &'static str {
        match self {
            App::ClaudeCode => "Claude Code",
            App::ClaudeDesktop => "Claude Desktop",
            App::Codex => "Codex",
        }
    }

    /// What it takes for the app to notice.
    fn next(self) -> &'static str {
        match self {
            App::ClaudeCode => "Start a new Claude Code session to use it.",
            App::ClaudeDesktop => "Quit Claude and open it again to use it.",
            App::Codex => "Start a new Codex session to use it.",
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Connect {
    app: App,
    #[serde(default)]
    read_only: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Disconnect {
    app: App,
}

pub struct Setup<'a> {
    store: &'a Store,
    home: &'a Path,
    port: u16,
    user: PathBuf,
    claude_desktop: PathBuf,
}

impl<'a> Setup<'a> {
    pub fn new(store: &'a Store, home: &'a Path, port: u16) -> Result<Self> {
        // Tests must never touch the real apps on the computer they run on.
        let test = std::env::var_os("PORTABLE_TEST_USER").map(PathBuf::from);
        let user = test
            .clone()
            .or_else(dirs::home_dir)
            .ok_or_else(|| invalid("this user has no home directory"))?;
        let claude_desktop = match test {
            Some(user) => user.join("Claude"),
            None => claude_desktop().ok_or_else(|| invalid("no settings directory"))?,
        };
        Ok(Self {
            store,
            home,
            port,
            user,
            claude_desktop,
        })
    }

    pub fn run(&self, action: &str, input: Value) -> Result<Value> {
        fn parse<T: serde::de::DeserializeOwned>(input: Value) -> Result<T> {
            serde_json::from_value(input).map_err(|e| invalid(&e.to_string()))
        }
        match action {
            "list" => self.list(),
            "connect" => {
                let i: Connect = parse(input)?;
                self.connect(i.app, i.read_only)
            }
            "disconnect" => self.disconnect(parse::<Disconnect>(input)?.app),
            _ => Err(Error::NotFound("operation".into())),
        }
    }

    fn list(&self) -> Result<Value> {
        let mut apps = Vec::new();
        for &app in App::value_variants() {
            // A file we can't read is reported when someone tries to connect.
            let settings = Settings::load(app, self.settings(app)).ok();
            let client = settings.map_or(Ok(None), |s| self.client(&s))?;
            apps.push(json!({
                "app": app,
                "name": app.name(),
                "found": self.found(app),
                "client_id": client.map(|c| c.id),
            }));
        }
        Ok(json!({ "apps": apps }))
    }

    fn connect(&self, app: App, read_only: bool) -> Result<Value> {
        let path = self.settings(app);
        let _lock = Lock::take(app, &path)?;
        let mut settings = Settings::load(app, path)?;
        if settings.entry().is_some_and(|e| !ours(&e)) {
            return Err(invalid(&format!(
                "{} already has a different server named \"{NAME}\"; rename or remove that first",
                app.name()
            )));
        }
        let previous = self.client(&settings)?;
        let client = self.operate(
            "client.create",
            json!({ "name": app.name(), "read_only": read_only }),
        )?;
        let token = client["token"].as_str().unwrap_or_default();
        let saved = self
            .entry(app, token)
            .and_then(|entry| settings.put(Some(entry)));
        if let Err(e) = saved {
            self.operate("client.revoke", json!({ "id": client["id"] }))?;
            return Err(e);
        }
        if let Some(previous) = previous {
            self.operate("client.revoke", json!({ "id": previous.id }))?;
        }
        Ok(json!({
            "app": app,
            "name": app.name(),
            "client_id": client["id"],
            "next": app.next(),
            // Worth having, but not worth failing over.
            "instructed": self.instructions(app).is_some_and(|p| instruct(&p).is_ok()),
        }))
    }

    fn disconnect(&self, app: App) -> Result<Value> {
        let path = self.settings(app);
        let _lock = Lock::take(app, &path)?;
        let mut settings = Settings::load(app, path)?;
        let client = self.client(&settings)?;
        // End access first: that must hold even if the file can't be changed.
        if let Some(client) = client {
            self.operate("client.revoke", json!({ "id": client.id }))?;
        }
        if settings.entry().is_some_and(|e| ours(&e)) {
            settings.put(None)?;
        }
        if let Some(path) = self.instructions(app) {
            let _ = uninstruct(&path);
        }
        Ok(json!({ "app": app, "name": app.name() }))
    }

    fn operate(&self, operation: &str, input: Value) -> Result<Value> {
        ops::find(operation)
            .expect("a core operation")
            .run(self.store, &Caller::owner(), input)
    }

    /// The active client whose key is in these settings.
    fn client(&self, settings: &Settings) -> Result<Option<Caller>> {
        match settings.entry().as_ref().and_then(token) {
            Some(token) => self.store.identify(token),
            None => Ok(None),
        }
    }

    fn found(&self, app: App) -> bool {
        match app {
            App::ClaudeCode => self.settings(app).exists() || self.user.join(".claude").exists(),
            App::ClaudeDesktop => self.claude_desktop.exists(),
            App::Codex => self.user.join(".codex").exists(),
        }
    }

    fn settings(&self, app: App) -> PathBuf {
        match app {
            App::ClaudeCode => self.user.join(".claude.json"),
            App::ClaudeDesktop => self.claude_desktop.join("claude_desktop_config.json"),
            App::Codex => self.user.join(".codex/config.toml"),
        }
    }

    /// Claude Desktop keeps its instructions in the user's account instead.
    fn instructions(&self, app: App) -> Option<PathBuf> {
        match app {
            App::ClaudeCode => Some(self.user.join(".claude/CLAUDE.md")),
            App::ClaudeDesktop => None,
            App::Codex => Some(self.user.join(".codex/AGENTS.md")),
        }
    }

    fn entry(&self, app: App, token: &str) -> Result<Value> {
        let url = format!("http://127.0.0.1:{}/mcp", self.port);
        let headers = json!({ "Authorization": format!("Bearer {token}") });
        Ok(match app {
            App::ClaudeCode => json!({ "type": "http", "url": url, "headers": headers }),
            App::Codex => json!({ "url": url, "http_headers": headers }),
            // It can't use a local address, so it launches Portable instead.
            App::ClaudeDesktop => {
                let program = std::env::current_exe()
                    .map_err(|e| invalid(&format!("can't tell where Portable is: {e}")))?;
                let mut env = json!({ "PORTABLE_TOKEN": token });
                if vault::default_home().ok().as_deref() != Some(self.home) {
                    env["PORTABLE_HOME"] = json!(self.home);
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
    fn load(app: App, path: PathBuf) -> Result<Self> {
        let unreadable = |e: &dyn std::fmt::Display| {
            invalid(&format!(
                "can't read {}, so nothing was changed: {e}",
                path.display()
            ))
        };
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(e) if e.kind() == ErrorKind::NotFound => String::new(),
            Err(e) => return Err(unreadable(&e)),
        };
        let format = match app {
            App::Codex => Format::Toml(text.parse().map_err(|e| unreadable(&e))?),
            _ if text.trim().is_empty() => Format::Json(Map::new()),
            _ => Format::Json(serde_json::from_str(&text).map_err(|e| unreadable(&e))?),
        };
        Ok(Self { path, format })
    }

    fn entry(&self) -> Option<Value> {
        match &self.format {
            Format::Json(root) => root.get("mcpServers")?.get(NAME).cloned(),
            Format::Toml(root) => {
                let entry = root.get("mcp_servers")?.get(NAME)?.as_table_like()?;
                let mut value = json!({});
                for (key, item) in entry.iter() {
                    if let Some(text) = item.as_str() {
                        value[key] = json!(text);
                    } else if let Some(table) = item.as_table_like() {
                        for (name, item) in table.iter() {
                            value[key][name] = json!(item.as_str());
                        }
                    }
                }
                Some(value)
            }
        }
    }

    /// Adds, replaces or removes our entry, and saves.
    fn put(&mut self, entry: Option<Value>) -> Result<()> {
        let odd = || invalid("its list of servers isn't in a form Portable understands");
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
        Err(e) => return Err(invalid(&e.to_string())),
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
        let permissions = std::fs::metadata(&path).map(|m| m.permissions()).ok();
        let staged = path.with_added_extension("portable");
        runtime::write_private(&staged, text.as_bytes())?;
        if !private && let Some(permissions) = permissions {
            std::fs::set_permissions(&staged, permissions)?;
        }
        std::fs::rename(&staged, &path)?;
        Ok(())
    };
    write().map_err(|e| invalid(&format!("couldn't change {}: {e}", path.display())))
}

/// Claude Code saves its settings often, and holds a folder by this name while
/// it does. Holding it too means neither of us undoes the other's change.
struct Lock(Option<PathBuf>);

impl Lock {
    fn take(app: App, settings: &Path) -> Result<Self> {
        if app != App::ClaudeCode {
            return Ok(Self(None));
        }
        let folder = settings.with_added_extension("lock");
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match std::fs::create_dir(&folder) {
                Ok(()) => return Ok(Self(Some(folder))),
                Err(e) if e.kind() == ErrorKind::AlreadyExists => {}
                Err(e) => return Err(invalid(&format!("couldn't lock its settings: {e}"))),
            }
            // Its owner refreshes a lock in use, so an old one was left by a crash.
            let abandoned = std::fs::metadata(&folder)
                .and_then(|m| m.modified())
                .is_ok_and(|at| at.elapsed().is_ok_and(|age| age > Duration::from_secs(15)));
            if abandoned {
                let _ = std::fs::remove_dir(&folder);
            } else if Instant::now() > deadline {
                return Err(invalid("Claude Code is busy; try again in a moment"));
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

fn invalid(message: &str) -> Error {
    Error::Invalid(message.into())
}

//! The command line: a client of the server's HTTP API.

use crate::{
    connect, runtime, runtime::Runtime, server, service, service::Service, setup, vault, web,
};
use anyhow::{Context, Result, bail};
use clap::{Args, Parser, Subcommand};
use serde_json::{Value, json};
use std::{
    io::Read,
    path::{Path, PathBuf},
    process::Command as Process,
    time::{Duration, Instant},
};

/// PORT on a phone keypad.
pub const DEFAULT_PORT: u16 = 7678;

#[derive(Parser)]
#[command(
    name = "portable",
    version,
    about = "Your memory, shared by every AI app you use"
)]
struct Cli {
    /// Print the raw JSON result
    #[arg(long, global = true)]
    json: bool,
    /// Keep data here instead of the usual place
    #[arg(long, global = true, env = "PORTABLE_HOME", value_name = "DIR")]
    home: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Run the server
    Serve {
        #[arg(long, default_value_t = DEFAULT_PORT)]
        port: u16,
        /// Unlock with the passphrase in this file, not the OS keychain
        #[arg(long, env = "PORTABLE_PASSPHRASE_FILE", value_name = "FILE")]
        passphrase_file: Option<PathBuf>,
        /// Set by `install`: running unattended
        #[arg(long, hide = true)]
        service: bool,
    },
    /// Run in the background from now on, starting at login (also upgrades)
    Install {
        /// Defaults to the one used last time, or 7678
        #[arg(long)]
        port: Option<u16>,
        /// Unlock with the passphrase in this file, not the OS keychain
        #[arg(long, env = "PORTABLE_PASSPHRASE_FILE", value_name = "FILE")]
        passphrase_file: Option<PathBuf>,
        /// Do nothing if this version, or a newer one, is already running
        #[arg(long)]
        if_needed: bool,
    },
    /// Stop running in the background; your memories are kept
    Uninstall {
        /// Also destroy every memory and the key that unlocks them
        #[arg(long)]
        delete_memories: bool,
    },
    /// Open Portable in your browser, signed in
    Open {
        /// Print the link instead; it works once, within two minutes
        #[arg(long)]
        print: bool,
    },
    /// Check that the server is running
    Status,
    /// Connect an app that can only launch programs, such as Claude Desktop
    #[command(after_help = "The app launches this itself, with its token in PORTABLE_TOKEN.")]
    Connect,
    /// Read and change memories
    #[command(subcommand)]
    Memory(Memory),
    /// Tidy your memories with an AI you choose (set it up with `portable open`)
    #[command(subcommand)]
    Dream(Dream),
    /// Set up the AI apps on this computer to use Portable
    #[command(subcommand)]
    App(App),
    /// Manage access by hand, for any other app
    #[command(subcommand)]
    Client(Client),
}

#[derive(Args)]
struct Project {
    /// Git remote or name; `.` means the current directory's project
    #[arg(long)]
    project: Option<String>,
}

#[derive(Subcommand)]
enum Memory {
    /// Show the index of what is known
    Open(Project),
    /// Search the full text
    Search {
        #[arg(allow_hyphen_values = true)]
        query: String,
        #[command(flatten)]
        project: Project,
        #[arg(long)]
        limit: Option<u32>,
    },
    /// Show one memory
    Read { id: String },
    /// Save a new memory
    Create {
        #[arg(long, allow_hyphen_values = true)]
        title: String,
        #[arg(long, allow_hyphen_values = true)]
        summary: String,
        /// Markdown text; `-` reads standard input
        #[arg(long, allow_hyphen_values = true)]
        body: String,
        /// Other words you might search for
        #[arg(long, allow_hyphen_values = true)]
        keywords: Option<String>,
        /// Always show it to your apps
        #[arg(long)]
        pinned: bool,
        #[command(flatten)]
        project: Project,
    },
    /// Change a memory; anything left out stays the same
    Update {
        id: String,
        /// The revision you last read
        #[arg(long)]
        base_revision: String,
        #[arg(long, allow_hyphen_values = true)]
        title: Option<String>,
        #[arg(long, allow_hyphen_values = true)]
        summary: Option<String>,
        /// Markdown text; `-` reads standard input
        #[arg(long, allow_hyphen_values = true)]
        body: Option<String>,
        /// Text to add at the end; `-` reads standard input
        #[arg(long, allow_hyphen_values = true, conflicts_with = "body")]
        append: Option<String>,
        /// Other words you might search for
        #[arg(long, allow_hyphen_values = true)]
        keywords: Option<String>,
        /// Whether to always show it to your apps
        #[arg(long)]
        pinned: Option<bool>,
        #[command(flatten)]
        project: Project,
    },
    /// Remove a memory (undo with `restore`)
    Delete {
        id: String,
        #[arg(long)]
        base_revision: String,
    },
    /// List every version of a memory
    History { id: String },
    /// Bring back an earlier version
    Restore { id: String, revision: String },
    /// Destroy a memory and its history for good
    Erase {
        id: String,
        /// Confirm; there is no undo
        #[arg(long, required = true)]
        yes: bool,
    },
}

#[derive(Subcommand)]
enum Dream {
    /// Start one now
    Start,
    /// Show what was changed, and why
    List,
    /// Undo one change
    Undo { item: i64 },
}

#[derive(Subcommand)]
enum App {
    /// Show which apps are here and which are connected
    List,
    /// Give an app its own access and add Portable to its settings
    Connect {
        app: setup::App,
        /// Allow reading but not changing memory
        #[arg(long)]
        read_only: bool,
    },
    /// End an app's access and take Portable out of its settings
    Disconnect { app: setup::App },
}

#[derive(Subcommand)]
enum Client {
    /// Register an app and print its access token once
    Add {
        name: String,
        #[arg(long)]
        read_only: bool,
    },
    /// List registered apps
    List,
    /// Disable an app's token
    Revoke { id: String },
}

pub fn run() -> Result<()> {
    let cli = Cli::parse();
    let home = vault::prepare_home(cli.home)?;
    let (operation, input) = match cli.command {
        Command::Serve {
            port,
            passphrase_file,
            service,
        } => {
            if service {
                crate::ai::unattended();
                service::detach_console()?;
            }
            let result = server::serve(&home, port, passphrase_file.as_deref());
            if service {
                service::report(&home, &result);
            }
            return result;
        }
        Command::Install {
            port,
            passphrase_file,
            if_needed,
        } => {
            let service = Service::new(&home)?;
            if if_needed && up_to_date(&home, &service) {
                if service.installed() {
                    service.forget_saved();
                }
                return Ok(());
            }
            let port = service.install(port, passphrase_file)?;
            println!(
                "Portable is running at http://127.0.0.1:{port} and will start when you log in."
            );
            let folder = service.binary().parent().unwrap();
            let on_path = std::env::var_os("PATH")
                .is_some_and(|path| std::env::split_paths(&path).any(|p| p == folder));
            if !on_path {
                println!(
                    "To run `portable` from any terminal, add this to your PATH:\n  {}",
                    folder.display()
                );
            }
            return Ok(());
        }
        Command::Uninstall { delete_memories } => {
            let service = Service::new(&home)?;
            service.uninstall()?;
            if delete_memories {
                let _lock = runtime::lock(&home)?;
                service.forget_saved();
                vault::destroy(&home)?;
                println!("Portable is uninstalled and your memories are destroyed.");
            } else {
                println!(
                    "Portable is uninstalled. Your memories are still in {}",
                    home.display()
                );
            }
            return Ok(());
        }
        Command::Status => {
            let api = Api::connect(Runtime::load(&home)?);
            let status = api.status()?;
            if cli.json {
                println!("{status}");
            } else {
                let at_login = if Service::new(&home)?.installed() {
                    "yes"
                } else {
                    "no (see `portable install`)"
                };
                println!(
                    "Portable {} is running at {}",
                    text(&status, "version"),
                    api.base
                );
                println!("Starts at login: {at_login}");
            }
            return Ok(());
        }
        Command::Open { print } => {
            let api = Api::connect(Runtime::load(&home)?);
            let code = api.call("session/code", json!({}))?;
            let url = format!("{}/#code={}", api.base, text(&code, "code"));
            if print {
                println!("{url}");
                return Ok(());
            }
            return web::launch(&home, &url);
        }
        Command::Connect => return connect::run(&home),
        Command::Memory(m) => m.into_request()?,
        Command::Dream(Dream::Start) => ("dreaming/start", json!({})),
        Command::Dream(Dream::List) => ("dream/list", json!({})),
        Command::Dream(Dream::Undo { item }) => ("dream/undo", json!({ "item": item })),
        Command::App(a) => a.into_request(),
        Command::Client(c) => c.into_request(),
    };
    let api = Api::connect(Runtime::load(&home)?);
    let result = api.call(operation, input)?;
    if cli.json {
        println!("{result}");
    } else {
        show(operation, &result, &api.base);
    }
    Ok(())
}

/// A server someone started by hand is theirs to manage, whatever its version.
fn up_to_date(home: &Path, service: &Service) -> bool {
    let running = || Runtime::load(home).and_then(|r| Api::connect(r).status());
    let installed = service.installed();
    // At login the service may be starting at the same moment as we are.
    let deadline = Instant::now() + Duration::from_secs(if installed { 10 } else { 0 });
    let status = loop {
        match running() {
            Ok(status) => break status,
            Err(_) if Instant::now() < deadline => std::thread::sleep(Duration::from_millis(100)),
            Err(_) => return false,
        }
    };
    let version = |v: &str| -> Vec<u32> { v.split('.').map_while(|n| n.parse().ok()).collect() };
    !installed || version(text(&status, "version")) >= version(env!("CARGO_PKG_VERSION"))
}

impl Memory {
    fn into_request(self) -> Result<(&'static str, Value)> {
        Ok(match self {
            Memory::Open(p) => ("memory/open", json!({ "project": p.resolve()? })),
            Memory::Search {
                query,
                project,
                limit,
            } => (
                "memory/search",
                json!({ "query": query, "project": project.resolve()?, "limit": limit }),
            ),
            Memory::Read { id } => ("memory/read", json!({ "id": id })),
            Memory::Create {
                title,
                summary,
                body,
                keywords,
                pinned,
                project,
            } => (
                "memory/create",
                json!({ "title": title, "summary": summary, "body": stdin_or(body)?,
                        "keywords": keywords, "pinned": pinned,
                        "project": project.resolve()? }),
            ),
            Memory::Update {
                id,
                base_revision,
                title,
                summary,
                body,
                append,
                keywords,
                pinned,
                project,
            } => (
                "memory/update",
                json!({ "id": id, "base_revision": base_revision, "title": title,
                        "summary": summary, "body": body.map(stdin_or).transpose()?,
                        "append": append.map(stdin_or).transpose()?,
                        "keywords": keywords, "pinned": pinned,
                        "project": project.resolve()? }),
            ),
            Memory::Delete { id, base_revision } => (
                "memory/delete",
                json!({ "id": id, "base_revision": base_revision }),
            ),
            Memory::History { id } => ("memory/history", json!({ "id": id })),
            Memory::Erase { id, yes: _ } => ("memory/erase", json!({ "id": id })),
            Memory::Restore { id, revision } => {
                ("memory/restore", json!({ "id": id, "revision": revision }))
            }
        })
    }
}

impl App {
    fn into_request(self) -> (&'static str, Value) {
        match self {
            App::List => ("app/list", json!({})),
            App::Connect { app, read_only } => {
                ("app/connect", json!({ "app": app, "read_only": read_only }))
            }
            App::Disconnect { app } => ("app/disconnect", json!({ "app": app })),
        }
    }
}

impl Client {
    fn into_request(self) -> (&'static str, Value) {
        match self {
            Client::Add { name, read_only } => (
                "client/create",
                json!({ "name": name, "read_only": read_only }),
            ),
            Client::List => ("client/list", json!({})),
            Client::Revoke { id } => ("client/revoke", json!({ "id": id })),
        }
    }
}

impl Project {
    fn resolve(self) -> Result<Option<String>> {
        if self.project.as_deref() != Some(".") {
            return Ok(self.project);
        }
        let git = |args: &[&str]| {
            let out = Process::new("git").args(args).output().ok()?;
            let line = String::from_utf8(out.stdout).ok()?.trim().to_string();
            (out.status.success() && !line.is_empty()).then_some(line)
        };
        if let Some(remote) = git(&["remote", "get-url", "origin"]) {
            return Ok(Some(remote));
        }
        let root = match git(&["rev-parse", "--show-toplevel"]) {
            Some(root) => root.into(),
            None => std::env::current_dir()?,
        };
        let name = root
            .file_name()
            .context("this directory has no name to use as a project")?;
        Ok(Some(name.to_string_lossy().into_owned()))
    }
}

fn stdin_or(body: String) -> Result<String> {
    if body != "-" {
        return Ok(body);
    }
    let mut text = String::new();
    std::io::stdin()
        .read_to_string(&mut text)
        .context("reading standard input")?;
    Ok(text)
}

/// For talking to the server on this machine and nowhere else.
pub fn local_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        // Never let HTTP_PROXY route a token off this machine.
        .proxy(None)
        .max_redirects(0)
        .build()
        .into()
}

pub struct Api {
    agent: ureq::Agent,
    base: String,
    authorization: String,
}

impl Api {
    pub fn connect(runtime: Runtime) -> Self {
        Self {
            agent: local_agent(),
            base: format!("http://127.0.0.1:{}", runtime.port),
            authorization: format!("Bearer {}", runtime.owner_token),
        }
    }

    pub fn status(&self) -> Result<Value> {
        let request = self.agent.get(format!("{}/api/v1/status", self.base));
        Self::finish(request.header("Authorization", &self.authorization).call())
    }

    fn call(&self, operation: &str, input: Value) -> Result<Value> {
        let request = self.agent.post(format!("{}/api/v1/{operation}", self.base));
        Self::finish(
            request
                .header("Authorization", &self.authorization)
                .send_json(input),
        )
    }

    fn finish(response: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value> {
        let mut response =
            response.context("Portable isn't responding; start it with `portable serve`")?;
        let body: Value = response
            .body_mut()
            .read_json()
            .context("unexpected response")?;
        if response.status().is_success() {
            return Ok(body);
        }
        match body["error"]["current"]["revision"].as_str() {
            Some(current) => bail!(
                "{} (current revision: {current})",
                text(&body["error"], "message")
            ),
            None => bail!("{}", text(&body["error"], "message")),
        }
    }
}

fn text<'a>(value: &'a Value, field: &str) -> &'a str {
    value[field].as_str().unwrap_or("-")
}

fn items<'a>(value: &'a Value, field: &str) -> &'a [Value] {
    value[field]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn show(operation: &str, result: &Value, base: &str) {
    let entry = |m: &Value| {
        let project = m["project"]
            .as_str()
            .map(|p| format!("  [{p}]"))
            .unwrap_or_default();
        println!(
            "{}  {}{project}\n    {}",
            text(m, "id"),
            text(m, "title"),
            text(m, "summary")
        );
    };
    match operation {
        "memory/open" => {
            items(result, "memories").iter().for_each(entry);
            match (items(result, "memories").len(), result["omitted"].as_u64()) {
                (0, _) => println!("Nothing remembered yet."),
                (_, Some(n)) if n > 0 => println!("…and {n} more; use search to find them."),
                _ => {}
            }
        }
        "memory/search" => {
            items(result, "results").iter().for_each(entry);
            if items(result, "results").is_empty() {
                println!("No matches.");
            }
        }
        "memory/history" => {
            for r in items(result, "revisions") {
                let deleted = if r["deleted"] == true {
                    "  (deleted)"
                } else {
                    ""
                };
                println!(
                    "{}  {}  {}  {}{deleted}",
                    text(r, "revision"),
                    text(r, "created_at"),
                    text(r, "written_by"),
                    text(r, "title")
                );
            }
        }
        "memory/delete" => println!("Deleted. Undo with `portable memory restore`."),
        "memory/erase" => println!("Erased."),
        "dreaming/start" => println!("Started. See the result with `portable dream list`."),
        "dream/undo" => println!("Undone."),
        "dream/list" => {
            for d in items(result, "dreams") {
                println!("{}  {}", text(d, "at"), text(d, "thinker"));
                if let Some(e) = d["error"].as_str() {
                    println!("    didn't finish: {e}");
                } else if items(d, "items").is_empty() {
                    println!("    nothing needed changing");
                }
                for i in items(d, "items") {
                    let titles: Vec<_> = items(i, "memories")
                        .iter()
                        .map(|m| text(m, "title"))
                        .collect();
                    let undone = if i["undone"] == true {
                        "  (undone)"
                    } else {
                        ""
                    };
                    println!(
                        "    {}  {}: {}{undone}\n        {}",
                        i["number"],
                        text(i, "kind"),
                        titles.join(", "),
                        text(i, "text")
                    );
                }
            }
        }
        "app/list" => {
            for a in items(result, "apps") {
                let state = match (&a["client_id"], &a["found"]) {
                    (Value::String(_), _) => "connected",
                    (_, Value::Bool(true)) => "not connected",
                    _ => "not found on this computer",
                };
                println!("{:16}{:16}{state}", text(a, "app"), text(a, "name"));
            }
        }
        "app/connect" => {
            println!(
                "Connected {}. {}",
                text(result, "name"),
                text(result, "next")
            );
            if result["instructed"] == false {
                println!(
                    "Then add this to its personal instructions:\n\n  {}",
                    setup::INSTRUCTION
                );
            }
        }
        "app/disconnect" => println!("Disconnected {}.", text(result, "name")),
        "client/list" => {
            for c in items(result, "clients") {
                let state = if c["revoked_at"].is_null() {
                    text(c, "last_used_at")
                } else {
                    "revoked"
                };
                println!("{}  {}  last used: {state}", text(c, "id"), text(c, "name"));
            }
        }
        "client/revoke" => println!("Revoked."),
        "client/create" => {
            let token = text(result, "token");
            println!(
                "Registered {}. This token is shown only once:\n\n  {token}\n\n\
                 Claude Code:\n  claude mcp add --scope user --transport http portable {base}/mcp \
                 --header \"Authorization: Bearer {token}\"\n\n\
                 Codex (needs PORTABLE_TOKEN set to the token wherever Codex runs):\n  \
                 codex mcp add portable --url {base}/mcp --bearer-token-env-var PORTABLE_TOKEN",
                text(result, "name")
            );
        }
        // One whole memory.
        _ => {
            entry(result);
            println!(
                "    revision {}, by {} at {}\n\n{}",
                text(result, "revision"),
                text(result, "updated_by"),
                text(result, "updated_at"),
                text(result, "body")
            );
        }
    }
}

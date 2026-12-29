//! The command line: a client of the server's HTTP API.

mod api;
mod bridge;
mod show;

pub use api::Api;

use crate::{
    apps::Kind,
    home, key, programs, server,
    server::web,
    service::{self, Service},
};
use anyhow::{Context, Result};
use clap::{Args, Parser, Subcommand};
use serde_json::{Value, json};
use std::{
    collections::BTreeMap,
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
    about = "Your memory and tools, shared by every AI app you use"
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
    /// Give every connected app the tools of other MCP servers
    #[command(subcommand)]
    Tool(Tool),
    /// Have the same memories on all your computers
    #[command(subcommand)]
    Sync(Sync),
    /// Choose which AI apps can use Portable
    #[command(subcommand)]
    App(App),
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
enum Tool {
    /// Show the servers, and any that other apps are set up to use
    List,
    /// Add a server: a web address, a command, or JSON settings
    Add {
        /// What to call it
        #[arg(long)]
        name: Option<String>,
        /// An environment variable for a command, or a header for a web address
        #[arg(long = "key", value_name = "NAME=VALUE")]
        keys: Vec<String>,
        /// Put `--` in front of a command that has options of its own
        #[arg(required = true)]
        what: Vec<String>,
    },
    /// Show which app used which tool lately
    Activity {
        #[arg(long, default_value_t = 20)]
        limit: usize,
    },
    /// Forget a server, and any keys it was given
    Remove { server: String },
}

#[derive(Subcommand)]
enum Sync {
    /// Show your other computers
    List,
    /// Show a code to enter on another computer
    Invite,
    /// Join the computer that shows this code
    Join { code: String },
    /// Meet through your own server, or without an address, Portable's
    Server {
        /// Such as portable.example.com
        address: Option<String>,
    },
    /// Stop syncing with a computer; it keeps its memories, but not the sign-ins to tools
    Remove {
        /// Its id from `list`
        computer: String,
    },
    /// Stop syncing this computer; it keeps its memories, but not the sign-ins to tools
    Leave,
}

#[derive(Subcommand)]
enum App {
    /// Show the apps with access, and others found on this computer
    List,
    /// Give an app on this computer access, and add Portable to its settings
    Connect {
        app: Kind,
        /// Allow only reading memory: no changes, and no other tools
        #[arg(long)]
        read_only: bool,
    },
    /// Give any other app access, and print its token once
    Add {
        name: String,
        /// Allow only reading memory: no changes, and no other tools
        #[arg(long)]
        read_only: bool,
    },
    /// End an app's access, and take Portable out of its settings
    Disconnect {
        /// Its name as for `connect`, or its id from `list`
        app: String,
    },
}

/// What to ask the server for, and how to show the answer. Printing gets the
/// server's address too.
struct Request {
    operation: &'static str,
    input: Value,
    print: fn(&Value, &str),
}

fn request(operation: &'static str, input: Value, print: fn(&Value, &str)) -> Request {
    Request {
        operation,
        input,
        print,
    }
}

pub fn run() -> Result<()> {
    let cli = Cli::parse();
    let home = home::prepare(cli.home)?;
    let request = match cli.command {
        Command::Serve {
            port,
            passphrase_file,
            service,
        } => {
            if service {
                programs::unattended();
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
                let _lock = home::lock(&home)?;
                service.forget_saved();
                home::destroy(&home)?;
                web::forget_launch(&home);
                key::destroy(&home);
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
            let api = Api::connect(&home)?;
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
                    show::text(&status, "version"),
                    api.base
                );
                println!("Starts at login: {at_login}");
            }
            return Ok(());
        }
        Command::Open { print } => {
            let api = Api::connect(&home)?;
            let code = api.call("session/code", json!({}))?;
            let url = format!("{}/#code={}", api.base, show::text(&code, "code"));
            if print {
                println!("{url}");
                return Ok(());
            }
            return web::launch(&home, &url);
        }
        Command::Connect => return bridge::run(&home),
        Command::Memory(m) => m.into_request()?,
        Command::Dream(d) => d.into_request(),
        Command::Tool(t) => t.into_request()?,
        Command::Sync(s) => s.into_request(),
        Command::App(a) => a.into_request(),
    };
    let api = Api::connect(&home)?;
    let result = api.call(request.operation, request.input)?;
    if cli.json {
        println!("{result}");
    } else {
        (request.print)(&result, &api.base);
    }
    Ok(())
}

/// A server someone started by hand is theirs to manage, whatever its version.
fn up_to_date(home: &Path, service: &Service) -> bool {
    let running = || Api::connect(home).and_then(|api| api.status());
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
    !installed || version(show::text(&status, "version")) >= version(env!("CARGO_PKG_VERSION"))
}

impl Memory {
    fn into_request(self) -> Result<Request> {
        Ok(match self {
            Memory::Open(p) => request(
                "memory/open",
                json!({ "project": p.resolve()? }),
                show::index,
            ),
            Memory::Search {
                query,
                project,
                limit,
            } => request(
                "memory/search",
                json!({ "query": query, "project": project.resolve()?, "limit": limit }),
                show::results,
            ),
            Memory::Read { id } => request("memory/read", json!({ "id": id }), show::memory),
            Memory::Create {
                title,
                summary,
                body,
                keywords,
                pinned,
                project,
            } => request(
                "memory/create",
                json!({ "title": title, "summary": summary, "body": stdin_or(body)?,
                        "keywords": keywords, "pinned": pinned,
                        "project": project.resolve()? }),
                show::memory,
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
            } => request(
                "memory/update",
                json!({ "id": id, "base_revision": base_revision, "title": title,
                        "summary": summary, "body": body.map(stdin_or).transpose()?,
                        "append": append.map(stdin_or).transpose()?,
                        "keywords": keywords, "pinned": pinned,
                        "project": project.resolve()? }),
                show::memory,
            ),
            Memory::Delete { id, base_revision } => request(
                "memory/delete",
                json!({ "id": id, "base_revision": base_revision }),
                |_, _| println!("Deleted. Undo with `portable memory restore`."),
            ),
            Memory::History { id } => request("memory/history", json!({ "id": id }), show::history),
            Memory::Erase { id, yes: _ } => request("memory/erase", json!({ "id": id }), |_, _| {
                println!("Erased.")
            }),
            Memory::Restore { id, revision } => request(
                "memory/restore",
                json!({ "id": id, "revision": revision }),
                show::memory,
            ),
        })
    }
}

impl Dream {
    fn into_request(self) -> Request {
        match self {
            Dream::Start => request("dream/start", json!({}), |_, _| {
                println!("Started. See the result with `portable dream list`.");
            }),
            Dream::List => request("dream/list", json!({}), show::dreams),
            Dream::Undo { item } => request("dream/undo", json!({ "item": item }), |_, _| {
                println!("Undone.");
            }),
        }
    }
}

impl Tool {
    fn into_request(self) -> Result<Request> {
        Ok(match self {
            Tool::List => request("tool/list", json!({}), show::tools),
            Tool::Add { name, keys, what } => {
                let what = match &what[..] {
                    [one] => one.clone(),
                    [command, args @ ..] => json!({ "command": command, "args": args }).to_string(),
                    [] => unreachable!("it is required"),
                };
                let keys: Option<BTreeMap<_, _>> = keys.iter().map(|k| k.split_once('=')).collect();
                let keys = keys.context("write each key as NAME=VALUE")?;
                request(
                    "tool/add",
                    json!({ "what": what, "name": name, "keys": keys }),
                    show::added_tools,
                )
            }
            Tool::Activity { limit } => {
                request("tool/activity", json!({ "limit": limit }), show::activity)
            }
            Tool::Remove { server } => {
                request("tool/remove", json!({ "server": server }), |_, _| {
                    println!("Removed.");
                })
            }
        })
    }
}

impl Sync {
    fn into_request(self) -> Request {
        match self {
            Sync::List => request("sync/status", json!({}), show::computers),
            Sync::Invite => request("sync/invite", json!({}), show::invite),
            Sync::Join { code } => request("sync/join", json!({ "code": code }), show::computers),
            Sync::Server { address } => request(
                "sync/use_server",
                json!({ "address": address.unwrap_or_default() }),
                show::computers,
            ),
            Sync::Remove { computer } => request(
                "sync/remove",
                json!({ "computer": computer }),
                show::computers,
            ),
            Sync::Leave => request("sync/leave", json!({}), show::computers),
        }
    }
}

impl App {
    fn into_request(self) -> Request {
        match self {
            App::List => request("app/list", json!({}), show::apps),
            App::Connect { app, read_only } => request(
                "app/connect",
                json!({ "kind": app, "read_only": read_only }),
                show::connected,
            ),
            App::Add { name, read_only } => request(
                "app/add",
                json!({ "name": name, "read_only": read_only }),
                show::added,
            ),
            App::Disconnect { app } => request("app/disconnect", json!({ "app": app }), |_, _| {
                println!("Disconnected.");
            }),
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

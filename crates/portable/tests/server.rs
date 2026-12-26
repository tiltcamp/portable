//! Drives the real binary over real HTTP.

use serde_json::{Value, json};
use std::{
    io::{BufRead, BufReader, Read, Write},
    net::TcpStream,
    path::Path,
    process::{Child, Command, Stdio},
};

struct Server {
    home: tempfile::TempDir,
    process: Child,
    port: u16,
}

fn command(home: &Path) -> Command {
    let mut c = Command::new(env!("CARGO_BIN_EXE_portable"));
    c.env("PORTABLE_HOME", home)
        .env("PORTABLE_PASSPHRASE", "test passphrase")
        .env("PORTABLE_TEST_USER", home.join("user"));
    c
}

impl Server {
    fn start() -> Self {
        let home = tempfile::tempdir().unwrap();
        let mut process = command(home.path())
            .args(["serve", "--port", "0"])
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let mut line = String::new();
        BufReader::new(process.stdout.take().unwrap())
            .read_line(&mut line)
            .unwrap();
        let port = line
            .trim()
            .rsplit(':')
            .next()
            .unwrap()
            .parse()
            .expect(&line);
        Self {
            home,
            process,
            port,
        }
    }

    fn cli(&self, args: &[&str]) -> Result<Value, String> {
        // A proxy setting must not capture local traffic.
        let out = command(self.home.path())
            .env("HTTP_PROXY", "http://127.0.0.1:1")
            .env("ALL_PROXY", "http://127.0.0.1:1")
            .arg("--json")
            .args(args)
            .output()
            .unwrap();
        if out.status.success() {
            Ok(serde_json::from_slice(&out.stdout).unwrap())
        } else {
            Err(String::from_utf8(out.stderr).unwrap())
        }
    }

    fn token(&self, name: &str, extra: &[&str]) -> String {
        let client = self
            .cli(&[&["client", "add", name], extra].concat())
            .unwrap();
        client["token"].as_str().unwrap().into()
    }

    /// Raw HTTP, so tests control every header.
    fn post(&self, path: &str, headers: &[(&str, &str)], body: &Value) -> (u16, String) {
        let body = body.to_string();
        let mut stream = TcpStream::connect(("127.0.0.1", self.port)).unwrap();
        let mut head = format!(
            "POST {path} HTTP/1.1\r\nContent-Length: {}\r\nConnection: close\r\n\
            Content-Type: application/json\r\nAccept: application/json, text/event-stream\r\n",
            body.len()
        );
        if !headers.iter().any(|(k, _)| *k == "Host") {
            head += &format!("Host: 127.0.0.1:{}\r\n", self.port);
        }
        for (k, v) in headers {
            head += &format!("{k}: {v}\r\n");
        }
        stream
            .write_all(format!("{head}\r\n{body}").as_bytes())
            .unwrap();
        let mut response = String::new();
        stream.read_to_string(&mut response).unwrap();
        let (head, body) = response.split_once("\r\n\r\n").unwrap();
        (head[9..12].parse().unwrap(), body.into())
    }

    fn mcp(&self, token: &str, method: &str, params: Value) -> Value {
        let auth = format!("Bearer {token}");
        let headers = [
            ("Authorization", auth.as_str()),
            ("MCP-Protocol-Version", "2025-11-25"),
        ];
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        let (status, body) = self.post("/mcp", &headers, &request);
        assert_eq!(status, 200, "{body}");
        serde_json::from_str(&body).unwrap_or_else(|e| panic!("{e}: {body}"))
    }

    fn tool(&self, token: &str, name: &str, arguments: Value) -> Value {
        self.mcp(
            token,
            "tools/call",
            json!({ "name": name, "arguments": arguments }),
        )["result"]
            .clone()
    }
}

impl Drop for Server {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

fn initialize() -> Value {
    json!({ "protocolVersion": "2025-11-25", "capabilities": {}, "clientInfo": { "name": "t", "version": "1" } })
}

#[test]
fn one_agent_saves_another_recalls() {
    let s = Server::start();
    let (a, b) = (s.token("Agent A", &[]), s.token("Agent B", &[]));
    let saved = s.tool(
        &a,
        "memory_create",
        json!({
        "title": "Tea", "summary": "How the user takes tea", "body": "Oolong, no milk." }),
    );
    assert_eq!(saved["isError"], false, "{saved}");

    let index = s.tool(&b, "memory_open", json!({}));
    let id = &index["structuredContent"]["memories"][0]["id"];
    let read = s.tool(&b, "memory_read", json!({ "id": id }));
    assert_eq!(read["structuredContent"]["body"], "Oolong, no milk.");
    assert_eq!(read["structuredContent"]["updated_by"], "Agent A");

    let hello = s.mcp(&b, "initialize", initialize());
    let instructions = hello["result"]["instructions"].as_str().unwrap();
    assert!(instructions.contains("How the user takes tea"));

    // The same memory through the CLI.
    let found = s.cli(&["memory", "search", "oolong"]).unwrap();
    assert_eq!(&found["results"][0]["id"], id);
}

#[test]
fn current_protocol_discovery() {
    let s = Server::start();
    let auth = format!("Bearer {}", s.token("A", &[]));
    let request = json!({ "jsonrpc": "2.0", "id": 1, "method": "server/discover", "params": { "_meta": {
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": { "name": "t", "version": "1" } } } });
    let (status, body) = s.post(
        "/mcp",
        &[
            ("Authorization", &auth),
            ("Mcp-Method", "server/discover"),
            ("MCP-Protocol-Version", "2026-07-28"),
        ],
        &request,
    );
    assert_eq!(status, 200, "{body}");
    assert!(
        body.contains("2026-07-28") && body.contains("memory_open"),
        "{body}"
    );
}

#[test]
fn instructions_stay_within_client_limits() {
    let s = Server::start();
    let a = s.token("A", &[]);
    for n in 0..30 {
        s.tool(
            &a,
            "memory_create",
            json!({ "title": format!("Note {n}"), "summary": "é".repeat(290), "body": "x" }),
        );
    }
    let hello = s.mcp(&a, "initialize", initialize());
    let length = hello["result"]["instructions"]
        .as_str()
        .unwrap()
        .chars()
        .count();
    assert!((3000..=4000).contains(&length), "{length}");
}

#[test]
fn strangers_are_turned_away() {
    let s = Server::start();
    let token = s.token("A", &[]);
    let auth = format!("Bearer {token}");
    let ok = ("Authorization", auth.as_str());
    for path in [
        "/mcp",
        "/api/v1/memory/open",
        "/api/v1/session/code",
        "/nonexistent",
    ] {
        let status = |headers: &[(&str, &str)]| s.post(path, headers, &json!({})).0;
        assert_eq!(status(&[]), 401, "{path}: no token");
        assert_eq!(
            status(&[("Authorization", "Bearer ptbl_guess")]),
            401,
            "{path}: bad token"
        );
        assert_eq!(
            status(&[ok, ("Host", "evil.example")]),
            403,
            "{path}: rebinding"
        );
        assert_eq!(
            status(&[ok, ("Origin", "https://evil.example")]),
            403,
            "{path}: website"
        );
        assert_eq!(
            status(&[ok, ("Origin", "null")]),
            403,
            "{path}: opaque origin"
        );
    }
    assert_eq!(s.post("/api/v1/memory/open", &[ok], &json!({})).0, 200);
    let id = s.cli(&["client", "list"]).unwrap()["clients"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.cli(&["client", "revoke", &id]).unwrap();
    assert_eq!(
        s.post("/api/v1/memory/open", &[ok], &json!({})).0,
        401,
        "revoked"
    );
}

#[test]
fn agents_get_only_their_tools() {
    let s = Server::start();
    let names = |token: &str| -> Vec<String> {
        s.mcp(token, "tools/list", json!({}))["result"]["tools"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap().into())
            .collect()
    };
    let (full, reader) = (s.token("Full", &[]), s.token("Reader", &["--read-only"]));
    assert_eq!(
        names(&full),
        [
            "memory_open",
            "memory_search",
            "memory_read",
            "memory_create",
            "memory_update",
            "memory_delete"
        ]
    );
    assert_eq!(
        names(&reader),
        ["memory_open", "memory_search", "memory_read"]
    );
    let denied = s.tool(
        &reader,
        "memory_create",
        json!({ "title": "a", "summary": "b", "body": "c" }),
    );
    assert_eq!(denied["isError"], true);
    let auth = format!("Bearer {full}");
    let (status, _) = s.post(
        "/api/v1/client/create",
        &[("Authorization", &auth)],
        &json!({ "name": "x" }),
    );
    assert_eq!(status, 403, "agents must not mint tokens");
}

#[test]
fn conflicts_return_the_current_version() {
    let s = Server::start();
    let a = s.token("A", &[]);
    let m = s.tool(
        &a,
        "memory_create",
        json!({ "title": "t", "summary": "s", "body": "one" }),
    )["structuredContent"]
        .clone();
    let edit = |body| {
        s.tool(
            &a,
            "memory_update",
            json!({ "id": m["id"], "base_revision": m["revision"], "body": body }),
        )
    };
    assert_eq!(edit("two")["isError"], false);
    let conflict = edit("three");
    assert_eq!(conflict["isError"], true);
    assert_eq!(
        conflict["structuredContent"]["error"]["current"]["body"],
        "two"
    );
}

#[test]
fn only_one_server_and_private_files() {
    let s = Server::start();
    let second = command(s.home.path())
        .args(["serve", "--port", "0"])
        .output()
        .unwrap();
    assert!(String::from_utf8_lossy(&second.stderr).contains("already running"));
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = |p: &Path| p.metadata().unwrap().permissions().mode() & 0o777;
        assert_eq!(mode(&s.home.path().canonicalize().unwrap()), 0o700);
        assert_eq!(mode(&s.home.path().join("runtime.json")), 0o600);
    }
}

#[test]
fn browser_sign_in() {
    let s = Server::start();
    let ours = format!("http://127.0.0.1:{}", s.port);
    let origin = ("Origin", ours.as_str());
    let link = command(s.home.path())
        .args(["open", "--print"])
        .output()
        .unwrap();
    let link = String::from_utf8(link.stdout).unwrap();
    let code = format!("Bearer {}", link.trim().split_once("#code=").unwrap().1);

    // A thief on another site can't use the code, and trying doesn't burn it.
    let theft = [
        ("Authorization", code.as_str()),
        ("Origin", "http://127.0.0.1:3000"),
    ];
    assert_eq!(s.post("/api/v1/session", &theft, &json!({})).0, 403);
    let (status, body) = s.post(
        "/api/v1/session",
        &[("Authorization", &code), origin],
        &json!({}),
    );
    assert_eq!(status, 200, "{body}");
    let again = s.post(
        "/api/v1/session",
        &[("Authorization", &code), origin],
        &json!({}),
    );
    assert_eq!(again.0, 401, "codes work once");

    let token = serde_json::from_str::<Value>(&body).unwrap()["token"].clone();
    let session = format!("Bearer {}", token.as_str().unwrap());
    let auth = ("Authorization", session.as_str());
    assert_eq!(
        s.post("/api/v1/memory/list", &[auth, origin], &json!({})).0,
        200
    );
    assert_eq!(
        s.post("/mcp", &[auth, origin], &json!({})).0,
        403,
        "no pages on MCP"
    );

    // Agents can't sign themselves in as the owner.
    let agent = format!("Bearer {}", s.token("A", &[]));
    let minted = s.post(
        "/api/v1/session/code",
        &[("Authorization", &agent)],
        &json!({}),
    );
    assert_eq!(minted.0, 403);
}

#[test]
fn command_line_text_may_start_with_a_dash() {
    let s = Server::start();
    let list = "- one\n- two";
    let m = s
        .cli(&[
            "memory",
            "create",
            "--title",
            "-t",
            "--summary",
            "--s",
            "--body",
            list,
        ])
        .unwrap();
    assert_eq!(
        (&m["title"], &m["summary"], &m["body"]),
        (&json!("-t"), &json!("--s"), &json!(list))
    );
    let found = s
        .cli(&["memory", "search", "-two", "--limit", "5"])
        .unwrap();
    assert_eq!(found["results"][0]["id"], m["id"]);
}

/// Runs `portable connect` the way an app would.
struct Bridge {
    process: Child,
    output: BufReader<std::process::ChildStdout>,
}

impl Bridge {
    fn start(home: &Path, token: &str) -> Self {
        let mut process = command(home)
            .arg("connect")
            .env("PORTABLE_TOKEN", token)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .spawn()
            .unwrap();
        let output = BufReader::new(process.stdout.take().unwrap());
        Self { process, output }
    }

    fn send(&mut self, line: &str) {
        writeln!(self.process.stdin.as_mut().unwrap(), "{line}").unwrap();
    }

    fn receive(&mut self) -> Value {
        let mut line = String::new();
        self.output.read_line(&mut line).unwrap();
        serde_json::from_str(&line).unwrap_or_else(|e| panic!("{e}: {line}"))
    }

    fn ask(&mut self, id: u32, method: &str, params: Value) -> Value {
        let request = json!({ "jsonrpc": "2.0", "id": id, "method": method, "params": params });
        self.send(&request.to_string());
        let reply = self.receive();
        assert_eq!(reply["id"], id, "{reply}");
        reply
    }
}

impl Drop for Bridge {
    fn drop(&mut self) {
        let _ = self.process.kill();
        let _ = self.process.wait();
    }
}

#[test]
fn apps_can_connect_over_standard_input() {
    let s = Server::start();
    let mut app = Bridge::start(s.home.path(), &s.token("Desktop", &[]));
    let hello = app.ask(1, "initialize", initialize());
    assert_eq!(hello["result"]["serverInfo"]["name"], "portable");
    // Unanswered, so the next reply read must belong to the next question.
    app.send(r#"{"jsonrpc":"2.0","method":"notifications/initialized"}"#);
    let saved = app.ask(
        2,
        "tools/call",
        json!({ "name": "memory_create", "arguments": {
            "title": "Tea", "summary": "s", "body": "two\nlines — ünïcode" } }),
    );
    let memory = &saved["result"]["structuredContent"];
    assert_eq!(memory["updated_by"], "Desktop", "{saved}");
    assert_eq!(memory["body"], "two\nlines — ünïcode");

    // The current protocol names its version in each message.
    let meta = json!({ "_meta": {
        "io.modelcontextprotocol/protocolVersion": "2026-07-28",
        "io.modelcontextprotocol/clientCapabilities": {},
        "io.modelcontextprotocol/clientInfo": { "name": "t", "version": "1" } } });
    let discovered = app.ask(3, "server/discover", meta.clone());
    assert!(
        discovered.to_string().contains("memory_open"),
        "{discovered}"
    );
    let mut call = meta;
    call["name"] = "memory_open".into();
    call["arguments"] = json!({});
    let index = app.ask(4, "tools/call", call);
    assert_eq!(
        index["result"]["structuredContent"]["memories"][0]["title"], "Tea",
        "{index}"
    );

    app.send("nonsense");
    assert_eq!(app.receive()["error"]["code"], -32700);

    // It ends when the app closes it.
    drop(app.process.stdin.take());
    assert!(app.process.wait().unwrap().success());
}

#[test]
fn a_bridge_grants_nothing_by_itself() {
    let s = Server::start();
    let mut stranger = Bridge::start(s.home.path(), "ptbl_guess");
    let refused = stranger.ask(1, "tools/list", json!({}));
    assert!(
        refused["error"]["message"]
            .as_str()
            .unwrap()
            .contains("disconnected"),
        "{refused}"
    );
    let out = command(s.home.path()).arg("connect").output().unwrap();
    assert!(!out.status.success(), "a token is required");
}

#[test]
fn a_bridge_waits_for_the_server() {
    let s = Server::start();
    let token = s.token("Desktop", &[]);
    let address = s.home.path().join("runtime.json");
    let aside = s.home.path().join("aside.json");
    std::fs::rename(&address, &aside).unwrap();
    let mut early = Bridge::start(s.home.path(), &token);
    early.send(
        &json!({ "jsonrpc": "2.0", "id": 1, "method": "initialize",
        "params": initialize() })
        .to_string(),
    );
    std::thread::sleep(std::time::Duration::from_millis(600));
    std::fs::rename(&aside, &address).unwrap();
    assert!(early.receive()["result"].is_object());
}

const CODEX: &str =
    "# mine\nmodel = \"x\"\n\n[mcp_servers.other]\nurl = \"https://example.com\" # keep\n";
const CLAUDE: &str = r#"{
  "zebra": 0.1234567890123456,
  "mcpServers": {
    "other": {
      "command": "x"
    }
  },
  "apple": [
    1
  ]
}
"#;

/// A home directory where each app has been used, and what is in its files.
fn apps(s: &Server) -> [(&'static str, std::path::PathBuf, &'static str); 3] {
    let user = s.home.path().join("user");
    let files = [
        ("claude-code", user.join(".claude.json"), CLAUDE),
        (
            "claude-desktop",
            user.join("Claude/claude_desktop_config.json"),
            CLAUDE,
        ),
        ("codex", user.join(".codex/config.toml"), CODEX),
    ];
    for (_, path, text) in &files {
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }
    files
}

fn key_in(path: &Path) -> String {
    let text = std::fs::read_to_string(path).unwrap();
    let start = text.find("ptbl_").expect(&text);
    text[start..start + 69].into()
}

#[test]
fn connecting_an_app_changes_only_our_entry() {
    let s = Server::start();
    for (app, path, before) in apps(&s) {
        s.cli(&["app", "connect", app]).unwrap();
        let after = std::fs::read_to_string(&path).unwrap();
        let key = key_in(&path);
        assert_eq!(s.tool(&key, "memory_open", json!({}))["isError"], false);
        for line in before.lines().filter(|l| l.len() > 3) {
            assert!(
                after.contains(line.trim_end_matches(',')),
                "{line}\n{after}"
            );
        }
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(&path).unwrap().permissions().mode();
            assert_eq!(mode & 0o777, 0o600, "it holds a key");
        }

        // Connecting again replaces the key rather than leaving two.
        s.cli(&["app", "connect", app, "--read-only"]).unwrap();
        let newer = key_in(&path);
        assert_eq!(
            s.cli(&["app", "list"]).unwrap()["apps"]
                .as_array()
                .unwrap()
                .len(),
            3
        );
        let auth = format!("Bearer {key}");
        let old = [("Authorization", auth.as_str())];
        assert_eq!(s.post("/api/v1/memory/open", &old, &json!({})).0, 401);

        s.cli(&["app", "disconnect", app]).unwrap();
        assert_eq!(std::fs::read_to_string(&path).unwrap(), before);
        let auth = format!("Bearer {newer}");
        let old = [("Authorization", auth.as_str())];
        assert_eq!(s.post("/api/v1/memory/open", &old, &json!({})).0, 401);
    }
    assert!(!s.home.path().join("user/.claude.json.lock").exists());
}

#[test]
fn connecting_gives_up_rather_than_guess() {
    let s = Server::start();
    let [(_, claude, _), _, (_, codex, _)] = apps(&s);
    let theirs = r#"{"mcpServers":{"portable":{"command":"something-else"}}}"#;
    for (app, path, text) in [
        ("claude-code", &claude, "{ not json"),
        ("claude-code", &claude, theirs),
        ("claude-code", &claude, r#"{"mcpServers":[]}"#),
        ("codex", &codex, "= not toml"),
    ] {
        std::fs::write(path, text).unwrap();
        s.cli(&["app", "connect", app]).unwrap_err();
        assert_eq!(std::fs::read_to_string(path).unwrap(), text);
    }
    std::fs::write(&claude, theirs).unwrap();
    s.cli(&["app", "disconnect", "claude-code"]).unwrap();
    assert_eq!(std::fs::read_to_string(&claude).unwrap(), theirs);

    let clients = s.cli(&["client", "list"]).unwrap();
    for client in clients["clients"].as_array().unwrap() {
        assert!(!client["revoked_at"].is_null(), "a key was left behind");
    }

    // Agents can't rewire other apps.
    let auth = format!("Bearer {}", s.token("Agent", &[]));
    let headers = [("Authorization", auth.as_str())];
    let request = json!({ "app": "codex" });
    assert_eq!(s.post("/api/v1/app/connect", &headers, &request).0, 403);
}

#[test]
fn connecting_waits_for_claude_code_to_finish_saving() {
    let s = Server::start();
    let [(_, claude, _), ..] = apps(&s);
    let lock = s.home.path().join("user/.claude.json.lock");
    std::fs::create_dir(&lock).unwrap();
    let saving = std::thread::spawn({
        let (claude, lock) = (claude.clone(), lock.clone());
        move || {
            std::thread::sleep(std::time::Duration::from_millis(400));
            std::fs::write(claude, r#"{"saved": true}"#).unwrap();
            std::fs::remove_dir(lock).unwrap();
        }
    });
    s.cli(&["app", "connect", "claude-code"]).unwrap();
    saving.join().unwrap();
    key_in(&claude);
    assert!(std::fs::read_to_string(&claude).unwrap().contains("saved"));
}

#[test]
fn instructions_are_added_once_and_removed_cleanly() {
    let s = Server::start();
    apps(&s);
    let file = s.home.path().join("user/.claude/CLAUDE.md");
    std::fs::create_dir_all(file.parent().unwrap()).unwrap();
    // Often a link into a folder of settings kept elsewhere.
    let real = s.home.path().join("dotfiles.md");
    std::fs::write(&real, "# Mine\n\nBe brief.\n").unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&real, &file).unwrap();
    #[cfg(not(unix))]
    std::fs::copy(&real, &file).unwrap();
    let read = || std::fs::read_to_string(&file).unwrap();

    for _ in 0..2 {
        let done = s.cli(&["app", "connect", "claude-code"]).unwrap();
        assert_eq!(done["instructed"], true);
        assert!(read().starts_with("# Mine\n\nBe brief.\n\n"), "{}", read());
        assert_eq!(read().matches("memory_open").count(), 1);
    }
    s.cli(&["app", "disconnect", "claude-code"]).unwrap();
    assert_eq!(read(), "# Mine\n\nBe brief.\n");
    #[cfg(unix)]
    assert!(file.is_symlink());

    // Someone's own wording is left alone.
    std::fs::write(&file, "Use memory_open first.\n").unwrap();
    s.cli(&["app", "connect", "claude-code"]).unwrap();
    s.cli(&["app", "disconnect", "claude-code"]).unwrap();
    assert_eq!(read(), "Use memory_open first.\n");
}

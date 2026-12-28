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
        .env("PORTABLE_TEST_USER", home.join("user"))
        // The only place it looks for AI apps, so tests never run a real one.
        .env("PORTABLE_TEST_PROGRAMS", home.join("programs"));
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
        let app = self.cli(&[&["app", "add", name], extra].concat()).unwrap();
        app["token"].as_str().unwrap().into()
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
    let id = s.cli(&["app", "list"]).unwrap()["apps"][0]["id"]
        .as_str()
        .unwrap()
        .to_string();
    s.cli(&["app", "disconnect", &id]).unwrap();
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
            "memory_delete",
            "memory_tidy",
            "memory_tidy_apply"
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
        "/api/v1/app/add",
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
            1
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

    let left = s.cli(&["app", "list"]).unwrap()["apps"].clone();
    assert_eq!(left, json!([]), "a key was left behind");

    // Agents can't rewire other apps.
    let auth = format!("Bearer {}", s.token("Agent", &[]));
    let headers = [("Authorization", auth.as_str())];
    let request = json!({ "kind": "codex" });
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

    // Wording from an earlier version is brought up to date, or taken out.
    let old = "At the start of each conversation, call Portable's `memory_open`. Save anything worth remembering.";
    std::fs::write(&file, format!("Be brief.\n\n{old}\n")).unwrap();
    s.cli(&["app", "disconnect", "claude-code"]).unwrap();
    assert_eq!(read(), "Be brief.\n");
    std::fs::write(&file, format!("Be brief.\n\n{old}\n")).unwrap();
    s.cli(&["app", "connect", "claude-code"]).unwrap();
    assert!(!read().contains(old) && read().contains("clearly worth keeping"));
    s.cli(&["app", "disconnect", "claude-code"]).unwrap();
    assert_eq!(read(), "Be brief.\n");

    // Someone's own wording is left alone.
    std::fs::write(&file, "Use memory_open first.\n").unwrap();
    s.cli(&["app", "connect", "claude-code"]).unwrap();
    s.cli(&["app", "disconnect", "claude-code"]).unwrap();
    assert_eq!(read(), "Use memory_open first.\n");
}

impl Server {
    /// As the page does it, for what the command line doesn't cover.
    fn owner(&self, operation: &str, input: Value) -> Result<Value, String> {
        let runtime = std::fs::read_to_string(self.home.path().join("runtime.json")).unwrap();
        let runtime: Value = serde_json::from_str(&runtime).unwrap();
        let auth = format!("Bearer {}", runtime["owner_token"].as_str().unwrap());
        let path = format!("/api/v1/{operation}");
        let (status, body) = self.post(&path, &[("Authorization", &auth)], &input);
        let body: Value = serde_json::from_str(&body).unwrap();
        if status == 200 {
            Ok(body)
        } else {
            Err(body["error"]["message"].as_str().unwrap().into())
        }
    }

    /// Dreams, and returns the record of it.
    fn dream(&self) -> Value {
        self.owner("dream/start", json!({})).unwrap();
        for _ in 0..200 {
            if self.owner("dream/status", json!({})).unwrap()["running"] == false {
                return self.owner("dream/list", json!({})).unwrap()["dreams"][0].clone();
            }
            std::thread::sleep(std::time::Duration::from_millis(50));
        }
        panic!("it never finished");
    }

    /// Puts a stand-in for an AI app where Portable looks for them.
    #[cfg(unix)]
    fn install(&self, name: &str, script: &str) {
        use std::os::unix::fs::PermissionsExt;
        let folder = self.home.path().join("programs");
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join(name);
        std::fs::write(&path, format!("#!/bin/sh\n{script}")).unwrap();
        std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o700)).unwrap();
    }

    fn coffee(&self) {
        let a = self.token("A", &[]);
        for body in ["Flat white", "Oat milk"] {
            let note = json!({ "title": "Coffee", "summary": "Order", "body": body });
            self.tool(&a, "memory_create", note);
        }
    }
}

const MERGE: &str = r#"{"changes":[{"action":"merge","memories":[1,2],"title":null,"summary":null,"body":"Flat white, oat milk","keywords":"drink","applies_everywhere":null,"because":"Both were about coffee."}],"questions":[]}"#;

/// Stands in for a service such as OpenAI. Answers every request the same way,
/// and passes on what it was sent.
fn service(answer: Value) -> (String, std::sync::mpsc::Receiver<String>) {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let address = format!("http://{}/v1", listener.local_addr().unwrap());
    let (send, receive) = std::sync::mpsc::channel();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let mut reader = BufReader::new(stream.unwrap());
            let (mut head, mut length) = (String::new(), 0);
            loop {
                let mut line = String::new();
                reader.read_line(&mut line).unwrap();
                if let Some(n) = line.to_lowercase().strip_prefix("content-length:") {
                    length = n.trim().parse().unwrap();
                }
                head += &line;
                if line.trim().is_empty() {
                    break;
                }
            }
            let mut body = vec![0; length];
            reader.read_exact(&mut body).unwrap();
            let _ = send.send(head + &String::from_utf8(body).unwrap());
            let answer = answer.to_string();
            let response = format!(
                "HTTP/1.1 200 OK\r\nContent-Type: application/json\r\nConnection: close\r\n\
                 Content-Length: {}\r\n\r\n{answer}",
                answer.len()
            );
            reader.get_mut().write_all(response.as_bytes()).unwrap();
        }
    });
    (address, receive)
}

#[test]
fn dreams_with_a_service() {
    let s = Server::start();
    s.coffee();
    assert!(s.owner("dream/start", json!({})).is_err(), "nothing chosen");
    let status = s.owner("dream/status", json!({})).unwrap();
    assert_eq!(status["automatic"], true, "on from the start");
    let away = json!({ "id": "custom", "model": "m", "address": "http://example.com/v1" });
    assert!(s.owner("ai/add", away).unwrap_err().contains("https"));

    let reply = json!({ "model": "m", "choices": [{ "index": 0, "finish_reason": "stop",
        "message": { "role": "assistant", "content": format!("Sure:\n```json\n{MERGE}\n```") } }] });
    let (address, sent) = service(reply);
    let choice =
        |key: Option<&str>| json!({ "id": "custom", "model": "m", "address": address, "key": key });
    s.owner("ai/add", choice(Some("sk-secret"))).unwrap();
    // Choosing again without the key keeps it, and nothing shows it.
    s.owner("ai/add", choice(None)).unwrap();
    let list = s.owner("ai/list", json!({})).unwrap();
    assert_eq!(list["chosen"][0]["has_key"], true);
    assert!(!list.to_string().contains("sk-secret"));

    let dream = s.dream();
    assert_eq!(dream["error"], Value::Null);
    assert_eq!(dream["items"][0]["text"], "Both were about coffee.");
    let sent = sent.recv().unwrap();
    assert!(
        sent.contains("Bearer sk-secret") && sent.contains("Oat milk"),
        "{sent}"
    );
    let open = s.cli(&["memory", "open"]).unwrap();
    assert_eq!(open["memories"].as_array().unwrap().len(), 1);
    let item = dream["items"][0]["number"].to_string();
    s.cli(&["dream", "undo", &item]).unwrap();
    let open = s.cli(&["memory", "open"]).unwrap();
    assert_eq!(open["memories"].as_array().unwrap().len(), 2);

    // The key isn't sent to a different address.
    let (elsewhere, sent) = service(json!({ "data": [] }));
    let _ = s.owner("ai/models", json!({ "id": "custom", "address": elsewhere }));
    assert!(!sent.recv().unwrap().contains("sk-secret"));
}

#[test]
fn nonsense_gets_a_proper_error() {
    let s = Server::start();
    let auth = format!("Bearer {}", s.token("A", &[]));
    let headers = [("Authorization", auth.as_str())];
    for (path, input, code) in [
        ("memory/open", json!([1]), "invalid"),
        ("memory/open", json!({ "nope": 1 }), "invalid"),
        ("memory/nope", json!({}), "not_found"),
    ] {
        let (_, body) = s.post(&format!("/api/v1/{path}"), &headers, &input);
        let body: Value = serde_json::from_str(&body).expect(&body);
        assert_eq!(body["error"]["code"], code, "{path}");
    }
}

#[test]
fn only_the_user_controls_dreaming() {
    let s = Server::start();
    let auth = format!("Bearer {}", s.token("A", &[]));
    for path in [
        "ai/list",
        "ai/add",
        "dream/start",
        "dream/list",
        "dream/undo",
    ] {
        let path = format!("/api/v1/{path}");
        let (status, _) = s.post(&path, &[("Authorization", &auth)], &json!({ "item": 1 }));
        assert_eq!(status, 403, "{path}");
    }
}

#[cfg(unix)]
#[test]
fn dreams_with_an_app_on_this_computer() {
    let s = Server::start();
    s.coffee();
    let heard = s.home.path().join("heard");
    let log = format!(
        "[ $1 = app-server ] && exit 1\nprintf '%s ' \"$@\" > {0}\n/bin/cat >> {0}\n",
        heard.display()
    );
    let heard = || std::fs::read_to_string(&heard).unwrap();

    // Each reports trouble its own way.
    let failed = r#"{"is_error":true,"result":"Please run /login"}"#;
    // Being here is enough for it to be used.
    s.install("claude", &format!("{log}echo '{failed}'; exit 1"));
    assert_eq!(s.dream()["error"], "Claude Code: Please run /login");
    s.install("codex", &format!("{log}echo 'out of credit' >&2; exit 1"));
    s.owner("ai/remove", json!({ "id": "claude-code" }))
        .unwrap();
    assert_eq!(s.dream()["error"], "Codex: out of credit");
    let said = heard();
    let (arguments, input) = said.split_once("You are tidying").unwrap();
    assert!(input.contains("Oat milk") && !arguments.contains("Oat milk"));

    s.install(
        "claude",
        &format!("{log}echo '{{\"structured_output\":{MERGE}}}'"),
    );
    s.owner("ai/add", json!({ "id": "claude-code" })).unwrap();
    // Codex still fails, so it moves on to the next.
    let dream = s.dream();
    assert_eq!(
        (&dream["error"], &dream["ai"]),
        (&Value::Null, &json!("Claude Code"))
    );
    assert_eq!(dream["items"].as_array().unwrap().len(), 1);
    assert!(heard().contains("--no-session-persistence"));
    let history = s.owner("dream/list", json!({})).unwrap();
    assert_eq!(history["dreams"].as_array().unwrap().len(), 3);
}

#[cfg(unix)]
#[test]
fn uses_the_plan_with_the_most_left() {
    let s = Server::start();
    s.coffee();
    s.install(
        "claude",
        r#"case "$1" in
        auth) echo '{"loggedIn":true,"subscriptionType":"pro","email":"me@example.com"}';;
        *) echo '{"result":"Current session: 85% used · resets 4pm (UTC)"}';; esac"#,
    );
    s.install(
        "codex",
        &format!(
            r#"if [ "$1" = exec ]; then echo '{MERGE}'; exit; fi
        read hello; echo '{{"id":0,"result":{{}}}}'; read ready; read one; read two
        echo '{{"method":"news"}}'
        echo '{{"id":2,"result":{{"rateLimits":{{"primary":{{"usedPercent":30,"windowDurationMins":10080,"resetsAt":1800834626}},"secondary":null}}}}}}'
        echo '{{"id":1,"result":{{"account":{{"type":"chatgpt","planType":"plus"}}}}}}'
        read forever"#
        ),
    );
    let accounts = s.owner("ai/accounts", json!({})).unwrap()["accounts"].clone();
    assert_eq!(
        accounts["claude-code"],
        json!({ "signed_in": true, "plan": "Pro", "left": 15.0,
                "limits": [{ "name": "Session", "used": 85.0, "resets": "4pm" }] })
    );
    assert_eq!(
        (&accounts["codex"]["plan"], &accounts["codex"]["left"]),
        (&json!("Plus"), &json!(70.0))
    );
    assert_eq!(accounts["codex"]["limits"][0]["name"], "Week");

    let order = |balance: bool, order: [&str; 2]| {
        s.owner("ai/arrange", json!({ "order": order, "balance": balance }))
            .unwrap();
        s.owner("ai/list", json!({})).unwrap()["chosen"][0]["id"].clone()
    };
    assert_eq!(order(false, ["codex", "claude-code"]), "codex");
    assert_eq!(order(true, ["claude-code", "codex"]), "claude-code");
    // The first has less left, so the second gets the work.
    let dream = s.dream();
    assert_eq!(
        (&dream["error"], &dream["ai"]),
        (&Value::Null, &json!("Codex"))
    );
}

/// If Codex can't say who is signed in, that isn't the same as nobody.
#[cfg(unix)]
#[test]
fn an_app_that_will_not_say_is_still_worth_asking() {
    let s = Server::start();
    s.coffee();
    s.install(
        "codex",
        &format!(
            r#"if [ "$1" = exec ]; then echo '{MERGE}'; exit; fi
        read hello; echo '{{"id":0,"result":{{}}}}'; read a; read b; read c
        echo '{{"id":1,"error":{{"code":-32601}}}}'; echo '{{"id":2,"error":{{"code":-32601}}}}'"#
        ),
    );
    assert_eq!(s.dream()["error"], Value::Null);
}

/// Portable can stand in for any other tool server, reached either way.
#[test]
fn passes_on_tools_from_other_servers() {
    let (s, other) = (Server::start(), Server::start());
    let (key, app) = (other.token("Gateway", &[]), s.token("App", &[]));
    let program = env!("CARGO_BIN_EXE_portable");
    let home = other.home.path().to_str().unwrap();
    let pasted = json!({ "command": program, "args": ["--home", home, "connect"],
                         "env": { "PORTABLE_TOKEN": key } });
    let added = s
        .owner(
            "tool/add",
            json!({ "what": pasted.to_string(), "name": "Notes" }),
        )
        .unwrap();
    assert_eq!(
        (&added["id"], &added["error"]),
        (&json!("notes"), &Value::Null)
    );
    s.owner(
        "tool/add",
        json!({ "what": format!("http://127.0.0.1:{}/mcp", other.port), "name": "Web notes",
                "keys": { "Authorization": format!("Bearer {key}") } }),
    )
    .unwrap();

    let list = || s.mcp(&app, "tools/list", json!({}))["result"]["tools"].clone();
    let named = |name: &str| {
        let all = list();
        all.as_array()
            .unwrap()
            .iter()
            .find(|t| t["name"] == name)
            .cloned()
    };
    // Just as the server describes it, but for the name.
    let mut passed_on = named("notes__memory_create").unwrap();
    passed_on["name"] = json!("memory_create");
    assert_eq!(Some(passed_on), named("memory_create"));

    let tea = json!({ "title": "Tea", "summary": "How I take it", "body": "Oolong." });
    let saved = s.tool(&app, "notes__memory_create", tea);
    assert_eq!(
        saved["structuredContent"]["updated_by"], "Gateway",
        "{saved}"
    );
    let found = s.tool(
        &app,
        "web-notes__memory_search",
        json!({ "query": "oolong" }),
    );
    assert_eq!(found["structuredContent"]["results"][0]["title"], "Tea");
    let mistake = s.tool(&app, "notes__memory_read", json!({ "id": "nope" }));
    assert_eq!(mistake["isError"], true);

    // On record, but for what was in it.
    let activity = s.owner("tool/activity", json!({ "limit": 2 })).unwrap();
    assert_eq!(activity["more"], true);
    let uses = activity["uses"].as_array().unwrap();
    assert!(uses[0]["error"].is_string(), "{activity}");
    assert_eq!(uses[1]["error"], Value::Null);
    assert_eq!(
        (&uses[1]["app"], &uses[1]["server"]),
        (&json!("App"), &json!("Web notes"))
    );
    assert!(uses.iter().all(|u| u["finished_at"].is_string()));
    assert!(!activity.to_string().contains("oolong"));

    // Off means off, not just out of sight.
    let off = json!({ "server": "notes", "tool": "memory_create", "on": false });
    s.owner("tool/switch", off).unwrap();
    assert_eq!(named("notes__memory_create"), None);
    let refused = s.mcp(
        &app,
        "tools/call",
        json!({ "name": "notes__memory_create", "arguments": {} }),
    );
    assert!(refused["error"].is_object(), "{refused}");
    let reader = s.token("Reader", &["--read-only"]);
    let refused = s.tool(&reader, "notes__memory_open", json!({}));
    assert_eq!(refused["structuredContent"]["error"]["code"], "forbidden");

    // Keys stay in, and the server comes back by itself after a restart.
    assert!(
        !s.owner("tool/list", json!({}))
            .unwrap()
            .to_string()
            .contains(&key)
    );
    drop(other);
    let gone = s.tool(&app, "web-notes__memory_open", json!({}));
    assert_eq!(gone["isError"], true, "{gone}");
    s.owner("tool/remove", json!({ "server": "notes" }))
        .unwrap();
    assert_eq!(named("notes__memory_open"), None);
}

#[test]
fn a_server_that_does_not_work_is_not_added() {
    let s = Server::start();
    let add = |what: String| s.owner("tool/add", json!({ "what": what })).unwrap_err();
    assert!(add("npx -y thing".into()).contains("isn't installed"));
    // It says why it stopped.
    let program = env!("CARGO_BIN_EXE_portable");
    let error = add(format!("{program} nonsense"));
    assert!(error.contains("unrecognized subcommand"), "{error}");
    let own = format!("http://127.0.0.1:{}/mcp", s.port);
    assert!(add(own.clone()).contains("needs a key"));
    let ourselves = json!({ "what": own, "keys": { "Authorization": format!("Bearer {}", s.token("A", &[])) } });
    let error = s.owner("tool/add", ourselves).unwrap_err();
    assert!(error.contains("Portable itself"), "{error}");
    let list = s.owner("tool/list", json!({})).unwrap();
    assert_eq!(list["servers"], json!([]));
}

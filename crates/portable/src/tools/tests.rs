use super::{
    how::{How, Pasted, parse},
    *,
};
use crate::operation::testing::{Test, agent};
use std::collections::BTreeMap;

fn fields(pairs: &[(&str, &str)]) -> BTreeMap<String, String> {
    let own = |(k, v): &(&str, &str)| (k.to_string(), v.to_string());
    pairs.iter().map(own).collect()
}

fn program(name: &str, words: &[&str], env: &[(&str, &str)]) -> Pasted {
    Pasted {
        name: name.into(),
        how: How::Program {
            command: words[0].into(),
            args: words[1..].iter().map(|w| w.to_string()).collect(),
            env: fields(env),
            folder: None,
        },
    }
}

fn web(name: &str, url: &str, headers: &[(&str, &str)]) -> Pasted {
    Pasted {
        name: name.into(),
        how: How::Web {
            url: url.into(),
            headers: fields(headers),
        },
    }
}

#[test]
fn reads_what_instructions_say_to_paste() {
    let github = "@modelcontextprotocol/server-github@latest";
    let cases = [
        (
            "https://mcp.linear.app/mcp",
            web("Linear", "https://mcp.linear.app/mcp", &[]),
        ),
        (
            "http://127.0.0.1:3845/mcp",
            web("127.0.0.1", "http://127.0.0.1:3845/mcp", &[]),
        ),
        (
            "$ TOKEN=a npx -y @modelcontextprotocol/server-github@latest \\\n  --name 'two words'",
            program(
                "Github",
                &["npx", "-y", github, "--name", "two words"],
                &[("TOKEN", "a")],
            ),
        ),
        (
            "docker run -i --rm -e TOKEN ghcr.io/github/github-mcp-server:1",
            program(
                "Github",
                &[
                    "docker",
                    "run",
                    "-i",
                    "--rm",
                    "-e",
                    "TOKEN",
                    "ghcr.io/github/github-mcp-server:1",
                ],
                &[],
            ),
        ),
        (
            "claude mcp add --transport http sentry https://mcp.sentry.dev/mcp --header 'X-Key: b'",
            web("sentry", "https://mcp.sentry.dev/mcp", &[("X-Key", "b")]),
        ),
        (
            "claude mcp add files -s user -e A=1 -- npx -y files --transport stdio",
            program(
                "files",
                &["npx", "-y", "files", "--transport", "stdio"],
                &[("A", "1")],
            ),
        ),
        (
            "codex mcp add docs --url https://example.com/mcp",
            web("docs", "https://example.com/mcp", &[]),
        ),
        (
            r#"{"mcpServers":{"db":{"command":"uvx","args":["db"],"env":{"A":"1"}}}}"#,
            program("db", &["uvx", "db"], &[("A", "1")]),
        ),
        (
            r#""docs": {"type":"http","url":"https://example.com/mcp"},"#,
            web("docs", "https://example.com/mcp", &[]),
        ),
        (
            r#""/My Apps/weather" --x"#,
            program("Weather", &["/My Apps/weather", "--x"], &[]),
        ),
        (
            r#"{"command":"/opt/weather-mcp"}"#,
            program("Weather", &["/opt/weather-mcp"], &[]),
        ),
    ];
    for (pasted, expected) in cases {
        assert_eq!(parse(pasted).unwrap(), expected, "{pasted}");
    }
    let refused = [
        ("", "paste"),
        ("npx 'oops", "never closed"),
        ("{\"mcpServers\": {", "mistake"),
        ("{\"mcpServers\": {}}", "no server"),
        ("https://example.com/mcp and more", "after the web address"),
        ("https://", "isn't a web address"),
        (
            r#"{"a":{"command":"a"},"b":{"command":"b"}}"#,
            "one at a time",
        ),
        (r#"{"a":{"command":"a","env":{"K":"${K}"}}}"#, "blank"),
        (r#"{"a":{"type":"sse","url":"https://a.b/sse"}}"#, "SSE"),
        ("claude mcp add lonely", "needs a name"),
    ];
    for (pasted, why) in refused {
        let error = parse(pasted).unwrap_err().to_string();
        assert!(error.contains(why), "{pasted}: {error}");
    }
}

#[test]
fn keys_are_never_shown() {
    let pasted = [
        "K=hunter2 npx -y thing --key hunter2",
        "docker run -e K=hunter2 mcp/thing --key hunter2",
        "/opt/thing --key=hunter2",
        "https://example.com/hunter2/mcp?key=hunter2",
        "claude mcp add x https://example.com/mcp -H 'Authorization: Bearer hunter2'",
    ];
    for pasted in pasted {
        let shown = parse(pasted).unwrap().how.summary();
        assert!(!shown.is_empty() && !shown.contains("hunter2"), "{shown}");
    }
}

fn server(id: &str, tools: &[&str]) -> Server {
    let tool = |name: &&str| Tool::new(name.to_string(), "", serde_json::Map::new());
    Server {
        uid: String::new(),
        setup_version: Default::default(),
        pass_version: Default::default(),
        id: id.into(),
        name: id.to_uppercase(),
        how: parse("https://example.com/mcp").unwrap().how,
        on: true,
        tools: tools.iter().map(tool).collect(),
        off: BTreeSet::new(),
        error: None,
        pass: None,
        own: None,
        signed_out: false,
    }
}

#[test]
fn names_suit_every_app() {
    let s = server("files", &[]);
    assert_eq!(s.public("read_file"), "files__read_file");
    let odd = [s.public("a.b"), s.public("a/b"), s.public("a_b")];
    let long = [s.public(&"x".repeat(90)), s.public(&"x".repeat(91))];
    let all: BTreeSet<_> = odd.iter().chain(&long).collect();
    assert_eq!(all.len(), 5, "{all:?}");
    for name in all {
        assert!(name.len() <= MAX_NAME, "{name}");
        let plain = |c: char| c.is_ascii_alphanumeric() || "_-".contains(c);
        assert!(name.chars().all(plain), "{name}");
    }

    let taken = [server("my-files", &[]), server("my-files-2", &[])];
    assert_eq!(unique("My Files!", &taken), "my-files-3");
    assert_eq!(unique("日本", &taken), "tools");
    assert!(unique(&"long name ".repeat(9), &[]).len() <= MAX_ID);
}

#[test]
fn only_what_is_on_is_offered() {
    let t = Test::new();
    let store = &t.portable.store;
    let names = |caller: &Caller| -> Vec<_> {
        let tools = offered(store, caller).unwrap();
        tools.into_iter().map(|t| t.name.to_string()).collect()
    };
    update(store, |s| {
        s.0 = vec![server("a", &["one", "two"]), server("b", &["three"])];
        Ok(())
    })
    .unwrap();
    let app = agent("A");
    assert_eq!(names(&app), ["a__one", "a__two", "b__three"]);
    let hello = introduction(store, &app).unwrap().unwrap();
    assert!(hello.ends_with("A, B."), "{hello}");

    t.owner(
        "tool.switch",
        json!({ "server": "a", "tool": "one", "on": false }),
    );
    t.owner("tool.switch", json!({ "server": "b", "on": false }));
    assert_eq!(names(&app), ["a__two"]);
    let hello = introduction(store, &app).unwrap().unwrap();
    assert!(hello.ends_with(": A."), "{hello}");
    // A tool stays off when the server is asked again what it has.
    note(store, "a", Ok(server("a", &["one", "four"]).tools)).unwrap();
    assert_eq!(names(&app), ["a__four"]);

    let mut reader = agent("Reader");
    reader.scopes = vec![Scope::MemoryRead];
    assert!(names(&reader).is_empty());
    assert!(introduction(store, &reader).unwrap().is_none());
    for op in OPERATIONS {
        let refused = t.run(&app, op.name, json!({}));
        assert!(matches!(refused, Err(Error::Forbidden(_))), "{}", op.name);
    }
}

#[test]
fn finds_servers_that_other_apps_use() {
    let t = Test::new();
    let user = t.dir.path().join("user");
    std::fs::create_dir_all(user.join(".codex")).unwrap();
    let claude = r#"{"mcpServers":{
        "files":{"command":"npx","args":["-y","files"],"env":{"K":"hunter2"}},
        "blank":{"command":"npx","args":["x"],"env":{"K":"${K}"}},
        "portable":{"type":"http","url":"http://127.0.0.1:1/mcp","headers":{"Authorization":"Bearer ptbl_x"}}}}"#;
    std::fs::write(user.join(".claude.json"), claude).unwrap();
    let codex = "[mcp_servers.same]\ncommand = \"npx\"\nargs = [\"-y\", \"files\"]\nenv = { K = \"hunter2\" }\n\
                 [mcp_servers.docs]\nurl = \"https://example.com/mcp\"\nstartup_timeout_sec = 5\n";
    std::fs::write(user.join(".codex/config.toml"), codex).unwrap();

    let list = t.owner("tool.list", json!({}));
    assert!(!list.to_string().contains("hunter2"));
    let found: Vec<_> = list["found"].as_array().unwrap().iter().collect();
    let names: Vec<_> = found.iter().map(|f| f["name"].as_str().unwrap()).collect();
    assert_eq!(names, ["files", "blank", "docs"]);
    assert_eq!(found[0]["runs"], "npx files");
    assert!(found[1]["problem"].as_str().unwrap().contains("blank"));
}

#[test]
fn looks_for_icons_only_where_it_should() {
    let about = |value: Value| serde_json::from_value(value).unwrap();
    let web = |url: &str| parse(url).unwrap().how;
    let of = |url: &str, info: Value| icon::candidates(&web(url), Some(&about(info)));
    let plain = json!({ "name": "x", "version": "1" });

    let found = of("https://mcp.example.com/mcp?key=hunter2", plain.clone());
    let expected = [
        "https://mcp.example.com/favicon.ico",
        "https://example.com/favicon.ico",
    ];
    assert_eq!(found, expected);
    // Whoever has the rest of this name isn't who has the server.
    let found = of("https://me.workers.dev/mcp", plain.clone());
    assert_eq!(found, ["https://me.workers.dev/favicon.ico"]);
    for private in [
        "http://localhost:1/mcp",
        "http://10.0.0.1/mcp",
        "http://nas.local/mcp",
    ] {
        assert!(of(private, plain.clone()).is_empty(), "{private}");
    }

    let sent = json!({ "name": "x", "version": "1", "websiteUrl": "https://example.org/about", "icons": [
        { "src": "https://a.example/dark.png", "theme": "dark", "sizes": ["64x64"] },
        { "src": "https://a.example/16.png", "sizes": ["16x16"] },
        { "src": "https://a.example/64.png", "sizes": ["64x64"] },
        { "src": "https://192.168.1.1/admin.png" },
        { "src": "file:///etc/passwd" }] });
    let found = of("http://localhost:1/mcp", sent);
    let expected = [
        "https://a.example/64.png",
        "https://a.example/16.png",
        "https://example.org/favicon.ico",
    ];
    assert_eq!(found, expected);
}

#[test]
fn icons_are_really_images() {
    let svg = b"<?xml version=\"1.0\"?><svg xmlns=\"http://www.w3.org/2000/svg\"/>";
    let start = |bytes: &[u8]| icon::image(bytes).map(|i| i[..14].to_string());
    assert_eq!(start(svg).as_deref(), Some("data:image/svg"));
    assert_eq!(start(b"\x89PNG\r\n").as_deref(), Some("data:image/png"));
    let mut huge = b"\x89PNG".to_vec();
    huge.resize(200_000, 0);
    for bad in [
        &b"<!DOCTYPE html><html><svg/></html>"[..],
        b"",
        b"not found",
        &huge,
    ] {
        assert_eq!(start(bad), None);
    }
}

#[test]
fn a_use_is_on_record_however_it_ends() {
    let t = Test::new();
    let store = &t.portable.store;
    let server = server("files", &["read"]);
    let begin = || activity::begin(store, &agent("A"), &server, &server.tools[0]).unwrap();
    let latest = || t.owner("tool.activity", json!({}))["uses"][0].clone();

    let going = begin();
    assert_eq!(latest()["finished_at"], Value::Null);
    going.finish(None);
    assert!(latest()["finished_at"].is_string() && latest()["error"].is_null());

    // The app hung up.
    drop(begin());
    assert!(latest()["error"].as_str().unwrap().contains("stopped"));
    // Portable was killed.
    std::mem::forget(begin());
    assert_eq!(latest()["error"], Value::Null);
    activity::close(store).unwrap();
    assert!(latest()["error"].as_str().unwrap().contains("stopped"));

    let old = "UPDATE tool_uses SET created_at = '2020-01-01T00:00:00.000Z'";
    store.conn().execute(old, []).unwrap();
    begin().finish(None);
    let uses = t.owner("tool.activity", json!({}))["uses"].clone();
    assert_eq!(uses.as_array().unwrap().len(), 1);
}

#[test]
fn the_catalog_can_be_added() {
    let t = Test::new();
    let servers = known();
    for k in &servers {
        // Added the way it is listed, or it wouldn't be recognised afterwards.
        let how = parse(&k.url).unwrap().how;
        assert!(matches!(how, How::Web { url, .. } if url == k.url && url.starts_with("https://")));
        assert!(!k.name.is_empty() && k.about.len() <= 60, "{}", k.about);
        assert_eq!(k.key_page.is_some(), k.access == Access::Key, "{}", k.name);
        assert_eq!(k.app.is_some(), k.access == Access::OwnApp, "{}", k.name);
    }
    let urls: BTreeSet<_> = servers.iter().map(|k| &k.url).collect();
    assert_eq!(urls.len(), servers.len());

    let mut have = server("notes", &[]);
    have.how = parse(&servers[0].url).unwrap().how;
    update(&t.portable.store, |s| {
        s.0 = vec![have];
        Ok(())
    })
    .unwrap();
    let list = t.owner("tool.catalog", json!({}))["servers"].clone();
    assert_eq!(
        (&list[0]["added"], &list[1]["added"]),
        (&json!(true), &json!(false))
    );
}

#[test]
fn an_app_made_once_does_for_the_whole_company() {
    let find = |name: &str| known().into_iter().find(|k| k.name == name).unwrap();
    let how = |name: &str| parse(&find(name).url).unwrap().how;
    let refused = own_app(&how("Gmail"), None, &[]).err().unwrap();
    assert!(refused.to_string().contains("Tools page"), "{refused}");

    let given = GivenApp {
        client_id: " mine ".into(),
        client_secret: Some("hunter2\n".into()),
    };
    let own = own_app(&how("Gmail"), Some(given), &[]).unwrap().unwrap();
    assert_eq!((&*own.id, own.secret.as_deref()), ("mine", Some("hunter2")));
    let mut gmail = server("gmail", &[]);
    gmail.how = how("Gmail");
    gmail.own = Some(own);
    assert!(!gmail.to_json().to_string().contains("hunter2"));
    let have = [gmail];
    let own = |name: &str| own_app(&how(name), None, &have);
    assert_eq!(own("Google Drive").unwrap().unwrap().id, "mine");
    assert!(own("Asana").is_err());
    assert!(own("Notion").unwrap().is_none());
}

/// The sample reads the page we publish, and checks it as a strict one would.
#[test]
fn services_that_refuse_new_apps_are_shown_the_id_page() {
    use crate::operation::testing::{Sample, get, wait};
    let sample = Sample::start(&["--id-page"]);
    let mut t = Test::new();
    t.portable.port = crate::cli::DEFAULT_PORT;
    let added = t.owner("tool.add", json!({ "what": sample.url, "name": "Weather" }));
    let query = sample.allow(added["sign_in_url"].as_str().unwrap());
    assert!(wait(super::finish_sign_in(&t.portable, &query)));
    // It counts as the same app when the sign-in is renewed, too.
    get(&sample.url.replace("/mcp", "/expire"));
    t.owner("tool.refresh", json!({ "server": "weather" }));
    let list = t.owner("tool.list", json!({}));
    assert_eq!(list["servers"][0]["tools"].as_array().unwrap().len(), 3);
    assert_eq!(list["servers"][0]["error"], json!(null));
    let refreshes = get(&sample.url.replace("/mcp", "/expire"));
    assert_eq!(refreshes, r#"{"refreshes":1}"#);
}

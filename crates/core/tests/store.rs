use portable_core::{Caller, Error, Key, Scope, Store, ops};
use serde_json::{Value, json};
use std::path::Path;

fn open(dir: &Path) -> Store {
    Store::open(&dir.join("t.db"), &Key::Raw([7; 32])).unwrap()
}

fn agent(name: &str) -> Caller {
    Caller {
        id: name.into(),
        name: name.into(),
        scopes: vec![Scope::MemoryRead, Scope::MemoryWrite],
    }
}

fn run(store: &Store, caller: &Caller, op: &str, input: Value) -> Result<Value, Error> {
    ops::find(op).unwrap().run(store, caller, input)
}

fn note(title: &str, body: &str, project: Option<&str>) -> Value {
    json!({ "title": title, "summary": format!("about {title}"), "body": body, "project": project })
}

#[test]
fn nothing_readable_reaches_disk() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    run(
        &store,
        &agent("a"),
        "memory.create",
        note("Canary", "xylophone-canary", None),
    )
    .unwrap();
    // Check while open, so the write-ahead log is covered too.
    let mut files = 0;
    for file in std::fs::read_dir(dir.path()).unwrap() {
        let bytes = std::fs::read(file.unwrap().path()).unwrap();
        for needle in [&b"xylophone"[..], b"Canary", b"SQLite format 3"] {
            assert!(!bytes.windows(needle.len()).any(|w| w == needle));
        }
        files += 1;
    }
    assert!(files >= 2, "expected a database and a write-ahead log");
}

#[test]
fn wrong_or_empty_key_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    drop(open(dir.path()));
    let path = dir.path().join("t.db");
    assert!(matches!(
        Store::open(&path, &Key::Raw([8; 32])),
        Err(Error::Locked)
    ));
    assert!(matches!(
        Store::open(&path, &Key::Passphrase("x".into())),
        Err(Error::Locked)
    ));
    assert!(matches!(
        Store::open(&path, &Key::Passphrase("".into())),
        Err(Error::Invalid(_))
    ));
    drop(open(dir.path()));
}

#[test]
fn outdated_writes_are_rejected_with_the_current_version() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let (a, b) = (agent("a"), agent("b"));
    let first = run(
        &store,
        &a,
        "memory.create",
        note("Editor", "uses vim", None),
    )
    .unwrap();
    let base =
        |body| json!({ "id": first["id"], "base_revision": first["revision"], "body": body });
    run(&store, &a, "memory.update", base("uses helix")).unwrap();
    match run(&store, &b, "memory.update", base("uses emacs")) {
        Err(Error::Conflict(current)) => assert_eq!(current.body, "uses helix"),
        other => panic!("expected a conflict, got {other:?}"),
    }
    let delete = json!({ "id": first["id"], "base_revision": first["revision"] });
    assert!(matches!(
        run(&store, &b, "memory.delete", delete),
        Err(Error::Conflict(_))
    ));
}

#[test]
fn concurrent_writers_lose_nothing() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let id = run(
        &store,
        &agent("a"),
        "memory.create",
        note("Log", "start", None),
    )
    .unwrap()["id"]
        .clone();
    std::thread::scope(|s| {
        for t in 0..4 {
            let (store, id) = (&store, &id);
            s.spawn(move || {
                let me = agent(&format!("agent{t}"));
                for n in 0..10 {
                    loop {
                        let m = run(store, &me, "memory.read", json!({ "id": id })).unwrap();
                        let body = format!("{}\nfact-{t}-{n}.", m["body"].as_str().unwrap());
                        match run(
                            store,
                            &me,
                            "memory.update",
                            json!({ "id": id, "base_revision": m["revision"], "body": body }),
                        ) {
                            Ok(_) => break,
                            Err(Error::Conflict(_)) => continue,
                            Err(e) => panic!("{e}"),
                        }
                    }
                }
            });
        }
    });
    let m = run(&store, &agent("a"), "memory.read", json!({ "id": id })).unwrap();
    let body = m["body"].as_str().unwrap();
    for t in 0..4 {
        for n in 0..10 {
            assert!(body.contains(&format!("fact-{t}-{n}.")));
        }
    }
}

#[test]
fn delete_hides_and_restore_brings_back() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let a = agent("a");
    let m = run(
        &store,
        &a,
        "memory.create",
        note("Pet", "a corgi called Biscuit", None),
    )
    .unwrap();
    let id = json!({ "id": m["id"] });
    run(
        &store,
        &a,
        "memory.delete",
        json!({ "id": m["id"], "base_revision": m["revision"] }),
    )
    .unwrap();
    assert!(matches!(
        run(&store, &a, "memory.read", id.clone()),
        Err(Error::NotFound(_))
    ));
    let hits = run(&store, &a, "memory.search", json!({ "query": "corgi" })).unwrap();
    assert_eq!(hits["results"], json!([]));

    run(
        &store,
        &a,
        "memory.restore",
        json!({ "id": m["id"], "revision": m["revision"] }),
    )
    .unwrap();
    assert_eq!(
        run(&store, &a, "memory.read", id.clone()).unwrap()["body"],
        m["body"]
    );
    let history = run(&store, &a, "memory.history", id).unwrap();
    let deleted: Vec<_> = history["revisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| r["deleted"].clone())
        .collect();
    assert_eq!(deleted, [false, true, false]);
}

#[test]
fn projects_scope_search_and_index() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let a = agent("a");
    run(
        &store,
        &a,
        "memory.create",
        note("General", "deploy carefully", None),
    )
    .unwrap();
    run(
        &store,
        &a,
        "memory.create",
        note("App", "deploy with fly", Some("git@github.com:me/app.git")),
    )
    .unwrap();
    run(
        &store,
        &a,
        "memory.create",
        note("Other", "deploy with ssh", Some("me/other")),
    )
    .unwrap();

    let titles = |v: &Value| -> Vec<String> {
        v.as_array()
            .unwrap()
            .iter()
            .map(|m| m["title"].as_str().unwrap().into())
            .collect()
    };
    let project = "https://github.com/me/app";
    let index = run(&store, &a, "memory.open", json!({ "project": project })).unwrap();
    assert_eq!(titles(&index["memories"]), ["App", "General"]);
    assert_eq!(index["projects"], json!(["github.com/me/app", "me/other"]));
    let hits = run(
        &store,
        &a,
        "memory.search",
        json!({ "query": "deploy", "project": project }),
    )
    .unwrap();
    assert_eq!(hits["results"].as_array().unwrap().len(), 2);
    let hits = run(&store, &a, "memory.search", json!({ "query": "deploying" })).unwrap();
    assert_eq!(
        hits["results"].as_array().unwrap().len(),
        3,
        "stemming and all projects"
    );
}

#[test]
fn search_text_is_never_query_syntax() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let a = agent("a");
    run(
        &store,
        &a,
        "memory.create",
        note("C++", "it's \"quoted\" AND odd", None),
    )
    .unwrap();
    for query in [
        "\"",
        "body:x OR",
        "NEAR(a b",
        "it's \"quoted",
        "a* -b ^c",
        "AND",
    ] {
        match run(&store, &a, "memory.search", json!({ "query": query })) {
            Ok(_) | Err(Error::Invalid(_)) => {}
            Err(e) => panic!("{query}: {e}"),
        }
    }
}

#[test]
fn tokens_and_scopes() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let owner = Caller::owner();
    let c = run(
        &store,
        &owner,
        "client.create",
        json!({ "name": "Reader", "read_only": true }),
    )
    .unwrap();
    let token = c["token"].as_str().unwrap();
    let reader = store.authenticate(token).unwrap().unwrap();
    assert!(run(&store, &reader, "memory.open", json!({})).is_ok());
    for (op, input) in [
        ("memory.create", note("x", "y", None)),
        ("client.create", json!({ "name": "evil" })),
        ("client.list", json!({})),
    ] {
        assert!(
            matches!(run(&store, &reader, op, input), Err(Error::Forbidden(_))),
            "{op}"
        );
    }
    assert!(store.authenticate("ptbl_nope").unwrap().is_none());
    run(&store, &owner, "client.revoke", json!({ "id": c["id"] })).unwrap();
    assert!(store.authenticate(token).unwrap().is_none());
    let list = run(&store, &owner, "client.list", json!({})).unwrap();
    assert!(!list.to_string().contains(token));
}

#[test]
fn index_lines_cannot_be_broken_up() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let a = agent("a");
    let m = run(
        &store,
        &a,
        "memory.create",
        json!({ "title": "a\n# b", "summary": "c\r\nd", "body": "e\nf" }),
    )
    .unwrap();
    assert_eq!(
        (&m["title"], &m["summary"], &m["body"]),
        (&json!("a # b"), &json!("c d"), &json!("e\nf"))
    );
    let mut long = note("x", "y", None);
    long["title"] = json!("é".repeat(121));
    assert!(matches!(
        run(&store, &a, "memory.create", long),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn listing_filters_pages_and_counts() {
    let dir = tempfile::tempdir().unwrap();
    let store = open(dir.path());
    let a = agent("a");
    for n in 0..5 {
        run(
            &store,
            &a,
            "memory.create",
            note(&format!("g{n}"), "x", None),
        )
        .unwrap();
    }
    run(&store, &a, "memory.create", note("p", "x", Some("me/app"))).unwrap();
    let gone = run(&store, &a, "memory.create", note("gone", "x", None)).unwrap();
    run(
        &store,
        &a,
        "memory.delete",
        json!({ "id": gone["id"], "base_revision": gone["revision"] }),
    )
    .unwrap();

    let list = |input| run(&store, &a, "memory.list", input).unwrap();
    let count = |v: &Value| v["memories"].as_array().unwrap().len();
    let page = list(json!({ "limit": 4 }));
    assert_eq!(
        (count(&page), &page["total"], &page["all"]),
        (4, &json!(6), &json!(6))
    );
    assert_eq!((&page["general"], &page["deleted"]), (&json!(5), &json!(1)));
    assert_eq!(page["projects"], json!([{ "name": "me/app", "count": 1 }]));
    assert_eq!(count(&list(json!({ "limit": 4, "offset": 4 }))), 2);
    assert_eq!(count(&list(json!({ "filter": "general" }))), 5);
    assert_eq!(count(&list(json!({ "project": "me/app" }))), 1);
    assert_eq!(
        list(json!({ "filter": "deleted" }))["memories"][0]["title"],
        "gone"
    );
    // Agents can hide a memory but only the owner can destroy one.
    let erase = run(&store, &a, "memory.erase", json!({ "id": gone["id"] }));
    assert!(matches!(erase, Err(Error::Forbidden(_))));
}

/// Platforms use different encryption libraries. These files were written with
/// OpenSSL and must open everywhere, or people would lose their memories.
#[test]
fn databases_open_on_every_platform() {
    let fixtures = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    for (name, key) in [
        ("raw.db", Key::Raw([7; 32])),
        ("passphrase.db", Key::Passphrase("correct horse".into())),
    ] {
        // Work on a copy, since opening a database can change it.
        let dir = tempfile::tempdir().unwrap();
        let path = dir.path().join(name);
        std::fs::copy(fixtures.join(name), &path).unwrap();
        let store = Store::open(&path, &key).unwrap();
        let hits = run(
            &store,
            &agent("a"),
            "memory.search",
            json!({ "query": "corgi" }),
        )
        .unwrap();
        assert_eq!(hits["results"][0]["title"], "Fixture", "{name}");
        run(
            &store,
            &agent("a"),
            "memory.create",
            note("New", "still writable", None),
        )
        .unwrap();
    }
}

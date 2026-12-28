use crate::{
    access::Caller,
    error::Error,
    operation::testing::{Test, agent},
    store::Store,
};
use serde_json::{Value, json};

fn note(title: &str, body: &str, project: Option<&str>) -> Value {
    json!({ "title": title, "summary": format!("about {title}"), "body": body, "project": project })
}

#[test]
fn outdated_writes_are_rejected_with_the_current_version() {
    let t = Test::new();
    let (a, b) = (agent("a"), agent("b"));
    let first = t
        .run(&a, "memory.create", note("Editor", "uses vim", None))
        .unwrap();
    let base =
        |body| json!({ "id": first["id"], "base_revision": first["revision"], "body": body });
    t.run(&a, "memory.update", base("uses helix")).unwrap();
    match t.run(&b, "memory.update", base("uses emacs")) {
        Err(Error::Conflict(current)) => assert_eq!(current.body, "uses helix"),
        other => panic!("expected a conflict, got {other:?}"),
    }
    let delete = json!({ "id": first["id"], "base_revision": first["revision"] });
    assert!(matches!(
        t.run(&b, "memory.delete", delete),
        Err(Error::Conflict(_))
    ));
}

#[test]
fn concurrent_writers_lose_nothing() {
    let t = Test::new();
    let id = t
        .run(&agent("a"), "memory.create", note("Log", "start", None))
        .unwrap()["id"]
        .clone();
    std::thread::scope(|s| {
        for n_agent in 0..4 {
            let (t, id) = (&t, &id);
            s.spawn(move || {
                let me = agent(&format!("agent{n_agent}"));
                for n in 0..10 {
                    loop {
                        let m = t.run(&me, "memory.read", json!({ "id": id })).unwrap();
                        let body = format!("{}\nfact-{n_agent}-{n}.", m["body"].as_str().unwrap());
                        match t.run(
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
    let m = t
        .run(&agent("a"), "memory.read", json!({ "id": id }))
        .unwrap();
    let body = m["body"].as_str().unwrap();
    for n_agent in 0..4 {
        for n in 0..10 {
            assert!(body.contains(&format!("fact-{n_agent}-{n}.")));
        }
    }
}

#[test]
fn delete_hides_and_restore_brings_back() {
    let t = Test::new();
    let a = agent("a");
    let m = t
        .run(
            &a,
            "memory.create",
            note("Pet", "a corgi called Biscuit", None),
        )
        .unwrap();
    let id = json!({ "id": m["id"] });
    t.run(
        &a,
        "memory.delete",
        json!({ "id": m["id"], "base_revision": m["revision"] }),
    )
    .unwrap();
    assert!(matches!(
        t.run(&a, "memory.read", id.clone()),
        Err(Error::NotFound(_))
    ));
    let hits = t
        .run(&a, "memory.search", json!({ "query": "corgi" }))
        .unwrap();
    assert_eq!(hits["results"], json!([]));

    t.run(
        &a,
        "memory.restore",
        json!({ "id": m["id"], "revision": m["revision"] }),
    )
    .unwrap();
    assert_eq!(
        t.run(&a, "memory.read", id.clone()).unwrap()["body"],
        m["body"]
    );
    let history = t.run(&a, "memory.history", id).unwrap();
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
    let t = Test::new();
    let a = agent("a");
    t.run(
        &a,
        "memory.create",
        note("General", "deploy carefully", None),
    )
    .unwrap();
    t.run(
        &a,
        "memory.create",
        note("App", "deploy with fly", Some("git@github.com:me/app.git")),
    )
    .unwrap();
    t.run(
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
    let index = t
        .run(&a, "memory.open", json!({ "project": project }))
        .unwrap();
    assert_eq!(titles(&index["memories"]), ["App", "General"]);
    assert_eq!(index["projects"], json!(["github.com/me/app", "me/other"]));
    let hits = t
        .run(
            &a,
            "memory.search",
            json!({ "query": "deploy", "project": project }),
        )
        .unwrap();
    assert_eq!(hits["results"].as_array().unwrap().len(), 2);
    let hits = t
        .run(&a, "memory.search", json!({ "query": "deploying" }))
        .unwrap();
    assert_eq!(
        hits["results"].as_array().unwrap().len(),
        3,
        "stemming and all projects"
    );
}

#[test]
fn search_text_is_never_query_syntax() {
    let t = Test::new();
    let a = agent("a");
    t.run(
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
        match t.run(&a, "memory.search", json!({ "query": query })) {
            Ok(_) | Err(Error::Invalid(_)) => {}
            Err(e) => panic!("{query}: {e}"),
        }
    }
}

#[test]
fn index_lines_cannot_be_broken_up() {
    let t = Test::new();
    let a = agent("a");
    let m = t
        .run(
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
        t.run(&a, "memory.create", long),
        Err(Error::Invalid(_))
    ));
}

#[test]
fn listing_filters_pages_and_counts() {
    let t = Test::new();
    let a = agent("a");
    for n in 0..5 {
        t.run(&a, "memory.create", note(&format!("g{n}"), "x", None))
            .unwrap();
    }
    t.run(&a, "memory.create", note("p", "x", Some("me/app")))
        .unwrap();
    let gone = t.run(&a, "memory.create", note("gone", "x", None)).unwrap();
    t.run(
        &a,
        "memory.delete",
        json!({ "id": gone["id"], "base_revision": gone["revision"] }),
    )
    .unwrap();

    let list = |input| t.run(&a, "memory.list", input).unwrap();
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
    let erase = t.run(&a, "memory.erase", json!({ "id": gone["id"] }));
    assert!(matches!(erase, Err(Error::Forbidden(_))));
}

#[test]
fn a_busy_project_does_not_crowd_out_the_rest() {
    let m = Test::new();
    m.add("Coffee order", "Flat white");
    m.agent(
        "memory.create",
        json!({ "title": "Vital", "summary": "s", "body": "b", "project": "me/other", "pinned": true }),
    );
    for n in 0..150 {
        m.agent(
            "memory.create",
            json!({ "title": format!("Note {n}"), "summary": "x".repeat(200), "body": "b", "project": "me/app" }),
        );
    }
    let index = m.agent("memory.open", json!({ "project": "me/app" }));
    let shown = index["memories"].as_array().unwrap();
    assert_eq!(shown[1]["title"], "Coffee order");
    assert!(shown[0]["title"].as_str().unwrap().starts_with("Note 14"));
    assert!(index["memories"].to_string().len() < 20_000);
    assert_eq!(shown.len() as u64 + index["omitted"].as_u64().unwrap(), 151);

    let index = m.agent("memory.open", json!({}));
    assert_eq!(index["memories"][0]["title"], "Vital");
    assert_eq!(index["memories"][1]["title"], "Coffee order");
}

#[test]
fn short_memories_that_apply_everywhere_are_shown_whole() {
    let m = Test::new();
    let add = |title: &str, body: &str, project: Option<&str>| {
        m.agent(
            "memory.create",
            json!({ "title": title, "summary": "s", "body": body, "project": project }),
        );
    };
    add("Short", "British spelling.", None);
    add("Long", &"x".repeat(1000), None);
    add("Project", "Port 5433.", Some("me/app"));
    let index = m.agent("memory.open", json!({ "project": "me/app" }));
    for entry in index["memories"].as_array().unwrap() {
        let expected = match entry["title"].as_str().unwrap() {
            "Short" => json!("British spelling."),
            _ => json!(null),
        };
        assert_eq!(entry["body"], expected, "{entry}");
    }
}

#[test]
fn ordinary_questions_find_the_right_memory() {
    let m = Test::new();
    m.add(
        "Deploys",
        "What the team does in the evening is up to the user",
    );
    m.agent(
        "memory.create",
        json!({ "title": "Coffee order", "summary": "Flat white", "body": "Oat milk",
                "keywords": "drink, morning" }),
    );
    let search = |q: &str| m.agent("memory.search", json!({ "query": q }));
    let found = search("What does the user drink in the morning?");
    assert_eq!(found["results"].as_array().unwrap().len(), 1);
    assert_eq!(found["results"][0]["title"], "Coffee order");
    assert!(
        search("the what")["results"][0].is_object(),
        "better than nothing"
    );
    assert!(search("spaceship")["hint"].is_string());
}

#[test]
fn small_edits_keep_the_rest() {
    let m = Test::new();
    let first = m.add("Plan", "Ship on Friday.\n\nTell Friday's team.");
    let edit = |of: &Value, with: Value| {
        let mut input = json!({ "id": of["id"], "base_revision": of["revision"] });
        for (k, v) in with.as_object().unwrap() {
            input[k] = v.clone();
        }
        m.run(&agent("Agent"), "memory.update", input)
    };
    let twice = edit(
        &first,
        json!({ "replace": { "old": "Friday", "new": "Monday" } }),
    );
    assert!(matches!(twice, Err(Error::Invalid(_))));
    let both = edit(&first, json!({ "append": "x", "body": "y" }));
    assert!(matches!(both, Err(Error::Invalid(_))));
    let second = edit(
        &first,
        json!({ "replace": { "old": "on Friday", "new": "on Monday" } }),
    )
    .unwrap();
    let third = edit(&second, json!({ "append": "Then rest." })).unwrap();
    assert_eq!(
        third["body"],
        "Ship on Monday.\n\nTell Friday's team.\n\nThen rest."
    );
}

#[test]
fn only_changing_what_it_says_changes_who_said_it() {
    let t = Test::new();
    let (a, b) = (agent("a"), agent("b"));
    let mut m = t
        .run(&a, "memory.create", note("Tea", "black", None))
        .unwrap();
    let mut change = |more: Value| {
        let mut input = json!({ "id": m["id"], "base_revision": m["revision"] });
        input
            .as_object_mut()
            .unwrap()
            .extend(more.as_object().unwrap().clone());
        let before = m["updated_at"].clone();
        m = t.run(&b, "memory.update", input).unwrap();
        (m["updated_by"].clone(), m["updated_at"] == before)
    };
    assert_eq!(change(json!({ "keywords": "drink" })), (json!("a"), true));
    std::thread::sleep(std::time::Duration::from_millis(5));
    assert_eq!(change(json!({ "body": "green" })), (json!("b"), false));
}

#[test]
fn saving_points_out_likely_duplicates() {
    let m = Test::new();
    let create = |title: &str, summary: &str| {
        m.agent(
            "memory.create",
            json!({ "title": title, "summary": summary, "body": "b" }),
        )
    };
    let first = create("Coffee order", "The user takes a flat white");
    assert!(first.get("similar").is_none());
    create("Holiday plans", "The user is going to Lisbon in May");
    let again = create("Coffee", "The user orders flat whites");
    assert_eq!(again["similar"].as_array().unwrap().len(), 1);
    assert_eq!(again["similar"][0]["id"], first["id"]);
}

/// Looks through every table, including the search index's own storage.
fn anywhere(store: &Store, needle: &str) -> bool {
    let conn = store.conn();
    let tables: Vec<String> = conn
        .prepare("SELECT name FROM sqlite_master WHERE type = 'table'")
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    tables.iter().any(|table| {
        let mut stmt = conn.prepare(&format!("SELECT * FROM {table}")).unwrap();
        let columns = stmt.column_count();
        let mut rows = stmt.query([]).unwrap();
        while let Some(row) = rows.next().unwrap() {
            for i in 0..columns {
                let bytes = match row.get_ref(i).unwrap() {
                    rusqlite::types::ValueRef::Text(b) | rusqlite::types::ValueRef::Blob(b) => b,
                    _ => continue,
                };
                if bytes.windows(needle.len()).any(|w| w == needle.as_bytes()) {
                    return true;
                }
            }
        }
        false
    })
}

#[test]
fn erase_leaves_no_trace_of_any_version() {
    let t = Test::new();
    let store = &t.portable.store;
    let kept = t.add("Kept", "keepsake");
    let m = t.add("Gone", "zanzibar");
    t.agent(
        "memory.update",
        json!({ "id": m["id"], "base_revision": m["revision"], "body": "quixotic" }),
    );
    let material = t.agent("memory.tidy", json!({}))["material"].clone();
    let found = material["memories"].as_array().unwrap().iter();
    let number = found.clone().find(|i| i["body"] == "quixotic").unwrap()["memory"].clone();
    t.agent(
        "memory.tidy_apply",
        json!({ "as_of": material["as_of"], "changes": [],
                "questions": [{ "memories": [number], "question": "Is wombat right?" }] }),
    );
    assert!(anywhere(store, "wombat"));
    // The index stores whole words, so this also proves the check can see them.
    assert!(anywhere(store, "zanzibar") && anywhere(store, "quixot"));

    let id = json!({ "id": m["id"] });
    t.owner("memory.erase", id.clone());
    for trace in ["zanzibar", "quixot", "wombat"] {
        assert!(!anywhere(store, trace), "{trace}");
    }
    for op in ["memory.history", "memory.erase"] {
        let result = t.run(&Caller::owner(), op, id.clone());
        assert!(matches!(result, Err(Error::NotFound(_))));
    }
    assert_eq!(
        t.agent("memory.read", json!({ "id": kept["id"] }))["body"],
        "keepsake"
    );
    let wal = std::fs::metadata(t.dir.path().join("t.db-wal"))
        .unwrap()
        .len();
    assert_eq!(wal, 0);
}

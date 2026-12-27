//! Finding, editing and tidying memories.

use portable_core::{
    Caller, Error, Key, Scope, Store,
    dream::{self, Plan},
    ops,
};
use serde_json::{Value, json};

struct Memory {
    store: Store,
    _dir: tempfile::TempDir,
}

fn agent() -> Caller {
    Caller {
        id: "a".into(),
        name: "Agent".into(),
        scopes: vec![Scope::MemoryRead, Scope::MemoryWrite],
    }
}

impl Memory {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let store = Store::open(&dir.path().join("t.db"), &Key::Raw([7; 32])).unwrap();
        Self { store, _dir: dir }
    }

    fn run(&self, caller: &Caller, op: &str, input: Value) -> Result<Value, Error> {
        ops::find(op).unwrap().run(&self.store, caller, input)
    }

    fn agent(&self, op: &str, input: Value) -> Value {
        self.run(&agent(), op, input).unwrap()
    }

    fn owner(&self, op: &str, input: Value) -> Value {
        self.run(&Caller::owner(), op, input).unwrap()
    }

    fn add(&self, title: &str, body: &str) -> Value {
        self.agent(
            "memory.create",
            json!({ "title": title, "summary": format!("About {title}"), "body": body }),
        )
    }

    fn number(&self, title: &str) -> i64 {
        let material = self.store.gather(1_000_000).unwrap();
        let found = material.memories.iter().find(|m| m.title == title);
        found.expect(title).memory
    }

    /// Applies a plan based on everything so far.
    fn dream(&self, plan: Value) -> dream::Outcome {
        let as_of = self.store.gather(0).unwrap().as_of;
        self.apply(&as_of, plan)
    }

    fn apply(&self, as_of: &str, plan: Value) -> dream::Outcome {
        let plan: Plan = serde_json::from_value(plan).unwrap();
        self.store.apply(&agent(), "Test", as_of, plan).unwrap()
    }

    fn titles(&self) -> Vec<String> {
        let list = self.agent("memory.list", json!({}));
        let mut titles: Vec<String> = list["memories"]
            .as_array()
            .unwrap()
            .iter()
            .map(|m| m["title"].as_str().unwrap().into())
            .collect();
        titles.sort();
        titles
    }
}

fn change(action: &str, memories: &[i64], more: Value) -> Value {
    let mut change = json!({ "action": action, "memories": memories, "because": "Tidier." });
    for (k, v) in more.as_object().unwrap() {
        change[k] = v.clone();
    }
    json!({ "changes": [change] })
}

#[test]
fn a_busy_project_does_not_crowd_out_the_rest() {
    let m = Memory::new();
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
    let m = Memory::new();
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
    let m = Memory::new();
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
    let m = Memory::new();
    let first = m.add("Plan", "Ship on Friday.\n\nTell Friday's team.");
    let edit = |of: &Value, with: Value| {
        let mut input = json!({ "id": of["id"], "base_revision": of["revision"] });
        for (k, v) in with.as_object().unwrap() {
            input[k] = v.clone();
        }
        m.run(&agent(), "memory.update", input)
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
fn saving_points_out_likely_duplicates() {
    let m = Memory::new();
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

#[test]
fn dreaming_merges_and_can_be_undone() {
    let m = Memory::new();
    let old = m.add("Coffee", "Flat white, 2 shots.");
    m.add("Coffee order", "Oat milk, no sugar.");
    let (a, b) = (m.number("Coffee"), m.number("Coffee order"));
    let body = "Flat white, 2 shots, oat milk, no sugar.";
    let done = m.dream(change("merge", &[a, b], json!({ "body": body })));
    assert_eq!((done.merged, done.refused.len()), (1, 0));
    assert_eq!(m.titles(), ["Coffee"]);
    assert_eq!(
        m.agent("memory.read", json!({ "id": old["id"] }))["body"],
        body
    );
    assert_eq!(m.store.dream_state().unwrap().changed, 0);

    let item = m.owner("dream.list", json!({}))["dreams"][0]["items"][0].clone();
    assert_eq!(
        (&item["kind"], &item["text"]),
        (&json!("merge"), &json!("Tidier."))
    );
    assert_eq!(item["memories"][1]["deleted"], true);
    m.owner("dream.undo", json!({ "item": item["number"] }));
    assert_eq!(m.titles(), ["Coffee", "Coffee order"]);
    let again = m.run(
        &Caller::owner(),
        "dream.undo",
        json!({ "item": item["number"] }),
    );
    assert!(again.is_err());
    // It learns from that, and the user's choice stands.
    assert_eq!(m.store.gather(10_000).unwrap().undone.len(), 1);
    let both = m.dream(change("remove", &[b], json!({})));
    assert_eq!(both.refused.len(), 1);
}

#[test]
fn dreaming_never_overwrites_a_newer_change() {
    let m = Memory::new();
    let a = m.add("Editor", "Uses vim");
    let number = m.number("Editor");
    let as_of = m.store.gather(0).unwrap().as_of;
    let newer = m.agent(
        "memory.update",
        json!({ "id": a["id"], "base_revision": a["revision"], "body": "Uses helix" }),
    );
    let done = m.apply(
        &as_of,
        change("rewrite", &[number], json!({ "body": "Uses vim daily" })),
    );
    assert_eq!((done.rewritten, done.refused.len()), (0, 1));

    // Nor does undoing.
    let done = m.dream(change(
        "rewrite",
        &[number],
        json!({ "title": "Text editor" }),
    ));
    assert_eq!(done.rewritten, 1);
    let current = m.agent("memory.read", json!({ "id": a["id"] }));
    m.agent(
        "memory.update",
        json!({ "id": a["id"], "base_revision": current["revision"], "body": "Uses zed" }),
    );
    let item = &m.owner("dream.list", json!({}))["dreams"][0]["items"][0]["number"];
    assert!(
        m.run(&Caller::owner(), "dream.undo", json!({ "item": item }))
            .is_err()
    );
    assert_ne!(newer["revision"], current["revision"]);
}

#[test]
fn dreaming_refuses_to_lose_details() {
    let m = Memory::new();
    m.add("Server", "Runs on port 8443 at ops@example.com");
    m.add("Long", &"A long and thoughtful explanation. ".repeat(20));
    let (server, long) = (m.number("Server"), m.number("Long"));
    for (number, body) in [
        (server, "Runs on a port at ops@example.com"),
        (long, "Short."),
    ] {
        let done = m.dream(change("rewrite", &[number], json!({ "body": body })));
        assert_eq!((done.rewritten, done.refused.len()), (0, 1), "{body}");
    }
    let done = m.dream(json!({ "changes": (0..5).map(|n| {
        m.add(&format!("Chore {n}"), "Done");
        change("remove", &[m.number(&format!("Chore {n}"))], json!({}))["changes"][0].clone()
    }).collect::<Vec<_>>() }));
    assert_eq!((done.removed, done.refused.len()), (3, 2));
    for nonsense in [
        json!([]),
        json!([999]),
        json!([server, server]),
        json!([server]),
    ] {
        let plan =
            json!({ "changes": [{ "action": "merge", "memories": nonsense, "because": "" }] });
        assert_eq!(m.dream(plan).refused.len(), 1);
    }
}

#[test]
fn the_users_own_memories_keep_their_words() {
    let m = Memory::new();
    let note = |title: &str, body: &str| json!({ "title": title, "summary": "s", "body": body });
    m.owner("memory.create", note("Mine", "Tea at 4pm, always."));
    let mut pinned = note("Pinned", "Rule");
    pinned["pinned"] = json!(true);
    m.agent("memory.create", pinned);
    m.add("Tea", "Tea at 4pm.");
    let (mine, pin, tea) = (m.number("Mine"), m.number("Pinned"), m.number("Tea"));
    for n in [mine, pin] {
        assert_eq!(m.dream(change("remove", &[n], json!({}))).removed, 0);
        let done = m.dream(change("rewrite", &[n], json!({ "body": "Tea at 4pm, hm" })));
        assert_eq!(done.rewritten, 0);
    }
    // Keywords change none of them, and don't make them any less the user's.
    let done = m.dream(change(
        "rewrite",
        &[mine],
        json!({ "keywords": "drink", "title": "No" }),
    ));
    assert_eq!(done.rewritten, 1);
    let kinds = m.owner("dream.list", json!({ "limit": 1 }));
    assert_eq!(kinds["dreams"][0]["items"][0]["kind"], "keywords");
    let done = m.dream(change("merge", &[tea, mine], json!({ "body": "Tea" })));
    assert_eq!(done.merged, 1, "{:?}", done.refused);
    assert_eq!(m.titles(), ["Mine", "Pinned"]);
    let hits = m.agent("memory.search", json!({ "query": "drink" }));
    let id = &hits["results"][0]["id"];
    assert_eq!(
        m.agent("memory.read", json!({ "id": id }))["body"],
        "Tea at 4pm, always."
    );
}

#[test]
fn questions_are_asked_once_and_answers_acted_on() {
    let m = Memory::new();
    m.owner(
        "memory.create",
        json!({ "title": "Old flat", "summary": "s", "body": "Lives at 12 Elm Row" }),
    );
    m.add("New flat", "Lives at 9 Oak Street");
    let about = [m.number("Old flat"), m.number("New flat")];
    let ask = json!({ "changes": [], "questions": [{ "memories": about, "question": "Which address is right?" }] });
    assert_eq!(m.dream(ask).questions, 1);
    let item = m.owner("dream.list", json!({}))["dreams"][0]["items"][0].clone();
    assert_eq!(item["open"], true);
    assert_eq!(m.store.gather(10_000).unwrap().already_asked.len(), 1);

    m.owner(
        "dream.answer",
        json!({ "item": item["number"], "answer": "Oak Street" }),
    );
    assert_eq!(m.store.dream_state().unwrap().answered, 1);
    assert_eq!(m.store.gather(10_000).unwrap().answers[0].memories, about);
    // Their answer is reason enough to change even what they wrote.
    let done = m.dream(change("remove", &[about[0]], json!({})));
    assert_eq!(done.removed, 1, "{:?}", done.refused);
    assert_eq!(m.store.dream_state().unwrap().answered, 0);
}

#[test]
fn what_changed_is_considered_first() {
    let m = Memory::new();
    for n in 0..20 {
        m.add(&format!("Note {n}"), &"x".repeat(1_000));
    }
    m.dream(json!({ "changes": [] }));
    m.add("Fresh", "New");
    let material = m.store.gather(5_000).unwrap();
    assert_eq!(material.memories[0].title, "Fresh");
    assert_eq!(material.memories.len() + material.left_out, 21);
    assert!(material.left_out > 10);
}

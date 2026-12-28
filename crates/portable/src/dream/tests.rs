use super::plan::{Outcome, Plan};
use crate::{
    access::Caller,
    operation::testing::{Test, agent},
};
use serde_json::{Value, json};

impl Test {
    fn number(&self, title: &str) -> i64 {
        let material = self.portable.store.gather(1_000_000).unwrap();
        let found = material.memories.iter().find(|m| m.title == title);
        found.expect(title).memory
    }

    fn as_of(&self) -> String {
        self.portable.store.gather(0).unwrap().as_of
    }

    /// Applies a plan based on everything so far.
    fn dream(&self, plan: Value) -> Outcome {
        self.apply(&self.as_of(), plan)
    }

    fn apply(&self, as_of: &str, plan: Value) -> Outcome {
        let plan: Plan = serde_json::from_value(plan).unwrap();
        self.portable
            .store
            .apply(&agent("Agent"), "Test", as_of, plan)
            .unwrap()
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
fn dreaming_merges_and_can_be_undone() {
    let m = Test::new();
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
    assert_eq!(m.portable.store.dream_state().unwrap().changed, 0);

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
    assert_eq!(m.portable.store.gather(10_000).unwrap().undone.len(), 1);
    let both = m.dream(change("remove", &[b], json!({})));
    assert_eq!(both.refused.len(), 1);
}

#[test]
fn dreaming_never_overwrites_a_newer_change() {
    let m = Test::new();
    let a = m.add("Editor", "Uses vim");
    let number = m.number("Editor");
    let as_of = m.portable.store.gather(0).unwrap().as_of;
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
    let m = Test::new();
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
    let m = Test::new();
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
    let m = Test::new();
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
    assert_eq!(
        m.portable.store.gather(10_000).unwrap().already_asked.len(),
        1
    );

    m.owner(
        "dream.answer",
        json!({ "item": item["number"], "answer": "Oak Street" }),
    );
    assert_eq!(m.portable.store.dream_state().unwrap().answered, 1);
    assert_eq!(
        m.portable.store.gather(10_000).unwrap().answers[0].memories,
        about
    );
    // Their answer is reason enough to change even what they wrote.
    let done = m.dream(change("remove", &[about[0]], json!({})));
    assert_eq!(done.removed, 1, "{:?}", done.refused);
    assert_eq!(m.portable.store.dream_state().unwrap().answered, 0);
}

#[test]
fn what_changed_is_considered_first() {
    let m = Test::new();
    for n in 0..20 {
        m.add(&format!("Note {n}"), &"x".repeat(1_000));
    }
    m.dream(json!({ "changes": [] }));
    m.add("Fresh", "New");
    let material = m.portable.store.gather(5_000).unwrap();
    assert_eq!(material.memories[0].title, "Fresh");
    assert_eq!(material.memories.len() + material.left_out, 21);
    assert!(material.left_out > 10);
}

#[test]
fn an_answer_given_meanwhile_is_kept_for_next_time() {
    let m = Test::new();
    m.owner(
        "memory.create",
        json!({ "title": "Flat", "summary": "s", "body": "Lives at 12 Elm Row" }),
    );
    let flat = m.number("Flat");
    let ask =
        json!({ "changes": [], "questions": [{ "memories": [flat, flat], "question": "Still?" }] });
    assert_eq!(m.dream(ask).questions, 1);
    let item = m.owner("dream.list", json!({}))["dreams"][0]["items"][0]["number"].clone();
    let as_of = m.as_of();
    m.owner("dream.answer", json!({ "item": item, "answer": "No" }));
    // This AI never saw the answer, so it doesn't count as leave to change anything.
    let done = m.apply(&as_of, change("remove", &[flat], json!({})));
    assert_eq!((done.removed, done.refused.len()), (0, 1));
    assert_eq!(m.portable.store.dream_state().unwrap().answered, 1);
    assert_eq!(m.dream(change("remove", &[flat], json!({}))).removed, 1);
}

#[test]
fn a_plan_from_the_future_is_refused() {
    let m = Test::new();
    m.add("Tea", "Oolong");
    for as_of in ["ffffffff-ffff-ffff-ffff-ffffffffffff", "z", ""] {
        let plan = json!({ "as_of": as_of, "changes": [] });
        let result = m.run(&agent("Agent"), "memory.tidy_apply", plan);
        assert!(result.is_err(), "{as_of}");
    }
    assert_eq!(m.portable.store.dream_state().unwrap().changed, 1);
}

#[test]
fn erasing_a_duplicate_leaves_the_users_memory_theirs() {
    let m = Test::new();
    m.owner(
        "memory.create",
        json!({ "title": "Mine", "summary": "s", "body": "Tea at 4pm" }),
    );
    let copy = m.add("Copy", "Tea at 4pm");
    let mine = m.number("Mine");
    let merge = change(
        "merge",
        &[mine, m.number("Copy")],
        json!({ "keywords": "drink" }),
    );
    assert_eq!(m.dream(merge).merged, 1);
    m.owner("memory.erase", json!({ "id": copy["id"] }));
    assert_eq!(m.dream(change("remove", &[mine], json!({}))).removed, 0);
}

#[test]
fn the_record_shows_what_was_replaced() {
    let m = Test::new();
    m.add("Coffee", "Flat white");
    m.add("Coffee order", "Oat milk");
    let both = [m.number("Coffee"), m.number("Coffee order")];
    m.dream(change(
        "merge",
        &both,
        json!({ "title": "Coffee, exactly", "body": "Flat white, oat milk" }),
    ));
    let item = m.owner("dream.list", json!({}))["dreams"][0]["items"][0].clone();
    let [kept, gone] = [&item["memories"][0], &item["memories"][1]];
    assert_eq!(kept["before"]["title"], "Coffee");
    assert_eq!(kept["after"]["body"], "Flat white, oat milk");
    assert_eq!(
        (&gone["before"]["body"], &gone["after"]),
        (&json!("Oat milk"), &Value::Null)
    );
}

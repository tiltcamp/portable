use super::{State, identity, link, log, round};
use crate::operation::testing::{Test, wait};
use iroh::address_lookup::memory::MemoryLookup;
use serde_json::{Value, json};
use std::sync::Arc;

fn id(t: &Test) -> String {
    let key = identity(&t.portable.store).unwrap();
    key.public().to_string()
}

/// Computers that know of each other.
fn computers<const N: usize>() -> [Test; N] {
    let all = std::array::from_fn(|_| Test::new());
    for a in &all {
        for b in &all {
            let (me, other) = (id(a), id(b));
            let store = &a.portable.store;
            store
                .write(|tx| log::add_computer(tx, &me, &other, "Other"))
                .unwrap();
        }
    }
    all
}

/// Computers that can really connect, but only within this one.
fn nearby<const N: usize>() -> [Test; N] {
    let nearby = MemoryLookup::new();
    std::array::from_fn(|n| {
        let mut t = Test::new();
        t.portable.sync = Arc::new(State {
            name: format!("Computer {n}"),
            nearby: Some(nearby.clone()),
            ..State::default()
        });
        t
    })
}

fn go(t: &Test) -> bool {
    wait(round(&t.portable)).unwrap()
}

async fn meet(a: &Test, b: &Test) {
    let (left, right) = tokio::io::duplex(1000);
    let ((a_from, a_to), (b_from, b_to)) = (tokio::io::split(left), tokio::io::split(right));
    let (x, y) = (id(a), id(b));
    futures::try_join!(
        link::exchange(&a.portable.store, &x, "A", &y, a_to, a_from),
        link::exchange(&b.portable.store, &y, "B", &x, b_to, b_from),
    )
    .unwrap();
}

fn sync(a: &Test, b: &Test) {
    let runtime = tokio::runtime::Runtime::new().unwrap();
    runtime.block_on(meet(a, b));
}

fn read(t: &Test, id: &Value) -> Value {
    t.agent("memory.read", json!({ "id": id }))
}

fn edit(t: &Test, id: &Value, change: Value) {
    let mut input = json!({ "id": id, "base_revision": read(t, id)["revision"] });
    for (k, v) in change.as_object().unwrap() {
        input[k] = v.clone();
    }
    t.agent("memory.update", input);
}

fn changed(t: &Test) -> i64 {
    t.portable.store.dream_state().unwrap().changed
}

#[test]
fn computers_end_up_with_the_same() {
    let [a, b] = computers();
    let tea = a.add("Tea", "Oolong");
    b.add("Cake", "Lemon");
    sync(&a, &b);
    assert_eq!(read(&b, &tea["id"]), read(&a, &tea["id"]));
    edit(&b, &tea["id"], json!({ "body": "Sencha" }));
    sync(&a, &b);
    assert_eq!(read(&a, &tea["id"])["body"], "Sencha");
    let found = a.agent("memory.search", json!({ "query": "sencha" }));
    assert_eq!(found["results"][0]["title"], "Tea");
    let history = a.owner("memory.history", json!({ "id": tea["id"] }));
    assert_eq!(history["revisions"].as_array().unwrap().len(), 2);
    // Nothing is left to say, so they don't go on telling each other.
    sync(&a, &b);
    let logged = a.portable.store.logged().unwrap();
    sync(&a, &b);
    assert_eq!(a.portable.store.logged().unwrap(), logged);
}

#[test]
fn changes_made_at_once_are_settled_the_same_way_everywhere() {
    let [a, b, c] = computers();
    let tea = &a.add("Tea", "Oolong")["id"];
    sync(&a, &b);
    sync(&a, &c);
    edit(&a, tea, json!({ "body": "Oolong, hot" }));
    edit(&b, tea, json!({ "body": "Oolong, iced" }));
    edit(&c, tea, json!({ "pinned": true }));
    // In a different order for each.
    for (x, y) in [(&b, &c), (&a, &c), (&a, &b), (&b, &c)] {
        sync(x, y);
    }
    for t in [&a, &b, &c] {
        // The later words, not the pin that came after them.
        assert_eq!(read(t, tea)["body"], "Oolong, iced");
        assert_eq!(read(t, tea), read(&a, tea));
        let history = t.owner("memory.history", json!({ "id": tea }));
        assert_eq!(history["revisions"][0]["body"], "Oolong, iced");
        assert_eq!(history["revisions"].as_array().unwrap().len(), 4);
        // Dreaming gets to see both.
        let material = t.portable.store.gather(10_000).unwrap();
        let elsewhere = &material.memories[0].elsewhere;
        assert!(elsewhere.iter().any(|e| e.contains("Oolong, hot")));
    }
    // A later change ends it, including by deleting.
    let revision = read(&a, tea)["revision"].clone();
    a.agent(
        "memory.delete",
        json!({ "id": tea, "base_revision": revision }),
    );
    sync(&a, &b);
    let list = b.agent("memory.list", json!({}));
    assert_eq!(list["memories"], json!([]));
}

#[test]
fn a_change_beats_a_deletion_but_not_an_erasure() {
    let [a, b] = computers();
    let tea = a.add("Tea", "Oolong");
    let cake = a.add("Cake", "Lemon");
    sync(&a, &b);
    edit(&b, &tea["id"], json!({ "body": "Sencha" }));
    edit(&b, &cake["id"], json!({ "body": "Carrot" }));
    a.agent(
        "memory.delete",
        json!({ "id": tea["id"], "base_revision": tea["revision"] }),
    );
    a.owner("memory.erase", json!({ "id": cake["id"] }));
    sync(&a, &b);
    for t in [&a, &b] {
        assert_eq!(read(t, &tea["id"])["body"], "Sencha");
        let list = t.agent("memory.list", json!({}));
        assert_eq!(list["memories"].as_array().unwrap().len(), 1);
        let gone = t.agent("memory.search", json!({ "query": "carrot" }));
        assert_eq!(gone["results"], json!([]));
    }
}

#[test]
fn only_one_dreams_about_a_change() {
    let [a, b] = computers();
    // Written before the dream, but only heard of after it.
    let late = b.add("Late", "Written offline");
    a.add("Tea", "Oolong");
    let as_of = a.portable.store.gather(1000).unwrap().as_of;
    let plan = json!({ "as_of": as_of, "changes": [] });
    a.agent("memory.tidy_apply", plan);
    assert_eq!(changed(&a), 0);
    sync(&a, &b);
    assert_eq!((changed(&a), changed(&b)), (1, 1));
    let as_of = a.portable.store.gather(1000).unwrap().as_of;
    let number = a.portable.store.gather(1000).unwrap().memories;
    let number = number.iter().find(|m| m.title == "Late").unwrap().memory;
    let change =
        json!({ "action": "rewrite", "memories": [number], "keywords": "x", "because": "y" });
    let done = a.agent(
        "memory.tidy_apply",
        json!({ "as_of": as_of, "changes": [change] }),
    );
    assert_eq!(done["rewritten"], 1, "{done}");
    sync(&a, &b);
    assert_eq!((changed(&a), changed(&b)), (0, 0));
    assert_eq!(read(&b, &late["id"])["keywords"], "x");
}

#[test]
fn what_another_computer_sends_is_checked() {
    let [a, b] = computers();
    b.add("Tea", "Oolong");
    let batch = b.portable.store.log_after(0).unwrap().unwrap();
    let good = serde_json::to_value(&batch).unwrap();
    let entries = good["entries"].as_array().unwrap();
    let at = entries.iter().position(|e| e.get("revision").is_some());
    let at = at.unwrap();
    for (field, wrong) in [
        ("id", json!("x")),
        ("memory", json!("'; DROP TABLE memories")),
        ("title", json!("")),
        ("body", json!("x".repeat(100_000))),
        ("created_at", json!("tomorrow")),
        ("parent", json!("01890000-0000-7000-8000-000000000000")),
    ] {
        let mut bad = good.clone();
        bad["entries"][at]["revision"][field] = wrong;
        let bad = serde_json::from_value(bad).unwrap();
        let store = &a.portable.store;
        assert!(store.take(&id(&a), &id(&b), bad).is_err(), "{field}");
        // Nothing of it was kept, and it will be asked for again.
        assert_eq!(store.seen(&id(&b)).unwrap(), 0);
    }
}

fn tools(t: &Test) -> Value {
    t.owner("tool.list", json!({}))["servers"].clone()
}

/// A stand-in for a tool server on the web, already added.
fn shared(uid: &str, url: &str) -> Value {
    json!({ "tool": {
        "uid": uid,
        "setup": { "name": "Weather", "url": url, "headers": { "X-Key": "k" }, "on": true,
                   "off": [], "own": null },
        "setup_version": [1, "a"], "pass": null, "pass_version": [0, ""],
    } })
}

fn tell(t: &Test, from: &Test, entry: Value) {
    let batch = serde_json::from_value(json!({ "entries": [entry], "upto": 1 })).unwrap();
    let store = &t.portable.store;
    store.take(&id(t), &id(from), batch).unwrap();
}

#[test]
fn tool_servers_are_shared_and_removed_everywhere() {
    let [a, b] = computers();
    let (first, second) = (
        "01890000-0000-7000-8000-000000000001",
        "01890000-0000-7000-8000-000000000002",
    );
    // The same one, added on each before they met.
    tell(&a, &b, shared(second, "https://example.com/mcp"));
    tell(&b, &a, shared(first, "https://example.com/mcp"));
    tell(
        &a,
        &b,
        shared(
            "01890000-0000-7000-8000-000000000003",
            "https://example.org/mcp",
        ),
    );
    sync(&a, &b);
    sync(&a, &b);
    assert_eq!(tools(&a).as_array().unwrap().len(), 2);
    assert_eq!(tools(&b).as_array().unwrap().len(), 2);

    a.owner("tool.switch", json!({ "server": "weather", "on": false }));
    sync(&a, &b);
    let off = |t: &Test| {
        let all = tools(t);
        let all = all.as_array().unwrap();
        all.iter().filter(|s| s["on"] == false).count()
    };
    assert_eq!((off(&a), off(&b)), (1, 1));
    for server in tools(&b).as_array().unwrap() {
        b.owner("tool.remove", json!({ "server": server["id"] }));
    }
    sync(&a, &b);
    assert_eq!((tools(&a), tools(&b)), (json!([]), json!([])));
    // Not even by one that missed it.
    tell(&a, &b, shared(first, "https://example.com/mcp"));
    assert_eq!(tools(&a), json!([]));
}

#[test]
fn another_computer_cannot_choose_what_runs_here() {
    let [a, b] = computers();
    for url in ["/bin/sh", "file:///bin/sh", "sh -c id", ""] {
        let entry = shared("01890000-0000-7000-8000-000000000001", url);
        let batch = json!({ "entries": [entry], "upto": 1 });
        let batch = serde_json::from_value(batch).unwrap();
        let taken = a.portable.store.take(&id(&a), &id(&b), batch);
        assert!(taken.is_err(), "{url}");
    }
    assert_eq!(tools(&a), json!([]));
}

/// Stops the program when a test ends, however it ends.
struct Stopped(std::process::Child);

impl Drop for Stopped {
    fn drop(&mut self) {
        let _ = self.0.kill();
        let _ = self.0.wait();
    }
}

/// The server in this one takes each pass only once to renew it, as many do.
#[test]
fn a_sign_in_works_on_every_computer() {
    #[allow(deprecated, reason = "the same as the server")]
    let ring = rustls::crypto::ring::default_provider();
    let _ = ring.install_default();
    let script = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/../../scripts/sample-tools.mjs"
    );
    let sample = std::process::Command::new("node")
        .args([script, "--web", "0"])
        .stdout(std::process::Stdio::piped())
        .spawn()
        .expect("node, from mise");
    let mut sample = Stopped(sample);
    let mut url = String::new();
    let mut said = std::io::BufReader::new(sample.0.stdout.take().unwrap());
    std::io::BufRead::read_line(&mut said, &mut url).unwrap();
    let url = url.trim();
    let get = |url: &str| {
        let mut answer = ureq::get(url).call().unwrap();
        answer.body_mut().read_to_string().unwrap()
    };

    let [a, b] = nearby();
    let code = a.owner("sync.invite", json!({}))["invite"]["code"].clone();
    b.owner("sync.join", json!({ "code": code }));
    let level = || {
        go(&a);
        assert!(go(&b));
    };
    level();
    let added = a.owner("tool.add", json!({ "what": url, "name": "Weather" }));
    let page = get(added["sign_in_url"].as_str().unwrap());
    let back = page.split("href=\"").nth(1).unwrap();
    let back = back.split('"').next().unwrap().replace("&amp;", "&");
    let query = back.split_once('?').unwrap().1;
    assert!(wait(crate::tools::finish_sign_in(&a.portable, query)));
    level();
    wait(crate::tools::catch_up(&b.portable)).unwrap();
    assert_eq!(tools(&b)[0]["tools"].as_array().unwrap().len(), 3);

    let forecast = async |t: &Test| {
        let request = json!({ "name": "weather__forecast", "arguments": { "place": "Leith" } });
        let request = serde_json::from_value(request).unwrap();
        let owner = crate::operation::testing::agent("Agent");
        let result = crate::tools::call(&t.portable, &owner, request).await;
        let result = json!(result.unwrap());
        assert!(result.to_string().contains("light rain"), "{result}");
    };
    // One after the other, and then both at once.
    for t in [&a, &b, &a] {
        get(&url.replace("/mcp", "/expire"));
        wait(forecast(t));
    }
    for _ in 0..3 {
        get(&url.replace("/mcp", "/expire"));
        wait(async { futures::join!(forecast(&a), forecast(&b)) });
    }
}

#[test]
fn computers_join_with_a_code_and_can_be_removed() {
    let [a, b, c] = nearby();
    let names = |t: &Test| -> Vec<String> {
        let computers = t.portable.store.computers().unwrap();
        let mut names: Vec<_> = computers.into_iter().map(|c| c.name).collect();
        names.sort();
        names
    };
    a.add("Tea", "Oolong");
    b.add("Cake", "Lemon");

    for joining in [&b, &c] {
        let code = a.owner("sync.invite", json!({}))["invite"]["code"].clone();
        joining.owner("sync.join", json!({ "code": code }));
        assert_eq!(joining.portable.store.computers().unwrap().len(), 1);
        // The server would do this as soon as someone joined. It also starts listening.
        go(&a);
        assert!(go(joining));
    }
    assert!(go(&b));
    assert_eq!(names(&a), ["Computer 1", "Computer 2"]);
    // It heard of the third from the first.
    assert_eq!(names(&b), ["Computer 0", "Computer 2"]);
    let list = c.agent("memory.list", json!({}));
    assert_eq!(list["memories"].as_array().unwrap().len(), 2);

    // A code works once.
    assert_eq!(a.owner("sync.status", json!({}))["invite"], Value::Null);

    a.owner("sync.remove", json!({ "computer": id(&c) }));
    assert!(go(&b));
    assert_eq!(names(&b), ["Computer 0"]);
    let before = id(&c);
    a.add("Secret", "Not for the third");
    go(&c);
    assert_eq!(names(&c), Vec::<String>::new());
    assert_eq!(c.owner("sync.status", json!({}))["removed"], true);
    assert_ne!(id(&c), before);
    let list = c.agent("memory.list", json!({}));
    assert_eq!(list["memories"].as_array().unwrap().len(), 2);

    b.owner("sync.leave", json!({}));
    assert_eq!((names(&a), names(&b)), (vec![], vec![]));
}

use super::{State, identity, link, log, round};
use crate::operation::testing::{Sample, Test, get, wait};
use iroh::{RelayUrl, Watcher, address_lookup::memory::MemoryLookup};
use iroh_relay::server::{
    CertConfig, ClientRateLimit, RelayConfig, RelayUrls, Server, ServerConfig, TlsConfig, testing,
};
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
        link::exchange(&a.portable.store, &x, "A", &y, a_to, a_from, None),
        link::exchange(&b.portable.store, &y, "B", &x, b_to, b_from, None),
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

async fn forecast(t: &Test) -> String {
    let request = json!({ "name": "weather__forecast", "arguments": { "place": "Leith" } });
    let request = serde_json::from_value(request).unwrap();
    let owner = crate::operation::testing::agent("Agent");
    let result = crate::tools::call(&t.portable, &owner, request).await;
    json!(result.unwrap()).to_string()
}

fn works(t: &Test) {
    let said = wait(forecast(t));
    assert!(said.contains("light rain"), "{said}");
}

/// Two computers, signed in to a server that takes each pass only once to
/// renew it, as many do.
fn signed_in(sample: &Sample) -> [Test; 2] {
    sign_in(sample, nearby())
}

fn sign_in(sample: &Sample, [a, b]: [Test; 2]) -> [Test; 2] {
    let url = &*sample.url;
    let code = a.owner("sync.invite", json!({}))["invite"]["code"].clone();
    b.owner("sync.join", json!({ "code": code }));
    let level = || {
        go(&a);
        assert!(go(&b));
    };
    level();
    let added = a.owner("tool.add", json!({ "what": url, "name": "Weather" }));
    let query = &sample.allow(added["sign_in_url"].as_str().unwrap());
    assert!(wait(crate::tools::finish_sign_in(&a.portable, query)));
    level();
    wait(crate::tools::catch_up(&b.portable)).unwrap();
    assert_eq!(tools(&b)[0]["tools"].as_array().unwrap().len(), 3);
    [a, b]
}

fn expire(sample: &Sample) {
    get(&sample.url.replace("/mcp", "/expire"));
}

#[test]
fn a_sign_in_works_on_every_computer() {
    let sample = Sample::start(&[]);
    let [a, b] = signed_in(&sample);
    // One after the other, and then both at once.
    for t in [&a, &b, &a] {
        expire(&sample);
        works(t);
    }
    for _ in 0..3 {
        expire(&sample);
        let both = wait(async { futures::join!(forecast(&a), forecast(&b)) });
        assert!(both.0.contains("light rain"), "{}", both.0);
        assert!(both.1.contains("light rain"), "{}", both.1);
    }
}

#[test]
fn sign_ins_do_not_wait_for_a_long_sync() {
    let sample = Sample::start(&[]);
    let [a, b] = signed_in(&sample);
    for t in [&a, &b] {
        let stuck = &t.portable.sync.stuck;
        stuck.store(true, std::sync::atomic::Ordering::Relaxed);
    }
    for t in [&a, &b, &b, &a, &b] {
        expire(&sample);
        works(t);
    }
}

#[test]
fn a_sign_in_is_not_renewed_while_another_computer_might_be_doing_it() {
    let sample = Sample::start(&[]);
    let [a, b] = signed_in(&sample);
    // Whichever of them gives out the turns.
    for (gone, here) in [(&a, &b), (&b, &a)] {
        wait(link::close(&gone.portable));
        expire(&sample);
        let said = wait(forecast(here));
        assert!(said.contains("Try again in a minute"), "{said}");
        assert_ne!(tools(here)[0]["signed_out"], true);
        // Once it has been gone for long enough, it must be off.
        let long_ago = std::time::Instant::now().checked_sub(super::SURELY_OFF * 2);
        let missing = &here.portable.sync;
        missing.missing().insert(id(gone), long_ago.unwrap());
        works(here);
        // It comes back with an old one, and gets the new one in time.
        expire(&sample);
        works(gone);
        works(here);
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

#[test]
fn a_computer_that_is_removed_lets_go_of_sign_ins() {
    let sample = Sample::start(&[]);
    let [a, b] = signed_in(&sample);
    a.owner("sync.remove", json!({ "computer": id(&b) }));
    go(&b);
    assert_eq!(tools(&b)[0]["signed_out"], true);
    assert!(!wait(forecast(&b)).contains("light rain"));
    // The one that stays goes on as before, and shares it again.
    expire(&sample);
    works(&a);
    let code = a.owner("sync.invite", json!({}))["invite"]["code"].clone();
    b.owner("sync.join", json!({ "code": code }));
    go(&a);
    assert!(go(&b));
    works(&a);
    works(&b);
    // Leaving is the same.
    b.owner("sync.leave", json!({}));
    assert_eq!(tools(&b)[0]["signed_out"], true);
    works(&a);
}

/// One like ours, which lets each computer send this much a second.
fn relay(limit: u32) -> (Server, RelayUrl) {
    relay_at("127.0.0.1:0", limit)
}

fn relay_at(address: &str, limit: u32) -> (Server, RelayUrl) {
    let (_, server_config) = testing::self_signed_tls_certs_and_config();
    let listener = std::net::TcpListener::bind(address).unwrap();
    let url = format!("https://{}", listener.local_addr().unwrap());
    let url: RelayUrl = url.parse().unwrap();
    let certificate = CertConfig::Manual { server_config };
    let mut relay = RelayConfig::new(([127, 0, 0, 1], 0));
    relay.tls = Some(TlsConfig::from_https_listener(listener, certificate).unwrap());
    relay.relay_urls = Some(RelayUrls::new([url.clone()]).unwrap());
    let mut most = ClientRateLimit::new(limit.try_into().unwrap());
    most.max_burst_bytes = limit.try_into().ok();
    relay.limits.client_rx = Some(most);
    let mut config = ServerConfig::default();
    config.relay = Some(relay);
    (wait(Server::spawn(config)).unwrap(), url)
}

/// Computers that can only reach each other through relays.
fn apart(relays: &[RelayUrl]) -> [Test; 2] {
    std::array::from_fn(|n| {
        let mut t = Test::new();
        t.portable.sync = Arc::new(State {
            name: format!("Computer {n}"),
            relays: relays.to_vec(),
            ..State::default()
        });
        t
    })
}

#[test]
fn a_long_sync_through_a_relay_leaves_room_for_sign_ins() {
    let (_relay, url) = relay(128 * 1024);
    let sample = Sample::start(&[]);
    let [a, b] = sign_in(&sample, apart(&[url]));
    for n in 0..10 {
        a.add(&format!("Long {n}"), &"words ".repeat(10_000));
    }
    std::thread::scope(|scope| {
        let syncing = scope.spawn(|| go(&a));
        let (mut during, mut slowest) = (0, std::time::Duration::ZERO);
        while !syncing.is_finished() {
            for t in [&b, &a] {
                expire(&sample);
                let began = std::time::Instant::now();
                works(t);
                slowest = slowest.max(began.elapsed());
            }
            during += 1;
            std::thread::sleep(std::time::Duration::from_millis(300));
        }
        assert!(syncing.join().unwrap());
        // Half a second here. Without a pace it is over two, or fails.
        assert!(during > 3 && slowest.as_secs() < 3, "{during}, {slowest:?}");
    });
    let list = b.agent("memory.list", json!({}));
    assert_eq!(list["memories"].as_array().unwrap().len(), 10);
}

#[test]
fn computers_move_to_another_relay_when_theirs_goes_away() {
    let (relays, urls): (Vec<_>, Vec<_>) = (0..2).map(|_| relay(1 << 20)).unzip();
    let sample = Sample::start(&[]);
    let [a, b] = sign_in(&sample, apart(&urls));
    // It may be starting afresh, so ask again each time.
    let home = |t: &Test| {
        let began = std::time::Instant::now();
        loop {
            let endpoint = wait(t.portable.sync.endpoint.lock()).clone().unwrap();
            let relays = endpoint.home_relay_status().get();
            if let Some(relay) = relays.iter().find(|r| r.is_connected()) {
                return relay.url().clone();
            }
            assert!(began.elapsed().as_secs() < 15);
            std::thread::sleep(std::time::Duration::from_millis(100));
        }
    };
    let gone = home(&a);
    for (relay, url) in relays.into_iter().zip(&urls) {
        match *url == gone {
            true => wait(relay.shutdown()).unwrap(),
            false => std::mem::forget(relay),
        }
    }
    let began = std::time::Instant::now();
    while !go(&b) {
        assert!(began.elapsed().as_secs() < 15);
    }
    assert_ne!(home(&a), gone);
    expire(&sample);
    works(&a);
    works(&b);
}

#[test]
fn a_computer_that_was_offline_looks_for_what_it_missed() {
    let (first, url) = relay(1 << 20);
    let [a, b] = apart(std::slice::from_ref(&url));
    let code = a.owner("sync.invite", json!({}))["invite"]["code"].clone();
    b.owner("sync.join", json!({ "code": code }));
    go(&a);
    assert!(go(&b));
    let woken = |t: &Test, within| {
        let wake = t.portable.sync.wake.notified();
        wait(async { tokio::time::timeout(within, wake).await.is_ok() })
    };
    // From joining.
    woken(&b, std::time::Duration::from_millis(100));
    assert!(!woken(&b, std::time::Duration::from_secs(1)));
    wait(first.shutdown()).unwrap();
    let address = url.to_string().replace("https://", "");
    let _again = relay_at(address.trim_end_matches('/'), 1 << 20);
    assert!(woken(&b, std::time::Duration::from_secs(15)));
    assert!(go(&b));
}

#[test]
fn computers_can_meet_at_the_users_own_server() {
    let (_relay, url) = relay(1 << 20);
    let [a, b] = apart(&[]);
    let owner = crate::access::Caller::owner();
    for wrong in [
        "http://example.com",
        "example.com/path",
        "a b",
        "https://me:pw@example.com",
    ] {
        let input = json!({ "address": wrong });
        assert!(a.run(&owner, "sync.use_server", input).is_err(), "{wrong}");
    }
    for t in [&a, &b] {
        let chosen = t.owner("sync.use_server", json!({ "address": url.to_string() }));
        assert_eq!(chosen["server"], "127.0.0.1");
    }
    a.add("Tea", "Oolong");
    let code = a.owner("sync.invite", json!({}))["invite"]["code"].clone();
    b.owner("sync.join", json!({ "code": code }));
    go(&a);
    assert!(go(&b));
    let list = b.agent("memory.list", json!({}));
    assert_eq!(list["memories"].as_array().unwrap().len(), 1);
    // They would lose each other.
    let input = json!({ "address": "" });
    assert!(a.run(&owner, "sync.use_server", input).is_err());
    b.owner("sync.leave", json!({}));
    assert_eq!(
        b.owner("sync.use_server", json!({ "address": "" }))["server"],
        Value::Null
    );
}

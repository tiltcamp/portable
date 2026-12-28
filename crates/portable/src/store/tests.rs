use super::{Key, Store, new_id, schema};
use crate::{
    access::Caller,
    error::Error,
    operation::testing::{Test, agent},
};
use serde_json::{Value, json};
use std::path::Path;

fn open(dir: &Path) -> Store {
    Store::open(&dir.join("t.db"), &Key::Raw([7; 32])).unwrap()
}

fn note(title: &str, body: &str, project: Option<&str>) -> Value {
    json!({ "title": title, "summary": format!("about {title}"), "body": body, "project": project })
}

#[test]
fn nothing_readable_reaches_disk() {
    let t = Test::new();
    t.run(
        &agent("a"),
        "memory.create",
        note("Canary", "xylophone-canary", None),
    )
    .unwrap();
    // Check while open, so the write-ahead log is covered too.
    let mut files = 0;
    for file in std::fs::read_dir(t.dir.path()).unwrap() {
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
fn tokens_and_scopes() {
    let t = Test::new();
    let owner = Caller::owner();
    let c = t
        .run(
            &owner,
            "app.add",
            json!({ "name": "Reader", "read_only": true }),
        )
        .unwrap();
    let token = c["token"].as_str().unwrap();
    let reader = t.portable.store.authenticate(token).unwrap().unwrap();
    assert!(t.run(&reader, "memory.open", json!({})).is_ok());
    for (op, input) in [
        ("memory.create", note("x", "y", None)),
        ("app.add", json!({ "name": "evil" })),
        ("app.list", json!({})),
    ] {
        assert!(
            matches!(t.run(&reader, op, input), Err(Error::Forbidden(_))),
            "{op}"
        );
    }
    assert!(
        t.portable
            .store
            .authenticate("ptbl_nope")
            .unwrap()
            .is_none()
    );
    t.run(&owner, "app.disconnect", json!({ "app": c["id"] }))
        .unwrap();
    assert!(t.portable.store.authenticate(token).unwrap().is_none());
    let list = t.run(&owner, "app.list", json!({})).unwrap();
    assert!(!list.to_string().contains(token));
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
        let t = Test::with(Store::open(&path, &key).unwrap(), dir);
        let hits = t
            .run(&agent("a"), "memory.search", json!({ "query": "corgi" }))
            .unwrap();
        assert_eq!(hits["results"][0]["title"], "Fixture", "{name}");
        t.run(
            &agent("a"),
            "memory.create",
            note("New", "still writable", None),
        )
        .unwrap();
    }
}

/// The columns, indexes and tables, however they came about.
fn shape(store: &Store) -> Vec<String> {
    let conn = store.conn();
    let mut shape: Vec<String> = conn
        .prepare(
            "SELECT m.name || '.' || c.name || ' ' || c.type || ' ' || c.\"notnull\" || ' '
                || coalesce(c.dflt_value, '') || ' ' || c.pk
             FROM sqlite_master m JOIN pragma_table_info(m.name) c WHERE m.type = 'table'
             UNION ALL
             SELECT tbl_name || ' ' || sql FROM sqlite_master WHERE type = 'index' AND sql <> ''",
        )
        .unwrap()
        .query_map([], |r| r.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap();
    shape.sort();
    shape
}

/// Everything someone had in v0.2.0 is still there, in the shape of a new one.
#[test]
fn a_real_older_database_upgrades_without_loss() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("t.db");
    let fixture = Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/v0.2.0.db");
    std::fs::copy(fixture, &path).unwrap();
    let store = Store::open(&path, &Key::Passphrase("correct horse".into())).unwrap();
    assert_eq!(
        shape(&store),
        shape(&open(tempfile::tempdir().unwrap().path()))
    );

    // Apps that could change memories can use tools too. Read-only ones can't.
    let scopes = "SELECT count(*) FROM apps
                  WHERE (scopes LIKE '%memory:write%') <> (scopes LIKE '%tools:use%')";
    let count = |sql| store.conn().query_row(sql, [], |r| r.get::<_, i64>(0));
    assert!(count("SELECT count(*) FROM apps").unwrap() > 0);
    assert_eq!(count(scopes).unwrap(), 0);

    let t = Test::with(store, dir);
    let list = t.owner("memory.list", json!({}));
    assert_eq!((&list["all"], &list["deleted"]), (&json!(3), &json!(1)));
    assert_eq!(list["projects"][0]["name"], "github.com/me/app");
    let hit = &t.owner("memory.search", json!({ "query": "2021" }))["results"][0];
    let history = t.owner("memory.history", json!({ "id": hit["id"] }));
    let bodies: Vec<_> = history["revisions"]
        .as_array()
        .unwrap()
        .iter()
        .map(|r| &r["body"])
        .collect();
    assert_eq!(
        bodies,
        [
            "a corgi called Biscuit, born 2021",
            "a corgi called Biscuit"
        ]
    );
    let tea = &t.owner("memory.search", json!({ "query": "oolong" }))["results"][0];
    assert_eq!(tea["updated_by"], "Agent");
    let gone = t.owner("memory.list", json!({ "filter": "deleted" }));
    assert_eq!(gone["memories"][0]["title"], "Old address");
    // The app that had access still does, and the other still doesn't.
    let apps = t.portable.store.apps().unwrap();
    assert_eq!(apps.len(), 1);
    assert_eq!((apps[0].name.as_str(), apps[0].read_only), ("Agent", false));
    // The user wrote the first, so dreaming leaves it alone.
    let material = t.portable.store.gather(10_000).unwrap().memories;
    let keep = |title: &str| material.iter().find(|m| m.title == title).unwrap().keep;
    assert!(keep("Pet") && !keep("Tea"));
}

#[test]
fn unknown_versions_are_refused() {
    for version in [1, schema::VERSION + 1] {
        let dir = tempfile::tempdir().unwrap();
        open(dir.path())
            .conn()
            .pragma_update(None, "user_version", version)
            .unwrap();
        let again = Store::open(&dir.path().join("t.db"), &Key::Raw([7; 32]));
        assert!(again.is_err(), "{version}");
    }
}

/// Dreaming tells what came first by comparing them.
#[test]
fn ids_made_together_stay_in_order() {
    let ids: Vec<_> = (0..10_000).map(|_| new_id()).collect();
    assert!(ids.is_sorted());
}

#[test]
fn a_setting_that_cannot_be_read_is_never_replaced() {
    let t = Test::new();
    let store = &t.portable.store;
    store
        .conn()
        .execute("INSERT INTO settings VALUES ('x', '\"text\"')", [])
        .unwrap();
    assert!(store.setting::<u32>("x").is_err());
    assert!(
        store
            .update_setting("x", |n: &mut u32| {
                *n = 1;
                Ok(())
            })
            .is_err()
    );
    assert_eq!(store.setting::<String>("x").unwrap(), "text");
}

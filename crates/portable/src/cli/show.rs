//! Results, for people. `--json` prints them as they are.

use crate::apps::INSTRUCTION;
use serde_json::Value;

pub fn text<'a>(value: &'a Value, field: &str) -> &'a str {
    value[field].as_str().unwrap_or("-")
}

fn items<'a>(value: &'a Value, field: &str) -> &'a [Value] {
    value[field]
        .as_array()
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn entry(m: &Value) {
    let project = m["project"]
        .as_str()
        .map(|p| format!("  [{p}]"))
        .unwrap_or_default();
    println!(
        "{}  {}{project}\n    {}",
        text(m, "id"),
        text(m, "title"),
        text(m, "summary")
    );
}

pub fn memory(m: &Value, _: &str) {
    entry(m);
    println!(
        "    revision {}, by {} at {}\n\n{}",
        text(m, "revision"),
        text(m, "updated_by"),
        text(m, "updated_at"),
        text(m, "body")
    );
}

pub fn index(result: &Value, _: &str) {
    let memories = items(result, "memories");
    memories.iter().for_each(entry);
    match result["omitted"].as_u64() {
        _ if memories.is_empty() => println!("Nothing remembered yet."),
        Some(n) if n > 0 => println!("…and {n} more; use search to find them."),
        _ => {}
    }
}

pub fn results(result: &Value, _: &str) {
    let found = items(result, "results");
    found.iter().for_each(entry);
    if found.is_empty() {
        println!("No matches.");
    }
}

pub fn history(result: &Value, _: &str) {
    for r in items(result, "revisions") {
        let deleted = if r["deleted"] == true {
            "  (deleted)"
        } else {
            ""
        };
        println!(
            "{}  {}  {}  {}{deleted}",
            text(r, "revision"),
            text(r, "created_at"),
            text(r, "written_by"),
            text(r, "title")
        );
    }
}

pub fn computers(result: &Value, _: &str) {
    let computers = items(result, "computers");
    for c in computers {
        println!("{}  {}", text(c, "id"), text(c, "name"));
        println!("    last synced: {}", text(c, "synced_at"));
        if let Some(e) = c["trouble"].as_str() {
            println!("    now: {e}");
        }
    }
    if computers.is_empty() {
        println!("This computer doesn't sync with any others.");
    }
    if let Some(server) = result["server"].as_str() {
        println!("Your computers meet through {server}.");
    }
}

pub fn invite(result: &Value, _: &str) {
    println!("{}", text(&result["invite"], "code"));
    println!("Enter it on your other computer within ten minutes:");
    println!("  portable sync join CODE, or Settings, Enter a code");
}

pub fn dreams(result: &Value, _: &str) {
    for d in items(result, "dreams") {
        println!("{}  {}", text(d, "created_at"), text(d, "ai"));
        if let Some(e) = d["error"].as_str() {
            println!("    didn't finish: {e}");
        } else if items(d, "items").is_empty() {
            println!("    nothing needed changing");
        }
        for i in items(d, "items") {
            let titles: Vec<_> = items(i, "memories")
                .iter()
                .map(|m| text(m, "title"))
                .collect();
            let undone = if i["undone"] == true {
                "  (undone)"
            } else {
                ""
            };
            println!(
                "    {}  {}: {}{undone}\n        {}",
                i["number"],
                text(i, "kind"),
                titles.join(", "),
                text(i, "text")
            );
        }
    }
}

pub fn tools(result: &Value, _: &str) {
    for s in items(result, "servers") {
        let tools = items(s, "tools");
        let on = tools.iter().filter(|t| t["on"] == true).count();
        let state = if s["on"] == true { "" } else { "  (off)" };
        println!(
            "{}  {}  {on} of {} tools on{state}\n    {}",
            text(s, "id"),
            text(s, "name"),
            tools.len(),
            text(s, "runs")
        );
        if let Some(e) = s["error"].as_str() {
            println!("    didn't start: {e}");
        }
    }
    for f in items(result, "found") {
        println!(
            "{} is set up in {} only; add it with `portable open`",
            text(f, "name"),
            text(f, "app_name")
        );
    }
}

pub fn activity(result: &Value, _: &str) {
    for u in items(result, "uses") {
        println!(
            "{}  {}  {} in {}",
            text(u, "created_at"),
            text(u, "app"),
            text(u, "tool"),
            text(u, "server")
        );
        if let Some(why) = u["error"].as_str() {
            println!("    didn't work: {why}");
        }
    }
}

pub fn added_tools(server: &Value, _: &str) {
    if let Some(url) = server["sign_in_url"].as_str() {
        println!(
            "Added {}. To use it, sign in here within half an hour:\n\n  {url}",
            text(server, "name")
        );
        return;
    }
    println!(
        "Added {}, with {} tools. Apps see them in new conversations.",
        text(server, "name"),
        items(server, "tools").len()
    );
}

pub fn apps(result: &Value, _: &str) {
    for a in items(result, "apps") {
        println!(
            "{}  {}  last used: {}",
            text(a, "id"),
            text(a, "name"),
            a["last_used_at"].as_str().unwrap_or("never")
        );
    }
    for a in items(result, "found") {
        println!(
            "{} is here but not connected; run `portable app connect {}`",
            text(a, "name"),
            text(a, "kind")
        );
    }
}

pub fn connected(result: &Value, _: &str) {
    println!(
        "Connected {}. {}",
        text(result, "name"),
        text(result, "next")
    );
    if result["instructed"] == false {
        println!("Then add this to its personal instructions:\n\n  {INSTRUCTION}");
    }
}

pub fn added(result: &Value, base: &str) {
    let token = text(result, "token");
    println!(
        "Added {}. This token is shown only once:\n\n  {token}\n\n\
         Claude Code:\n  claude mcp add --scope user --transport http portable {base}/mcp \
         --header \"Authorization: Bearer {token}\"\n\n\
         Codex (needs PORTABLE_TOKEN set to the token wherever Codex runs):\n  \
         codex mcp add portable --url {base}/mcp --bearer-token-env-var PORTABLE_TOKEN",
        text(result, "name")
    );
}

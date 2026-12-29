//! Keeping the user's computers level with each other, with no server that can
//! read anything: each asks the others for what it lacks.

mod link;
mod log;
#[cfg(test)]
mod tests;

use crate::{
    error::{Error, Result},
    operation::{Nothing, Operation, Portable, op},
    store::Store,
    text::hex,
    tools,
};
use iroh::{Endpoint, RelayUrl, SecretKey, address_lookup::memory::MemoryLookup};
use link::{Call, Invite, Turn};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::{
    collections::{BTreeMap, HashMap},
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant, SystemTime},
};
use tokio::sync::Notify;

const SETTING: &str = "sync";
/// In case a change was missed. Changes are sent as they are made, and a computer
/// that comes back asks for what it missed, so there is seldom anything.
const EVERY: Duration = Duration::from_secs(30 * 60);
/// How long a computer that was here has to be missing.
const SURELY_OFF: Duration = Duration::from_secs(2 * 60);
/// While an app waits to use a sign-in.
const KEEP_TRYING: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 15 });
const AGAIN: Duration = Duration::from_millis(500);

pub static OPERATIONS: &[Operation] = &[
    op!(
        "sync.status",
        Nothing,
        Admin,
        [read_only],
        "List the user's other computers, and any code on show for adding one.",
        |p, caller, _i| status(p)?
    ),
    op!(
        "sync.invite",
        Nothing,
        Admin,
        [],
        "Show a code to enter on another computer. It works once, within ten minutes.",
        async |p, _i| {
            let invite = link::invite(&p).await?;
            if let Some(old) = p.sync.invite().replace(invite) {
                old.stop();
            }
            status(&p)?
        }
    ),
    op!(
        "sync.cancel",
        Nothing,
        Admin,
        [],
        "Stop showing the code.",
        |p, caller, _i| {
            if let Some(old) = p.sync.invite().take() {
                old.stop();
            }
            status(p)?
        }
    ),
    op!(
        "sync.join",
        Code,
        Admin,
        [],
        "Join the computer that shows this code. Each gets the other's memories and tools.",
        async |p, i| {
            let joined = link::join(&p, &i.code).await;
            if joined.is_err() && p.store.computers()?.is_empty() {
                link::close(&p).await;
            }
            joined?;
            *p.sync.removed.lock().unwrap_or_else(|e| e.into_inner()) = false;
            p.sync.wake.notify_one();
            status(&p)?
        }
    ),
    op!(
        "sync.use_server",
        Address,
        Admin,
        [],
        "Meet the user's other computers through their own server, or with no address, Portable's.",
        async |p, i| {
            let server = own_server(&i.address)?;
            // They would no longer find each other.
            if !p.store.computers()?.is_empty() {
                return Err(Error::Invalid(
                    "computers find each other through the server, so choose it before adding any. \
                     To change it now, stop syncing first"
                        .into(),
                ));
            }
            if let Some(server) = &server {
                link::try_server(&p, server).await?;
            }
            if let Some(old) = p.sync.invite().take() {
                old.stop();
            }
            p.store.update_setting(SETTING, |own: &mut Own| {
                own.server = server;
                Ok(())
            })?;
            link::close(&p).await;
            status(&p)?
        }
    ),
    op!(
        "sync.now",
        Nothing,
        Admin,
        [],
        "Look for changes right away.",
        |p, caller, _i| {
            p.sync.wake.notify_one();
            status(p)?
        }
    ),
    op!(
        "sync.remove",
        Computer,
        Admin,
        [destructive],
        "Stop syncing with a computer, on all of the others too. It keeps its memories, but not the sign-ins to tools.",
        |p, caller, i| {
            if p.store.computer_known(&i.computer)? != Some(true) {
                return Err(Error::NotFound("computer".into()));
            }
            p.store.write(|tx| log::remove_computer(tx, &i.computer))?;
            p.sync.wake.notify_one();
            status(p)?
        }
    ),
    op!(
        "sync.leave",
        Nothing,
        Admin,
        [destructive],
        "Stop syncing this computer. It keeps its memories, but not the sign-ins to tools.",
        async |p, _i| {
            let me = identity(&p.store)?.public().to_string();
            p.store.write(|tx| log::remove_computer(tx, &me))?;
            // Those that are off show it until they are told, or it is removed there.
            round(&p).await?;
            forget(&p).await?;
            status(&p)?
        }
    ),
];

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Code {
    code: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Computer {
    /// Its id.
    computer: String,
}

#[derive(Deserialize, JsonSchema)]
#[serde(deny_unknown_fields)]
struct Address {
    /// Such as portable.example.com. Empty for Portable's.
    address: String,
}

/// Nothing means Portable's.
fn own_server(address: &str) -> Result<Option<RelayUrl>> {
    let address = address.trim();
    if address.is_empty() {
        return Ok(None);
    }
    let full = match address.contains("://") {
        true => address.to_string(),
        false => format!("https://{address}"),
    };
    let wrong = || Error::Invalid("an address looks like portable.example.com".into());
    let url: reqwest::Url = full.parse().map_err(|_| wrong())?;
    let plain = url.path() == "/" && url.query().is_none() && url.fragment().is_none();
    let secret = !url.username().is_empty() || url.password().is_some();
    if url.scheme() != "https" || url.host_str().is_none() || !plain || secret {
        return Err(wrong());
    }
    Ok(Some(url.into()))
}

/// Where this computer meets the others. Empty means iroh's.
fn relays(p: &Portable) -> Vec<RelayUrl> {
    if !p.sync.relays.is_empty() {
        return p.sync.relays.clone();
    }
    let own: Own = p.store.setting(SETTING).unwrap_or_default();
    own.server.into_iter().collect()
}

#[derive(Default, Serialize, Deserialize)]
struct Own {
    /// What makes it this computer, to the others.
    key: Option<String>,
    /// The user's own Portable Cloud, to meet at.
    #[serde(default)]
    server: Option<RelayUrl>,
}

fn identity(store: &Store) -> Result<SecretKey> {
    let mut key = None;
    store.update_setting(SETTING, |own: &mut Own| {
        let text = match own.key.take() {
            Some(text) => text,
            None => hex(&SecretKey::generate().to_bytes()),
        };
        key = text.parse().ok();
        own.key = Some(text);
        Ok(())
    })?;
    key.ok_or_else(|| Error::Failed("this computer's key can't be read".into()))
}

/// Shared by everything that syncs.
pub struct State {
    /// What the others call this computer.
    name: String,
    wake: Notify,
    endpoint: tokio::sync::Mutex<Option<Endpoint>>,
    invite: Mutex<Option<Invite>>,
    /// Why the last try with a computer failed.
    trouble: Mutex<BTreeMap<String, String>>,
    /// Since when a computer can't be reached.
    missing: Mutex<HashMap<String, Instant>>,
    /// Whether another computer removed this one.
    removed: Mutex<bool>,
    /// Who is renewing which sign-in, if this computer gives out the turns.
    turns: Mutex<HashMap<String, Arc<tokio::sync::Mutex<()>>>>,
    /// For tests: where computers meet.
    relays: Vec<RelayUrl>,
    /// Held by whoever is sending through a relay.
    pace: tokio::sync::Mutex<()>,
    /// Where the others were when last connected to directly.
    last_seen: Mutex<HashMap<String, SocketAddr>>,
    /// For tests: where the others are, instead of asking on the internet.
    nearby: Option<MemoryLookup>,
    /// For tests: as if syncing took forever.
    #[cfg(test)]
    stuck: std::sync::atomic::AtomicBool,
}

pub type Running = Arc<State>;

impl Default for State {
    fn default() -> Self {
        Self {
            // The dev copy can pose as a second computer.
            name: std::env::var("PORTABLE_TEST_NAME")
                .or_else(|_| whoami::devicename())
                .unwrap_or_else(|_| "Computer".into()),
            wake: Notify::new(),
            endpoint: Default::default(),
            invite: Default::default(),
            trouble: Default::default(),
            missing: Default::default(),
            removed: Default::default(),
            turns: Default::default(),
            relays: Default::default(),
            pace: Default::default(),
            last_seen: Default::default(),
            nearby: None,
            #[cfg(test)]
            stuck: Default::default(),
        }
    }
}

impl State {
    fn slot(&self, what: &str) -> Arc<tokio::sync::Mutex<()>> {
        let mut turns = self.turns.lock().unwrap_or_else(|e| e.into_inner());
        turns.entry(what.into()).or_default().clone()
    }

    fn invite(&self) -> MutexGuard<'_, Option<Invite>> {
        self.invite.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn last_seen(&self) -> MutexGuard<'_, HashMap<String, SocketAddr>> {
        self.last_seen.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn missing(&self) -> MutexGuard<'_, HashMap<String, Instant>> {
        self.missing.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn trouble(&self) -> MutexGuard<'_, BTreeMap<String, String>> {
        self.trouble.lock().unwrap_or_else(|e| e.into_inner())
    }
}

fn status(p: &Portable) -> Result<Value> {
    let mut invite = p.sync.invite();
    if invite.as_ref().is_some_and(|i| !i.open()) {
        *invite = None;
    }
    let left = |i: &Invite| {
        i.until
            .duration_since(SystemTime::now())
            .unwrap_or_default()
    };
    let invite = invite
        .as_ref()
        .map(|i| json!({ "code": i.code, "seconds": left(i).as_secs() }));
    let trouble = p.sync.trouble();
    let missing = p.sync.missing();
    // One that was just added takes a few seconds to find.
    let settled = |id: &str| missing.get(id).is_none_or(|s| s.elapsed().as_secs() > 15);
    let computers: Vec<_> = p
        .store
        .computers()?
        .into_iter()
        .map(|c| {
            json!({ "id": c.id, "name": c.name, "synced_at": c.synced_at,
                    "trouble": trouble.get(&c.id).filter(|_| settled(&c.id)) })
        })
        .collect();
    let own: Own = p.store.setting(SETTING)?;
    Ok(json!({
        "name": p.sync.name,
        "computers": computers,
        "invite": invite,
        "server": own.server.as_ref().and_then(|s| Some(s.host_str()?.to_string())),
        "removed": *p.sync.removed.lock().unwrap_or_else(|e| e.into_inner()),
    }))
}

/// Stops being one of several, with a new key in case it ever joins again.
async fn forget(p: &Portable) -> Result<()> {
    link::close(p).await;
    if !p.store.computers()?.is_empty() {
        tools::leave_shared(p).await?;
    }
    p.store.forget_computers()?;
    p.store.update_setting(SETTING, |own: &mut Own| {
        own.key = None;
        Ok(())
    })?;
    p.sync.trouble().clear();
    p.sync.missing().clear();
    Ok(())
}

/// Tries every other computer at once. False if some couldn't be reached.
async fn round(p: &Portable) -> Result<bool> {
    let computers = p.store.computers()?;
    let calls = computers
        .iter()
        .map(async |c| (c, link::call(p, &c.id).await));
    let (mut all, mut removed) = (true, false);
    for (computer, result) in futures::future::join_all(calls).await {
        match result {
            Ok(Call::Synced) => {
                p.sync.trouble().remove(&computer.id);
            }
            Ok(Call::Removed) => removed = true,
            Err(e) => {
                p.sync.trouble().insert(computer.id.clone(), e.to_string());
                all = false;
            }
        }
    }
    if removed {
        forget(p).await?;
        *p.sync.removed.lock().unwrap_or_else(|e| e.into_inner()) = true;
    }
    Ok(all)
}

/// Whether to go on without a computer that didn't answer. One that was here a
/// moment ago may only have a bad connection, and could be renewing something.
fn off(p: &Portable, computer: &str) -> Result<bool> {
    let missing = p.sync.missing().get(computer).copied();
    let Some(since) = missing else {
        return Ok(false);
    };
    Ok(since.elapsed() > SURELY_OFF || !p.store.synced_lately(computer)?)
}

/// The others that sign-ins are shared with, in the order that they give turns.
fn others(p: &Portable) -> Result<Vec<String>> {
    let computers = p.store.computers()?.into_iter();
    let mut others: Vec<_> = computers
        .filter(|c| c.synced_at.is_some())
        .map(|c| c.id)
        .collect();
    others.sort();
    Ok(others)
}

/// Gives the others a sign-in that was just renewed, before anyone has a turn.
pub async fn tell(p: &Portable, what: &str) {
    let telling = others(p).unwrap_or_default().into_iter().map(async |c| {
        while link::compare(p, &c, what).await.is_err() && !off(p, &c).unwrap_or(true) {
            tokio::time::sleep(AGAIN).await;
        }
    });
    // Those that missed it get it when they next sync.
    let _ = tokio::time::timeout(link::BRIEFLY, futures::future::join_all(telling)).await;
}

/// A turn at renewing a sign-in, with the newest one in hand. The first of the
/// computers that are on gives them out. Services may end a sign-in that is
/// renewed twice, so if one of them might be doing it, this fails instead.
pub async fn turn(p: &Portable, what: &str) -> Result<Turn> {
    let until = Instant::now() + KEEP_TRYING;
    loop {
        match try_turn(p, what).await {
            Err(_) if Instant::now() < until => tokio::time::sleep(AGAIN).await,
            Err(_) => {
                return Err(Error::Failed(
                    "another of your computers may be using this sign-in, and can't be reached \
                     right now. Try again in a minute or two"
                        .into(),
                ));
            }
            turn => return turn,
        }
    }
}

async fn try_turn(p: &Portable, what: &str) -> Result<Turn> {
    let mut others = others(p)?;
    let me = match others.is_empty() {
        true => String::new(),
        false => identity(&p.store)?.public().to_string(),
    };
    let mut turn = None;
    for other in others.iter().filter(|o| **o < me) {
        match link::turn(p, other, what).await {
            Ok(None) => {}
            Ok(given) => {
                turn = given.map(|t| (other.clone(), t));
                break;
            }
            Err(_) if off(p, other)? => {}
            Err(e) => return Err(e),
        }
    }
    let turn = match turn {
        Some((giver, turn)) => {
            others.retain(|o| *o != giver);
            turn
        }
        None => Turn::Here(p.sync.slot(what).lock_owned().await),
    };
    let comparing = others
        .iter()
        .map(async |o| match link::compare(p, o, what).await {
            Ok(true) => Ok(()),
            Ok(false) => Err(Error::Failed("another computer has a turn".into())),
            Err(_) if off(p, o)? => Ok(()),
            Err(e) => Err(e),
        });
    futures::future::try_join_all(comparing).await?;
    Ok(turn)
}

/// Whether this computer should wait longer before dreaming, so that two don't
/// both do it.
pub fn ahead(p: &Portable) -> Result<i64> {
    if p.store.computers()?.is_empty() {
        return Ok(0);
    }
    p.store.ahead(&identity(&p.store)?.public().to_string())
}

/// Syncs whenever something changes, for as long as the server runs.
pub async fn watch(p: Portable) {
    let mut quick = 0;
    loop {
        let known = p.store.logged().unwrap_or_default();
        let alone = p.store.computers().is_ok_and(|c| c.is_empty());
        if alone {
            link::close(&p).await;
        }
        let reached = alone || round(&p).await.unwrap_or(false);
        let p2 = p.clone();
        tokio::spawn(async move { tools::catch_up(&p2).await });
        // One that was just added, or is waking up, may be a moment away.
        quick = if reached { 0 } else { quick + 1 };
        let wait = if (1..5).contains(&quick) {
            Duration::from_secs(3)
        } else {
            EVERY
        };
        let changed = async {
            while p.store.logged().is_ok_and(|now| now == known) {
                p.store.changed.notified().await;
            }
            // More often follows.
            tokio::time::sleep(Duration::from_millis(500)).await;
        };
        tokio::select! {
            _ = changed, if !alone => {}
            _ = p.sync.wake.notified() => quick = 0,
            _ = tokio::time::sleep(wait), if !alone => {}
        }
    }
}

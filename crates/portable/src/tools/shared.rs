//! What the user's other computers get to know about a tool server: how to
//! reach it, what is switched off, and the user's sign-in or key.
//!
//! Only servers on the web are shared. One that is a program would let a
//! computer decide what runs on the others.

use super::{How, SETTING, Server, Servers, refresh, sign_in, unique};
use crate::{
    error::Result,
    operation::Portable,
    store::{Store, log, log_again, new_id, read_setting, write_setting},
    text::short,
};
use reqwest::Url;
use rusqlite::{Connection, OptionalExtension, Transaction};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

/// Which of two versions is newer. It counts changes, as clocks can be wrong;
/// the id only settles two that were made at once.
#[derive(Clone, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub struct Version(u64, String);

impl Version {
    fn next(&self) -> Self {
        Self(self.0 + 1, new_id())
    }
}

#[derive(Clone, PartialEq, Serialize, Deserialize)]
struct Setup {
    name: String,
    url: String,
    headers: BTreeMap<String, String>,
    on: bool,
    off: BTreeSet<String>,
    own: Option<sign_in::OwnApp>,
}

#[derive(Clone, Serialize, Deserialize)]
pub struct Shared {
    uid: String,
    setup: Setup,
    setup_version: Version,
    pass: Option<sign_in::Pass>,
    pass_version: Version,
}

impl Shared {
    pub fn is(&self, uid: &str) -> bool {
        self.uid == uid
    }
}

// It holds keys.
impl std::fmt::Debug for Shared {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Shared({})", self.uid)
    }
}

/// What is on this computer means nothing to the others.
fn reachable_from_others(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else {
        return false;
    };
    let host = url.host_str().unwrap_or_default();
    let host = host.trim_start_matches('[').trim_end_matches(']');
    let here = host == "localhost"
        || host.ends_with(".localhost")
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback() || ip.is_unspecified());
    // The dev copy and tests have only this computer.
    !here || cfg!(test) || std::env::var_os("PORTABLE_TEST_USER").is_some()
}

impl Server {
    fn setup(&self) -> Option<Setup> {
        let How::Web { url, headers } = &self.how else {
            return None;
        };
        reachable_from_others(url).then(|| Setup {
            name: self.name.clone(),
            url: url.clone(),
            headers: headers.clone(),
            on: self.on,
            off: self.off.clone(),
            own: self.own.clone(),
        })
    }

    fn shared(&self) -> Option<Shared> {
        Some(Shared {
            uid: self.uid.clone(),
            setup: self.setup()?,
            setup_version: self.setup_version.clone(),
            pass: self.pass.clone(),
            pass_version: self.pass_version.clone(),
        })
    }
}

/// Every change to the servers goes through here, so none is missed.
pub fn change(store: &Store, change: impl FnOnce(&mut Servers) -> Result<()>) -> Result<()> {
    store.write(|tx| {
        let mut servers: Servers = read_setting(tx, SETTING)?;
        let before = servers.0.clone();
        change(&mut servers)?;
        for server in &mut servers.0 {
            let old = before.iter().find(|s| s.uid == server.uid);
            let mut news = server.uid.is_empty();
            if news {
                server.uid = new_id();
            }
            if old.is_none_or(|old| old.setup() != server.setup()) {
                server.setup_version = server.setup_version.next();
                news = true;
            }
            if server.pass != old.and_then(|old| old.pass.clone()) {
                server.pass_version = server.pass_version.next();
                news = true;
            }
            if news && server.setup().is_some() {
                log_again(tx, "tool", &server.uid)?;
            }
        }
        for old in before.iter().filter(|s| !s.uid.is_empty()) {
            if !servers.0.iter().any(|s| s.uid == old.uid) && old.setup().is_some() {
                log(tx, "tool_removed", &old.uid, &new_id())?;
            }
        }
        write_setting(tx, SETTING, &servers)
    })
}

/// Lets go of the sign-ins that the user's other computers go on using. Renewing
/// one here as well would end it for them.
pub async fn leave(p: &Portable) -> Result<()> {
    let mut left = Vec::new();
    p.store.write(|tx| {
        let mut servers: Servers = read_setting(tx, SETTING)?;
        for server in servers.0.iter_mut().filter(|s| s.setup().is_some()) {
            if server.pass.take().is_some() {
                server.signed_out = true;
                left.push(server.id.clone());
            }
            // Coming back, it takes theirs, and doesn't sign them out.
            server.pass_version = Version::default();
        }
        write_setting(tx, SETTING, &servers)
    })?;
    for id in left {
        p.tools.stop(&id).await;
    }
    Ok(())
}

/// Servers from before they were shared get what they need for that.
pub fn prepare(store: &Store) -> Result<()> {
    change(store, |_| Ok(()))
}

pub fn read(conn: &Connection, uid: &str) -> Result<Option<Shared>> {
    let servers: Servers = read_setting(conn, SETTING)?;
    Ok(servers
        .0
        .iter()
        .find(|s| s.uid == uid)
        .and_then(Server::shared))
}

/// Takes in what another computer knows about a server.
pub fn take(tx: &Transaction, theirs: Shared) -> Result<()> {
    let gone = "SELECT 1 FROM log WHERE kind = 'tool_removed' AND subject = ?1";
    let gone = tx.query_row(gone, [&theirs.uid], |_| Ok(())).optional()?;
    if gone.is_some() {
        return Ok(());
    }
    let how = How::Web {
        url: theirs.setup.url.clone(),
        headers: theirs.setup.headers.clone(),
    }
    .checked()?;
    let mut servers: Servers = read_setting(tx, SETTING)?;
    let known = servers.0.iter().any(|s| s.uid == theirs.uid);
    let same = |s: &&mut Server| s.uid == theirs.uid;
    let mine = match servers.0.iter_mut().find(same) {
        Some(mine) => mine,
        // Added on both before they knew of each other. All of them settle on
        // the first of the two.
        None => match servers.0.iter_mut().find(|s| s.how == how) {
            Some(mine) if mine.uid < theirs.uid => return Ok(()),
            Some(mine) => {
                mine.uid = theirs.uid.clone();
                mine
            }
            None => {
                let name = short(&theirs.setup.name, 60);
                let id = unique(&name, &servers.0);
                servers.0.push(Server {
                    id,
                    uid: theirs.uid.clone(),
                    name,
                    how: how.clone(),
                    on: true,
                    tools: Vec::new(),
                    off: BTreeSet::new(),
                    error: None,
                    pass: None,
                    own: None,
                    signed_out: false,
                    setup_version: Version::default(),
                    pass_version: Version::default(),
                });
                servers.0.last_mut().expect("just added")
            }
        },
    };
    let before = (mine.setup_version.clone(), mine.pass_version.clone());
    if theirs.setup_version > mine.setup_version {
        mine.name = short(&theirs.setup.name, 60);
        mine.how = how;
        mine.on = theirs.setup.on;
        mine.off = theirs.setup.off;
        mine.own = theirs.setup.own;
        mine.setup_version = theirs.setup_version.clone();
    }
    if theirs.pass_version > mine.pass_version {
        mine.pass = theirs.pass;
        mine.pass_version = theirs.pass_version.clone();
        mine.signed_out = false;
        mine.error = None;
    }
    let after = (mine.setup_version.clone(), mine.pass_version.clone());
    // Either there is something new here, or something they don't have.
    if !known || after != before || after != (theirs.setup_version, theirs.pass_version) {
        log_again(tx, "tool", &theirs.uid)?;
        write_setting(tx, SETTING, &servers)?;
    }
    Ok(())
}

pub fn take_removal(tx: &Transaction, uid: &str) -> Result<()> {
    if uuid::Uuid::parse_str(uid).is_err() {
        // It can't be the name of anything.
        return Ok(());
    }
    log(tx, "tool_removed", uid, &new_id())?;
    let mut servers: Servers = read_setting(tx, SETTING)?;
    let count = servers.0.len();
    servers.0.retain(|s| s.uid != uid);
    if servers.0.len() < count {
        write_setting(tx, SETTING, &servers)?;
    }
    Ok(())
}

/// Acts on what the other computers said: sees what new servers offer, and
/// lets go of those that were removed or switched off.
pub async fn catch_up(p: &Portable) -> Result<()> {
    let servers = Servers::load(&p.store)?.0;
    for id in p.tools.open() {
        if !servers.iter().any(|s| s.id == id && s.on) {
            p.tools.stop(&id).await;
        }
    }
    let new = |s: &&Server| s.on && s.tools.is_empty() && !s.signed_out && s.error.is_none();
    let looking = servers.iter().filter(new).map(|s| refresh(p, &s.id));
    // Whatever goes wrong is noted with the server.
    futures::future::join_all(looking).await;
    Ok(())
}

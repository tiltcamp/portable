//! Finding the user's other computers, and talking to them.
//!
//! Each computer has a key, and iroh connects them by it: directly if it can,
//! or else through a relay, which only passes on what it can't read.

use super::{identity, log::Batch};
use crate::{
    error::{Error, Result},
    operation::Portable,
    store::Store,
    text::hex,
    tools::{Shared, read_shared, take_shared},
};
use iroh::{
    Endpoint, EndpointId, RelayMode, SecretKey,
    endpoint::{Builder, Connection, ConnectionError, presets},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};
use sha2::{Digest, Sha256};
use std::time::{Duration, SystemTime};
use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::time::timeout;
use tokio_util::sync::CancellationToken;

/// Goes up when older versions could no longer follow.
const SYNC: &[u8] = b"portable/sync/2";
/// Taking turns to renew a sign-in.
const TURN: &[u8] = b"portable/turn/2";
const JOIN: &[u8] = b"portable/join/1";
/// Several times the largest batch.
const LARGEST: u32 = 8 * 1024 * 1024;
const PATIENCE: Duration = Duration::from_secs(30);
const TO_CONNECT: Duration = Duration::from_secs(10);
/// When an app is waiting for an answer.
pub const BRIEFLY: Duration = Duration::from_secs(if cfg!(test) { 1 } else { 4 });
/// A sign-in is far smaller.
const LARGEST_PASS: u32 = 256 * 1024;
const LONGEST_TURN: Duration = Duration::from_secs(60);
const INVITE: Duration = Duration::from_secs(10 * 60);

/// Why a connection was refused.
const UNKNOWN: u32 = 1;
const REMOVED: u32 = 2;

pub fn problem(e: impl std::fmt::Display) -> Error {
    Error::Failed(e.to_string())
}

#[derive(Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
enum Message {
    Hello {
        name: String,
        /// The last number seen of the other's log.
        after: i64,
    },
    Batch(Batch),
    /// Everything has been sent.
    End,
    /// Everything has been kept.
    Kept,
}

async fn write(to: &mut (impl AsyncWrite + Unpin), message: &impl Serialize) -> Result<()> {
    let text = serde_json::to_vec(message).expect("plain data");
    let work = async {
        to.write_u32(text.len() as u32).await?;
        to.write_all(&text).await?;
        to.flush().await
    };
    timeout(PATIENCE, work)
        .await
        .map_err(problem)?
        .map_err(problem)
}

async fn read<T: DeserializeOwned>(from: &mut (impl AsyncRead + Unpin), most: u32) -> Result<T> {
    let work = async {
        let size = from.read_u32().await?;
        if size > most {
            return Err(std::io::Error::other("the other computer sent too much"));
        }
        let mut text = vec![0; size as usize];
        from.read_exact(&mut text).await?;
        Ok(text)
    };
    let text = timeout(PATIENCE, work)
        .await
        .map_err(problem)?
        .map_err(problem)?;
    serde_json::from_slice(&text)
        .map_err(|_| Error::Failed("the other computer has a different version".into()))
}

/// Brings two computers level. Both ends run this at once.
pub async fn exchange(
    store: &Store,
    me: &str,
    name: &str,
    other: &str,
    mut to: impl AsyncWrite + Unpin,
    mut from: impl AsyncRead + Unpin,
) -> Result<()> {
    let unexpected = || Error::Failed("the other computer said something unexpected".into());
    let hello = Message::Hello {
        name: name.into(),
        after: store.seen(other)?,
    };
    write(&mut to, &hello).await?;
    let Message::Hello { name, mut after } = read(&mut from, LARGEST).await? else {
        return Err(unexpected());
    };
    // Its log was longer when it last looked, so this is a restored copy.
    if after > store.logged()? {
        after = 0;
    }
    let sending = async {
        while let Some(batch) = tokio::task::block_in_place(|| store.log_after(after))? {
            after = batch.upto;
            write(&mut to, &Message::Batch(batch)).await?;
        }
        write(&mut to, &Message::End).await
    };
    let receiving = async {
        loop {
            match read(&mut from, LARGEST).await? {
                Message::Batch(b) => tokio::task::block_in_place(|| store.take(me, other, b))?,
                Message::End => return Ok(()),
                _ => return Err(unexpected()),
            }
        }
    };
    futures::try_join!(sending, receiving)?;
    write(&mut to, &Message::Kept).await?;
    let Message::Kept = read(&mut from, LARGEST).await? else {
        return Err(unexpected());
    };
    store.synced(other, &name)
}

fn builder(p: &Portable, key: SecretKey) -> Builder {
    let builder = match &p.sync.nearby {
        Some(known) => Endpoint::builder(presets::Minimal)
            .relay_mode(RelayMode::Disabled)
            .address_lookup(known.clone()),
        // TODO before a release: our own lookup and relay. The makers of iroh
        // offer theirs for development only.
        None => Endpoint::builder(presets::N0),
    };
    builder.secret_key(key)
}

async fn bind(p: &Portable, key: SecretKey, protocols: &[&[u8]]) -> Result<Endpoint> {
    let endpoint = builder(p, key)
        .alpns(protocols.iter().map(|a| a.to_vec()).collect())
        .bind();
    let endpoint = endpoint.await.map_err(problem)?;
    if let Some(known) = &p.sync.nearby {
        let port = |a: &std::net::SocketAddr| a.is_ipv4().then_some(a.port());
        if let Some(port) = endpoint.bound_sockets().iter().find_map(port) {
            let here = std::net::SocketAddr::from((std::net::Ipv4Addr::LOCALHOST, port));
            known.add_endpoint_info(iroh::EndpointAddr::new(endpoint.id()).with_ip_addr(here));
        }
    }
    Ok(endpoint)
}

/// This computer's end, which also starts listening the first time. Kept only
/// while there are others, since being reachable means staying in touch with a
/// relay.
async fn endpoint(p: &Portable) -> Result<Endpoint> {
    let mut slot = p.sync.endpoint.lock().await;
    if let Some(endpoint) = &*slot {
        return Ok(endpoint.clone());
    }
    let endpoint = bind(p, identity(&p.store)?, &[SYNC, TURN]).await?;
    *slot = Some(endpoint.clone());
    let (p, listening) = (p.clone(), endpoint.clone());
    tokio::spawn(async move {
        while let Some(incoming) = listening.accept().await {
            let p = p.clone();
            tokio::spawn(async move {
                if let Ok(accepting) = incoming.accept()
                    && let Ok(Ok(connection)) = timeout(TO_CONNECT, accepting).await
                {
                    // The other end will say if anything went wrong.
                    let _ = answer(&p, &connection).await;
                }
            });
        }
    });
    Ok(endpoint)
}

pub async fn close(p: &Portable) {
    if let Some(endpoint) = p.sync.endpoint.lock().await.take() {
        endpoint.close().await;
    }
}

async fn answer(p: &Portable, connection: &Connection) -> Result<()> {
    let other = connection.remote_id().to_string();
    match p.store.computer_known(&other)? {
        Some(true) => {}
        Some(false) => {
            connection.close(REMOVED.into(), b"removed");
            return Ok(());
        }
        None => {
            connection.close(UNKNOWN.into(), b"unknown");
            return Ok(());
        }
    }
    p.sync.missing().remove(&other);
    #[cfg(test)]
    if connection.alpn() == SYNC && p.sync.stuck.load(std::sync::atomic::Ordering::Relaxed) {
        connection.closed().await;
        return Ok(());
    }
    let streams = timeout(PATIENCE, connection.accept_bi()).await;
    let (mut to, mut from) = streams.map_err(problem)?.map_err(problem)?;
    if connection.alpn() == TURN {
        let ask: Ask = read(&mut from, LARGEST_PASS).await?;
        let slot = p.sync.slot(&ask.what);
        let (turn, free) = if ask.turn {
            (Some(slot.lock_owned().await), true)
        } else {
            (None, slot.try_lock().is_ok())
        };
        learn(&p.store, &ask.what, ask.newest)?;
        let newest = read_shared(&p.store.conn(), &ask.what)?;
        write(&mut to, &Answer { free, newest }).await?;
        // Until they hang up, or seem to have forgotten.
        let _ = timeout(LONGEST_TURN, connection.closed()).await;
        drop(turn);
        return Ok(());
    }
    let me = identity(&p.store)?.public().to_string();
    exchange(&p.store, &me, &p.sync.name, &other, &mut to, &mut from).await?;
    p.sync.trouble().remove(&other);
    // The one that called hangs up, once it has heard everything.
    let _ = timeout(Duration::from_secs(5), connection.closed()).await;
    Ok(())
}

/// About one sign-in. It has a connection of its own, and brings the newest one
/// along, so that it never waits for the rest to sync.
#[derive(Serialize, Deserialize)]
struct Ask {
    what: String,
    /// Whether it wants a turn, or only to compare.
    turn: bool,
    newest: Option<Shared>,
}

#[derive(Serialize, Deserialize)]
struct Answer {
    /// Nobody has a turn from this computer, other than whoever asked for one.
    free: bool,
    newest: Option<Shared>,
}

/// Keeps what another computer has, if it is newer.
fn learn(store: &Store, what: &str, newest: Option<Shared>) -> Result<()> {
    match newest {
        Some(newest) if newest.is(what) => store.write(|tx| take_shared(tx, newest)),
        Some(_) => Err(Error::Failed("the other computer mixed up sign-ins".into())),
        None => Ok(()),
    }
}

/// Notes since when a computer can't be reached.
async fn connect(p: &Portable, other: &str, to: &[u8], within: Duration) -> Result<Connection> {
    let id: EndpointId = super::log::check_computer(other)?;
    let endpoint = endpoint(p).await?;
    match timeout(within, endpoint.connect(id, to)).await {
        Ok(Ok(connection)) => {
            p.sync.missing().remove(other);
            Ok(connection)
        }
        _ => {
            let now = std::time::Instant::now();
            p.sync.missing().entry(other.into()).or_insert(now);
            Err(Error::Failed("it can't be reached".into()))
        }
    }
}

pub enum Call {
    Synced,
    /// The other computer says this one was removed.
    Removed,
}

/// Brings this computer level with one of the others.
pub async fn call(p: &Portable, other: &str) -> Result<Call> {
    let connection = connect(p, other, SYNC, TO_CONNECT).await?;
    let me = identity(&p.store)?.public().to_string();
    let result = async {
        let (mut to, mut from) = connection.open_bi().await.map_err(problem)?;
        exchange(&p.store, &me, &p.sync.name, other, &mut to, &mut from).await
    };
    let result = result.await;
    if let Some(ConnectionError::ApplicationClosed(why)) = connection.close_reason() {
        if why.error_code == REMOVED.into() {
            return Ok(Call::Removed);
        }
        if why.error_code == UNKNOWN.into() {
            let why = "it hasn't heard of this computer yet";
            return Err(Error::Failed(why.into()));
        }
    }
    connection.close(0u32.into(), b"done");
    result.map(|()| Call::Synced)
}

/// Held while renewing a sign-in. Letting go gives the next one a turn.
pub enum Turn {
    Here(#[allow(dead_code, reason = "held")] tokio::sync::OwnedMutexGuard<()>),
    There(Connection),
}

impl Drop for Turn {
    fn drop(&mut self) {
        if let Turn::There(connection) = self {
            connection.close(0u32.into(), b"done");
        }
    }
}

/// Asks another computer about a sign-in. Both have the newest one afterwards.
/// Nothing if it doesn't count this one among the user's computers.
async fn ask(p: &Portable, other: &str, what: &str, turn: bool) -> Result<Option<(Turn, bool)>> {
    let connection = connect(p, other, TURN, BRIEFLY).await?;
    // Hangs up when dropped, whatever happens.
    let held = Turn::There(connection.clone());
    let asking = async {
        let newest = read_shared(&p.store.conn(), what)?;
        let what = what.to_string();
        let (mut to, mut from) = connection.open_bi().await.map_err(problem)?;
        write(&mut to, &Ask { what, turn, newest }).await?;
        read::<Answer>(&mut from, LARGEST_PASS).await
    };
    match asking.await {
        Ok(answer) => {
            learn(&p.store, what, answer.newest)?;
            Ok(Some((held, answer.free)))
        }
        Err(e) => match connection.close_reason() {
            Some(ConnectionError::ApplicationClosed(why))
                if [REMOVED.into(), UNKNOWN.into()].contains(&why.error_code) =>
            {
                Ok(None)
            }
            _ => Err(e),
        },
    }
}

/// Waits for a turn that another computer gives out.
pub async fn turn(p: &Portable, other: &str, what: &str) -> Result<Option<Turn>> {
    Ok(ask(p, other, what, true).await?.map(|(turn, _)| turn))
}

/// Makes sure that both have the newest one. False if someone has a turn there.
pub async fn compare(p: &Portable, other: &str, what: &str) -> Result<bool> {
    let asked = timeout(BRIEFLY, ask(p, other, what, false)).await;
    Ok(asked.map_err(problem)??.is_none_or(|(_, free)| free))
}

/// Letters and digits that can't be mistaken for each other.
const LETTERS: &[u8; 32] = b"0123456789ABCDEFGHJKMNPQRSTVWXYZ";

/// What the user types on the other computer. It is long enough that nobody can
/// guess it while it lasts, even with a great many computers, so knowing it is
/// proof enough. 60 random bits.
fn new_code() -> Result<String> {
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).map_err(problem)?;
    let letters: Vec<char> = bytes
        .iter()
        .map(|b| LETTERS[usize::from(b % 32)] as char)
        .collect();
    let groups: Vec<String> = letters.chunks(4).map(String::from_iter).collect();
    Ok(groups.join("-"))
}

/// The same code, however it was typed.
fn plain(code: &str) -> Result<String> {
    let letters = code.chars().filter(|c| !c.is_whitespace() && *c != '-');
    let plain: String = letters
        .map(|c| match c.to_ascii_uppercase() {
            'O' => '0',
            'I' | 'L' => '1',
            c => c,
        })
        .collect();
    let known = plain.bytes().all(|b| LETTERS.contains(&b));
    if plain.len() != 12 || !known {
        return Err(Error::Invalid(
            "a code has 12 letters and digits, such as 7KQM-4XPD-9RTV".into(),
        ));
    }
    Ok(plain)
}

/// Both computers work this out from the code, which is how one finds the
/// other, and knows that it is the right one.
fn meeting_key(code: &str) -> SecretKey {
    SecretKey::from_bytes(&Sha256::digest(format!("portable meeting {code}")).into())
}

/// Shows that `joiner` knows the code. Finding the other computer doesn't,
/// since whoever helps with that could do it too.
fn proof(code: &str, joiner: &EndpointId) -> String {
    hex(&Sha256::digest(format!("portable proof {code} {joiner}")))
}

#[derive(Serialize, Deserialize)]
struct Knock {
    name: String,
    proof: String,
}

#[derive(Serialize, Deserialize)]
struct Welcome {
    id: String,
    name: String,
}

/// A code on show, for one other computer.
#[derive(Clone)]
pub struct Invite {
    pub code: String,
    pub until: SystemTime,
    stop: CancellationToken,
}

impl Invite {
    pub fn stop(&self) {
        self.stop.cancel();
    }

    pub fn open(&self) -> bool {
        !self.stop.is_cancelled() && self.until > SystemTime::now()
    }
}

/// Waits for another computer to show that it knows the code.
pub async fn invite(p: &Portable) -> Result<Invite> {
    let code = new_code()?;
    let secret = plain(&code)?;
    let meeting = bind(p, meeting_key(&secret), &[JOIN]).await?;
    let invite = Invite {
        code,
        until: SystemTime::now() + INVITE,
        stop: CancellationToken::new(),
    };
    let (p, stop) = (p.clone(), invite.stop.clone());
    tokio::spawn(async move {
        let waiting = async {
            // Anyone can knock, so give up when someone seems to be guessing.
            for _ in 0..20 {
                let Some(incoming) = meeting.accept().await else {
                    return;
                };
                let Ok(accepting) = incoming.accept() else {
                    continue;
                };
                if let Ok(Ok(connection)) = timeout(TO_CONNECT, accepting).await
                    && welcome(&p, &secret, &connection).await.is_ok()
                {
                    return;
                }
            }
        };
        tokio::select! {
            _ = waiting => {}
            _ = tokio::time::sleep(INVITE) => {}
            _ = stop.cancelled() => {}
        }
        stop.cancel();
        meeting.close().await;
        p.sync.wake.notify_one();
    });
    Ok(invite)
}

async fn welcome(p: &Portable, code: &str, connection: &Connection) -> Result<()> {
    let streams = timeout(PATIENCE, connection.accept_bi()).await;
    let (mut to, mut from) = streams.map_err(problem)?.map_err(problem)?;
    let knock: Knock = read(&mut from, 4096).await?;
    let joiner = connection.remote_id();
    let expected = proof(code, &joiner);
    if !bool::from(subtle::ConstantTimeEq::ct_eq(
        knock.proof.as_bytes(),
        expected.as_bytes(),
    )) {
        connection.close(UNKNOWN.into(), b"wrong code");
        return Err(Error::Invalid("wrong code".into()));
    }
    let me = identity(&p.store)?.public().to_string();
    p.store
        .write(|tx| super::log::add_computer(tx, &me, &joiner.to_string(), &knock.name))?;
    let name = p.sync.name.to_string();
    write(&mut to, &Welcome { id: me, name }).await?;
    let _ = timeout(Duration::from_secs(5), connection.closed()).await;
    Ok(())
}

/// Joins the computer that is showing a code, and any others it has.
pub async fn join(p: &Portable, code: &str) -> Result<()> {
    let secret = plain(code)?;
    let endpoint = endpoint(p).await?;
    let meeting = meeting_key(&secret).public();
    // The code may have only just gone on show.
    let finding = async {
        loop {
            if let Ok(connection) = endpoint.connect(meeting, JOIN).await {
                return connection;
            }
            tokio::time::sleep(Duration::from_secs(1)).await;
        }
    };
    let connection = timeout(Duration::from_secs(20), finding)
        .await
        .map_err(|_| {
            Error::Invalid(
                "No computer was found with that code. Check the code, that it is still showing, \
                 and that both computers are online."
                    .into(),
            )
        })?;
    let (mut to, mut from) = connection.open_bi().await.map_err(problem)?;
    let knock = Knock {
        name: p.sync.name.to_string(),
        proof: proof(&secret, &endpoint.id()),
    };
    write(&mut to, &knock).await?;
    let welcome: Welcome = read(&mut from, 4096).await?;
    let me = endpoint.id().to_string();
    p.store
        .write(|tx| super::log::add_computer(tx, &me, &welcome.id, &welcome.name))?;
    connection.close(0u32.into(), b"done");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_can_be_typed_in_any_style() {
        let code = new_code().unwrap();
        assert_eq!(code.len(), 14);
        let same = code.to_lowercase().replace('-', " ").replace('0', "o");
        assert_eq!(plain(&same).unwrap(), plain(&code).unwrap());
        assert_ne!(new_code().unwrap(), code);
        for wrong in ["", "7KQM", "7KQM-4XPD-9RTU", "7KQM-4XPD-9RTVX"] {
            assert!(plain(wrong).is_err(), "{wrong}");
        }
    }
}

//! Connections to tool servers. Each is made when first needed and shared by
//! every app, then dropped once nobody has used it for a while.

use super::{
    How,
    icon::{self, Icons},
    note, note_signed_out,
    sign_in::{self, Attempts},
};
use crate::{operation::Portable, programs, store::Store};
use futures::future::join_all;
use rmcp::{
    ClientHandler, RoleClient, ServiceExt,
    model::{ClientCapabilities, ClientConfig, Implementation, Tool},
    service::{ClientInitializeError, NotificationContext, Peer, RunningService},
    transport::{
        StreamableHttpClientTransport, TokioChildProcess,
        streamable_http_client::StreamableHttpClientTransportConfig,
    },
};
use std::{
    collections::HashMap,
    process::Stdio,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};
use tokio::io::AsyncReadExt;

/// Long enough for `npx` and the like to download a server first.
const PATIENCE: Duration = Duration::from_secs(120);
const IDLE: Duration = Duration::from_secs(30 * 60);
/// How much of what a program prints is kept, to explain why it failed.
const KEPT: usize = 2_000;
type Result<T> = std::result::Result<T, Failure>;

/// What went wrong, in words for the user or their AI.
#[derive(Debug, thiserror::Error)]
pub enum Failure {
    /// With what the server said about how to sign in.
    #[error("the user has to sign in first, on the Tools page in Portable")]
    SignedOut(Option<String>),
    #[error("{0}")]
    Other(String),
}

impl<T: Into<String>> From<T> for Failure {
    fn from(why: T) -> Self {
        Self::Other(why.into())
    }
}

/// What there is now.
#[derive(Clone, Default)]
pub struct Running {
    connections: Arc<Mutex<HashMap<String, Slot>>>,
    pub(super) attempts: Attempts,
}

/// Held while connecting, so that two apps in a hurry share one connection.
type Slot = Arc<tokio::sync::Mutex<Option<Arc<Connection>>>>;

pub struct Connection {
    service: RunningService<RoleClient, Client>,
    printed: Printed,
    used: Mutex<Instant>,
}

impl Running {
    fn slots(&self) -> MutexGuard<'_, HashMap<String, Slot>> {
        self.connections.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn slot(&self, id: &str) -> Slot {
        self.slots().entry(id.into()).or_default().clone()
    }

    pub async fn get(&self, p: &Portable, id: &str, how: &How) -> Result<Arc<Connection>> {
        let slot = self.slot(id);
        let mut slot = slot.lock().await;
        if let Some(connection) = &*slot
            && !connection.service.is_closed()
        {
            *connection.used() = Instant::now();
            return Ok(connection.clone());
        }
        let opened = open(p, id, how).await;
        match &opened {
            Ok((_, tools)) => note(&p.store, id, Ok(tools.clone())),
            Err(Failure::SignedOut(_)) => note_signed_out(&p.store, id),
            Err(Failure::Other(why)) => note(&p.store, id, Err(why.clone())),
        }
        .map_err(|e| e.to_string())?;
        let connection = Arc::new(opened?.0);
        if Icons::load(&p.store).is_ok_and(|icons| !icons.looked(id)) {
            icon::look(&p.store, id, how, connection.peer().peer_info());
        }
        *slot = Some(connection.clone());
        Ok(connection)
    }

    /// Which servers there are connections to.
    pub fn open(&self) -> Vec<String> {
        self.slots().keys().cloned().collect()
    }

    pub async fn keep(&self, id: &str, connection: Connection) {
        *self.slot(id).lock().await = Some(Arc::new(connection));
    }

    pub async fn stop(&self, id: &str) {
        let slot = self.slots().remove(id);
        if let Some(slot) = slot
            && let Some(connection) = slot.lock().await.take()
        {
            connection.close().await;
        }
    }

    /// Anything still waiting for an answer gets an error instead.
    pub async fn stop_all(&self) {
        let ids = self.open();
        join_all(ids.iter().map(|id| self.stop(id))).await;
    }
}

/// Runs for as long as Portable does.
pub async fn stop_unused(running: Running) {
    loop {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let slots: Vec<_> = running.slots().values().cloned().collect();
        for slot in slots {
            // One that is busy connecting is in use.
            let Ok(mut slot) = slot.try_lock() else {
                continue;
            };
            let unused = |c: &Arc<Connection>| {
                // Any other copy belongs to a call that is still going.
                Arc::strong_count(c) == 1 && c.used().elapsed() > IDLE
            };
            if slot.as_ref().is_some_and(unused)
                && let Some(connection) = slot.take()
            {
                connection.close().await;
            }
        }
    }
}

impl Connection {
    pub fn peer(&self) -> &Peer<RoleClient> {
        self.service.peer()
    }

    fn used(&self) -> MutexGuard<'_, Instant> {
        self.used.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Adds whatever the program said about it.
    pub fn explain(&self, error: &str) -> String {
        explain(error, &self.printed)
    }

    async fn close(&self) {
        self.service.cancellation_token().cancel();
        // A program gets a few seconds to finish before it is stopped.
        let closed = async {
            while !self.service.peer().is_transport_closed() {
                tokio::time::sleep(Duration::from_millis(20)).await;
            }
        };
        let _ = tokio::time::timeout(Duration::from_secs(8), closed).await;
    }
}

type Printed = Arc<Mutex<String>>;

fn explain(error: &str, printed: &Printed) -> String {
    let printed = printed.lock().unwrap_or_else(|e| e.into_inner());
    match printed.trim() {
        "" => error.into(),
        text => format!("{error}. It printed:\n{text}"),
    }
}

/// Portable as other servers see it. It leaves out sampling and the like, as
/// it can't tell which app would have to answer.
pub struct Client {
    store: Arc<Store>,
    id: String,
}

impl ClientHandler for Client {
    fn get_info(&self) -> ClientConfig {
        ClientConfig::new(
            ClientCapabilities::default(),
            Implementation::new("portable", env!("CARGO_PKG_VERSION")),
        )
    }

    async fn on_tool_list_changed(&self, context: NotificationContext<RoleClient>) {
        let (store, id) = (self.store.clone(), self.id.clone());
        tokio::spawn(async move {
            if let Ok(tools) = tools(&context.peer).await {
                let _ = note(&store, &id, Ok(tools));
            }
        });
    }
}

async fn tools(peer: &Peer<RoleClient>) -> Result<Vec<Tool>> {
    let mut tools = peer.list_all_tools().await.map_err(|e| e.to_string())?;
    for tool in &mut tools {
        // These point at other things the server has, which apps can't reach.
        tool.meta = None;
        tool.icons = None;
    }
    Ok(tools)
}

/// Connects, and asks what tools there are.
pub async fn open(p: &Portable, id: &str, how: &How) -> Result<(Connection, Vec<Tool>)> {
    let client = Client {
        store: p.store.clone(),
        id: id.into(),
    };
    let printed = Printed::default();
    let connecting = async {
        let service = match how {
            How::Program { .. } => {
                programs::ready().await;
                let (transport, stderr) = start(p, how)?;
                if let Some(stderr) = stderr {
                    tokio::spawn(keep_printed(stderr, printed.clone()));
                }
                client.serve(transport).await
            }
            How::Web { url, headers } => {
                let mut config = StreamableHttpClientTransportConfig::with_uri(url.as_str());
                config.custom_headers = headers
                    .iter()
                    .map(|(name, value)| Some((name.parse().ok()?, value.parse().ok()?)))
                    .collect::<Option<_>>()
                    .ok_or("a header has characters that aren't allowed")?;
                match sign_in::client(p, id, how).await? {
                    Some(signed_in) => {
                        let transport =
                            StreamableHttpClientTransport::with_client(signed_in, config);
                        client.serve(transport).await
                    }
                    None => {
                        let transport = StreamableHttpClientTransport::from_config(config);
                        client.serve(transport).await
                    }
                }
            }
        };
        let service = service.map_err(|e| {
            if matches!(e, ClientInitializeError::ConnectionClosed(_)) {
                Failure::from("it stopped before it was ready")
            } else if e.is_authorization_required() {
                Failure::SignedOut(e.auth_challenge().map(Into::into))
            } else {
                let e = anyhow::Error::from(e);
                e.root_cause().to_string().into()
            }
        })?;
        let tools = tools(service.peer()).await?;
        Result::Ok((service, tools))
    };
    let result: Result<_> = match tokio::time::timeout(PATIENCE, connecting).await {
        Ok(result) => result,
        Err(_) => Err("it didn't answer within two minutes".into()),
    };
    match result {
        Ok((service, tools)) => Ok((
            Connection {
                service,
                printed,
                used: Mutex::new(Instant::now()),
            },
            tools,
        )),
        Err(Failure::SignedOut(challenge)) => Err(Failure::SignedOut(challenge)),
        Err(Failure::Other(e)) => {
            // What it printed on the way out may still be arriving.
            tokio::time::sleep(Duration::from_millis(100)).await;
            Err(explain(&e, &printed).into())
        }
    }
}

fn start(
    p: &Portable,
    how: &How,
) -> Result<(TokioChildProcess, Option<tokio::process::ChildStderr>)> {
    let How::Program {
        command: program,
        args,
        env,
        folder,
    } = how
    else {
        unreachable!("only for programs")
    };
    if programs::find(program).is_none() {
        return Err(format!("\"{program}\" isn't installed on this computer").into());
    }
    let ours = p.home.join("tools");
    let mut command = programs::command(program, folder.as_deref().unwrap_or(&ours))
        .map_err(|e| format!("{e:#}"))?;
    command.args(args).envs(env);
    #[cfg_attr(not(windows), allow(unused_mut))]
    let mut command =
        rmcp::transport::child_process::process_wrap::tokio::CommandWrap::from(command);
    // Running it as a group resets this, unless it is asked for this way.
    #[cfg(windows)]
    command.wrap(
        rmcp::transport::child_process::process_wrap::tokio::CreationFlags(programs::NO_WINDOW),
    );
    TokioChildProcess::builder(command)
        .stderr(Stdio::piped())
        .spawn()
        .map_err(|e| format!("couldn't start it: {e}").into())
}

/// It has to be read either way, or the program would stop once it backs up.
async fn keep_printed(mut stderr: tokio::process::ChildStderr, printed: Printed) {
    let mut buffer = [0; 4096];
    while let Ok(n @ 1..) = stderr.read(&mut buffer).await {
        let mut kept = printed.lock().unwrap_or_else(|e| e.into_inner());
        kept.push_str(&String::from_utf8_lossy(&buffer[..n]));
        let extra = kept.len().saturating_sub(KEPT);
        let extra = kept.ceil_char_boundary(extra);
        kept.drain(..extra);
    }
}

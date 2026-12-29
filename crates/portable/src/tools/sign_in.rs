//! Signing in to servers on the web, in the user's own browser (OAuth). They
//! come back to an address of ours, which finishes the job.

use super::{How, Servers, connection::Failure, known, note, update};
use crate::{operation::Portable, sync, text};
use reqwest::{Url, redirect::Policy};
use rmcp::transport::{
    AuthClient,
    auth::{
        AuthError, AuthorizationManager, CredentialRefreshGuard, CredentialStore,
        InMemoryCredentialStore, OAuthClientConfig, StoredCredentials,
    },
};
use serde::{Deserialize, Serialize};
use std::{
    collections::HashMap,
    sync::{Arc, Mutex},
    time::{Duration, Instant},
};

/// Where browsers come back to.
pub const PATH: &str = "/signed-in";
/// The public page that says who Portable is, `sites/id`. Services
/// that let in apps by such a page know Portable by this address, so it can
/// never change.
const ID_PAGE: &str = "https://id.useportable.app/client.json";
/// Long enough to find a password, or make an account.
const LIFETIME: Duration = Duration::from_secs(30 * 60);
type Result<T> = std::result::Result<T, String>;

/// What a server gave us to prove that the user signed in.
#[derive(Clone, Default, Serialize, Deserialize)]
pub struct Pass {
    credentials: Option<StoredCredentials>,
    /// Some servers give Portable itself a secret as well.
    secret: Option<String>,
}

impl PartialEq for Pass {
    fn eq(&self, other: &Self) -> bool {
        serde_json::to_value(self).ok() == serde_json::to_value(other).ok()
    }
}

/// How a service knows an app that the user made there.
#[derive(Clone, PartialEq, Serialize, Deserialize)]
pub struct OwnApp {
    /// What else it can be used for: the company, or just the one address.
    pub family: String,
    pub id: String,
    pub secret: Option<String>,
}

/// Sign-ins that have begun, by the secret their browser has to come back with.
#[derive(Clone, Default)]
pub struct Attempts(Arc<Mutex<HashMap<String, Attempt>>>);

/// Everything needed to finish, once we know which server it is for.
pub struct Attempt {
    server: String,
    manager: AuthorizationManager,
    received: InMemoryCredentialStore,
    secret: Option<String>,
    began: Instant,
    /// Where the user signs in.
    pub url: String,
}

/// Our address for that, which some services have to be told beforehand.
pub fn back(p: &Portable) -> String {
    format!("http://127.0.0.1:{}{PATH}", p.port)
}

/// Finds out how to sign in to a server, and introduces Portable to it, unless
/// the user has made an app for that.
pub async fn prepare(
    p: &Portable,
    address: &str,
    challenge: Option<&str>,
    own: Option<&OwnApp>,
) -> Result<Attempt> {
    let no_way = "it needs a key, and doesn't let people sign in from Portable. If it gives \
                  out API keys, add one";
    let work = async {
        let received = InMemoryCredentialStore::new();
        let mut manager = AuthorizationManager::new(address).await?;
        manager.set_credential_store(received.clone());
        let found = manager.resolve_metadata_from_challenge(challenge).await?;
        let pages = "client_id_metadata_document_supported";
        let reads_pages = found.metadata.additional_fields.get(pages) == Some(&true.into());
        manager.set_metadata(found.metadata);
        // Some list everything there is, which is more than they need.
        let enough = known().into_iter().find(|k| k.url == address);
        let scopes = match enough {
            Some(known) if !known.scopes.is_empty() => known.scopes,
            _ => manager.select_initial_scopes(&[]).await,
        };
        let scopes: Vec<&str> = scopes.iter().map(String::as_str).collect();
        let us = match own {
            Some(own) => {
                let mut us = OAuthClientConfig::new(&own.id, back(p));
                us.client_secret = own.secret.clone();
                manager.configure_client(us.clone())?;
                us
            }
            // They can then tell the user that it is Portable who asks.
            None if reads_pages && id_page_is_up().await => {
                let us = OAuthClientConfig::new(ID_PAGE, back(p));
                manager.configure_client(us.clone())?;
                us
            }
            None => {
                let name = "Portable";
                manager.register_client(name, &back(p), &scopes).await?
            }
        };
        let mut url = manager.get_authorization_url(&scopes).await?;
        // Google's own way of asking for more than an hour.
        if url.starts_with("https://accounts.google.com/") {
            url += "&access_type=offline&prompt=consent";
        }
        Ok(Attempt {
            server: String::new(),
            manager,
            received,
            secret: us.client_secret,
            began: Instant::now(),
            url,
        })
    };
    let attempt = match tokio::time::timeout(Duration::from_secs(60), work).await {
        Ok(attempt) => attempt.map_err(|e: AuthError| match e {
            AuthError::RegistrationFailed(_) | AuthError::NoAuthorizationSupport => no_way.into(),
            e => format!(
                "couldn't start signing in: {}",
                text::short(&e.to_string(), 300)
            ),
        })?,
        Err(_) => return Err("it took too long to say how to sign in".into()),
    };
    // The page turns this into a link, so it must be nothing but a web address.
    match Url::parse(&attempt.url) {
        Ok(url) if matches!(url.scheme(), "https" | "http") => Ok(attempt),
        _ => Err("it gave an address for signing in that isn't one".into()),
    }
}

/// Services have to read it, so without it we register with them instead.
async fn id_page_is_up() -> bool {
    if cfg!(test) {
        return true;
    }
    let work = async { reqwest::get(ID_PAGE).await?.error_for_status() };
    let answer = tokio::time::timeout(Duration::from_secs(5), work).await;
    matches!(answer, Ok(Ok(_)))
}

impl Attempts {
    /// Waits for the browser to come back. Any earlier attempt no longer counts.
    pub fn expect(&self, server: &str, mut attempt: Attempt) -> String {
        attempt.server = server.into();
        let url = attempt.url.clone();
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.retain(|_, a| a.server != server && a.began.elapsed() < LIFETIME);
        if let Some(state) = parameter(&url, "state") {
            all.insert(state, attempt);
        }
        url
    }

    fn take(&self, state: &str) -> Option<Attempt> {
        let mut all = self.0.lock().unwrap_or_else(|e| e.into_inner());
        all.remove(state).filter(|a| a.began.elapsed() < LIFETIME)
    }
}

fn parameter(url: &str, name: &str) -> Option<String> {
    let url = Url::parse(url).ok()?;
    let mut pairs = url.query_pairs();
    pairs.find(|(k, _)| k == name).map(|(_, v)| v.into())
}

/// The browser is back. Whether the user is now signed in; if not, the page
/// says why.
pub async fn finish(p: &Portable, query: &str) -> bool {
    let url = format!("{}?{query}", back(p));
    // Without this, anyone could send a browser here.
    let attempt = parameter(&url, "state").and_then(|s| p.tools.attempts.take(&s));
    let Some(attempt) = attempt else {
        return false;
    };
    let id = attempt.server.clone();
    match complete(p, &url, attempt).await {
        // Failing to connect is told apart from failing to sign in.
        Ok(()) => super::refresh(p, &id).await.is_ok(),
        Err(why) => {
            let _ = note(&p.store, &id, Err(format!("signing in didn't work: {why}")));
            false
        }
    }
}

async fn complete(p: &Portable, url: &str, attempt: Attempt) -> Result<()> {
    if let Some(error) = parameter(url, "error") {
        return Err(match parameter(url, "error_description") {
            _ if error == "access_denied" => "it was cancelled".into(),
            Some(why) => text::short(&why, 300),
            None => text::short(&error, 300),
        });
    }
    let code = parameter(url, "code").ok_or("the server didn't confirm it")?;
    let state = parameter(url, "state").unwrap_or_default();
    let issuer = parameter(url, "iss");
    let exchange =
        attempt
            .manager
            .exchange_code_for_token_with_issuer(&code, &state, issuer.as_deref());
    match tokio::time::timeout(Duration::from_secs(60), exchange).await {
        Ok(done) => done.map_err(|e| text::short(&e.to_string(), 300))?,
        Err(_) => return Err("the server took too long".into()),
    };
    let credentials = attempt.received.load().await;
    let pass = Pass {
        credentials: credentials.map_err(|e| e.to_string())?,
        secret: attempt.secret,
    };
    update(&p.store, |servers| {
        let server = servers.get(&attempt.server)?;
        server.pass = Some(pass);
        server.signed_out = false;
        Ok(())
    })
    .map_err(|e| e.to_string())
}

/// Keeps a pass up to date in the database, as servers replace them often, and
/// on the user's other computers. Many servers take each only once to renew
/// it, and end the sign-in if they see it again. So computers take turns,
/// starting from the newest one.
struct Kept {
    p: Portable,
    id: String,
}

fn broken(e: impl ToString) -> AuthError {
    AuthError::CredentialStoreError(e.to_string())
}

#[async_trait::async_trait]
impl CredentialStore for Kept {
    async fn load(&self) -> std::result::Result<Option<StoredCredentials>, AuthError> {
        let mut servers = Servers::load(&self.p.store).map_err(broken)?;
        let pass = servers.get(&self.id).ok().and_then(|s| s.pass.take());
        Ok(pass.and_then(|p| p.credentials))
    }

    async fn save(&self, credentials: StoredCredentials) -> std::result::Result<(), AuthError> {
        self.set(Some(credentials))?;
        // Before anyone else has a turn.
        sync::pass_on(&self.p).await;
        Ok(())
    }

    async fn clear(&self) -> std::result::Result<(), AuthError> {
        self.set(None)
    }

    async fn acquire_refresh_guard(
        &self,
    ) -> std::result::Result<Option<CredentialRefreshGuard>, AuthError> {
        let mut servers = Servers::load(&self.p.store).map_err(broken)?;
        let Ok(server) = servers.get(&self.id) else {
            return Ok(None);
        };
        let turn = sync::turn(&self.p, &server.uid).await;
        Ok(Some(CredentialRefreshGuard::new(turn)))
    }
}

impl Kept {
    fn set(&self, credentials: Option<StoredCredentials>) -> std::result::Result<(), AuthError> {
        update(&self.p.store, |servers| {
            // It may have been removed meanwhile.
            if let Ok(server) = servers.get(&self.id) {
                server.pass.get_or_insert_default().credentials = credentials;
            }
            Ok(())
        })
        .map_err(broken)
    }
}

/// A way to reach a server as the user, if they have signed in to it.
pub async fn client(
    p: &Portable,
    id: &str,
    how: &How,
) -> std::result::Result<Option<AuthClient<reqwest::Client>>, Failure> {
    let How::Web { url, .. } = how else {
        return Ok(None);
    };
    let mut servers = Servers::load(&p.store).map_err(|e| e.to_string())?;
    let Ok(server) = servers.get(id) else {
        return Ok(None);
    };
    // Some of these answer anyone, but then do nothing.
    let must = server.own.is_some();
    let Some(pass) = server.pass.take() else {
        return if must {
            Err(Failure::SignedOut(None))
        } else {
            Ok(None)
        };
    };
    let connect = async {
        let mut manager = AuthorizationManager::new(url.as_str()).await?;
        manager.set_credential_store(Kept {
            p: p.clone(),
            id: id.into(),
        });
        if !manager.initialize_from_store().await? {
            return Ok(None);
        }
        if let (Some(secret), Some(credentials)) = (pass.secret, pass.credentials) {
            let us = OAuthClientConfig::new(credentials.client_id, back(p));
            manager.configure_client(us.with_client_secret(secret))?;
        }
        let http = reqwest::Client::builder().redirect(same_site()).build()?;
        Ok(Some(AuthClient::new(http, manager)))
    };
    match connect.await.map_err(|e: AuthError| e.to_string())? {
        None if must => Err(Failure::SignedOut(None)),
        client => Ok(client),
    }
}

/// Elsewhere has no business with the user's pass.
fn same_site() -> Policy {
    Policy::custom(|attempt| {
        let keeps_body = matches!(attempt.status().as_u16(), 307 | 308);
        let from = attempt.previous().last().map(Url::origin);
        if keeps_body && attempt.previous().len() < 10 && from == Some(attempt.url().origin()) {
            attempt.follow()
        } else {
            attempt.stop()
        }
    })
}

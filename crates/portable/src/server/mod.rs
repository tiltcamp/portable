//! The one long-running process. It alone opens the database.

mod mcp;
pub mod web;

use crate::{
    access::Caller,
    dream,
    error::{Error, Result},
    home::{self, Address},
    key,
    operation::{self, Portable},
    programs, sync, tools,
};
use anyhow::Context;
use axum::{
    Extension, Json, Router,
    body::Bytes,
    extract::{Path as UrlPath, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, header},
    middleware::{Next, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use serde_json::{Value, json};
use std::{io::Write, net::Ipv4Addr, path::Path, sync::Arc};
use subtle::ConstantTimeEq;

#[derive(Clone)]
struct Server {
    portable: Portable,
    owner_token: Arc<str>,
}

#[tokio::main]
pub async fn serve(home: &Path, port: u16, passphrase_file: Option<&Path>) -> anyhow::Result<()> {
    // The same encryption as the desktop app, for every connection made here.
    #[allow(deprecated, reason = "the updater uses it too, and one is enough")]
    let ring = rustls::crypto::ring::default_provider();
    let _ = ring.install_default();
    let _lock = home::lock(home)?;
    let store = Arc::new(key::open_store(home, passphrase_file)?);
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .await
        .with_context(|| format!("port {port} is unavailable"))?;
    let port = listener.local_addr()?.port();
    let address = Address::new(port)?;

    let portable = Portable {
        store,
        home: home.into(),
        port,
        sessions: Arc::default(),
        dreaming: Default::default(),
        tools: Default::default(),
        sync: Default::default(),
    };
    let tools = portable.tools.clone();
    let server = Server {
        portable: portable.clone(),
        owner_token: address.owner_token.as_str().into(),
    };
    // Takes a while, so it is better done before anyone is waiting.
    tokio::spawn(programs::ready());
    let watching = tokio::spawn(dream::watch(portable.clone()));
    tools::prepare_shared(&portable.store)?;
    let syncing = tokio::spawn(sync::watch(portable.clone()));
    tools::close_activity(&portable.store)?;
    let idling = tokio::spawn(tools::stop_unused(tools.clone()));
    let router = Router::new()
        .route("/api/v1/status", get(status))
        .route("/api/v1/{feature}/{action}", post(operation))
        .nest_service("/mcp", mcp::service(portable))
        // Added last so it wraps every route, including unknown ones.
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(from_fn_with_state(server.clone(), guard))
        .with_state(server);

    address.publish(home)?;
    // Whoever started us may not be reading, so failing to print is fine.
    let mut out = std::io::stdout();
    let _ = writeln!(out, "Portable is running at http://127.0.0.1:{port}");
    let _ = writeln!(out, "Run `portable open` to see your memories.");
    let result = axum::serve(listener, router)
        .with_graceful_shutdown(async move {
            shutdown().await;
            // Or a tool that takes its time would keep us from stopping.
            tools.stop_all().await;
        })
        .await;
    watching.abort();
    syncing.abort();
    idling.abort();
    Address::remove(home);
    web::forget_launch(home);
    Ok(result?)
}

async fn shutdown() {
    let interrupt = tokio::signal::ctrl_c();
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        if let Ok(mut terminate) = signal(SignalKind::terminate()) {
            tokio::select! { _ = interrupt => {}, _ = terminate.recv() => {} }
            return;
        }
    }
    let _ = interrupt.await;
}

/// Every request passes through here before anything else sees it.
async fn guard(State(server): State<Server>, request: Request, next: Next) -> Response {
    let mut response = match admit(&server, request).await {
        Ok(request) => next.run(request).await,
        Err(response) => response,
    };
    web::harden(&mut response);
    response
}

/// Attaches the caller's identity, or answers the request right away.
async fn admit(server: &Server, mut request: Request) -> std::result::Result<Request, Response> {
    let portable = &server.portable;
    let headers = request.headers();
    let path = request.uri().path();
    // A website can point its own domain at 127.0.0.1 (DNS rebinding), but it
    // can't make the browser send our Host or hide its Origin.
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default();
    let ours = [
        format!("127.0.0.1:{}", portable.port),
        format!("localhost:{}", portable.port),
    ];
    // Our own page may load its files and call the API. No page needs MCP.
    let origin_ok = headers.get(header::ORIGIN).is_none_or(|origin| {
        !path.starts_with("/mcp") && origin.as_bytes() == format!("http://{host}").as_bytes()
    });
    if !ours.iter().any(|h| h == host) || !origin_ok {
        return Err(failure(
            StatusCode::FORBIDDEN,
            "requests from other sites are not allowed",
        ));
    }

    // The page itself holds nothing private, and loads before signing in.
    if request.method() == Method::GET
        && let Some(file) = web::file(path)
    {
        return Err(file);
    }
    // A browser on its way back from signing in to a tool server.
    if request.method() == Method::GET && path == tools::SIGNED_IN {
        let query = request.uri().query().unwrap_or_default();
        return Err(web::signed_in(tools::finish_sign_in(portable, query).await));
    }
    if request.method() == Method::POST && path == "/api/v1/session" {
        return Err(sign_in(portable, headers));
    }

    let Some(token) = bearer(headers).map(str::to_owned) else {
        return Err(unauthorized());
    };
    let caller = if bool::from(token.as_bytes().ct_eq(server.owner_token.as_bytes()))
        || portable.sessions.valid(&token)
    {
        Caller::owner()
    } else {
        let store = portable.store.clone();
        match tokio::task::spawn_blocking(move || store.authenticate(&token)).await {
            Ok(Ok(Some(caller))) => caller,
            Ok(Ok(None)) => return Err(unauthorized()),
            _ => {
                let status = StatusCode::INTERNAL_SERVER_ERROR;
                return Err(failure(status, "could not check credentials"));
            }
        }
    };
    request.extensions_mut().insert(caller);
    Ok(request)
}

/// The single-use code arrives where a token normally would.
fn sign_in(portable: &Portable, headers: &HeaderMap) -> Response {
    match bearer(headers).map(|code| portable.sessions.redeem(code)) {
        Some(Ok(Some(token))) => {
            web::forget_launch(&portable.home);
            Json(json!({ "token": token })).into_response()
        }
        Some(Err(_)) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "could not start a session",
        ),
        _ => unauthorized(),
    }
}

fn bearer(headers: &HeaderMap) -> Option<&str> {
    let (scheme, token) = headers
        .get(header::AUTHORIZATION)?
        .to_str()
        .ok()?
        .split_once(' ')?;
    scheme
        .eq_ignore_ascii_case("bearer")
        .then_some(token.trim())
}

fn failure(status: StatusCode, message: &str) -> Response {
    (
        status,
        Json(json!({ "error": { "code": "refused", "message": message } })),
    )
        .into_response()
}

fn unauthorized() -> Response {
    let mut response = failure(
        StatusCode::UNAUTHORIZED,
        "missing, unknown or revoked token",
    );
    response
        .headers_mut()
        .insert(header::WWW_AUTHENTICATE, HeaderValue::from_static("Bearer"));
    response
}

async fn status() -> Json<Value> {
    Json(json!({
        "version": env!("CARGO_PKG_VERSION"),
        // Apps that launch `portable connect` need to know where it is.
        "program": std::env::current_exe().ok(),
    }))
}

async fn operation(
    State(server): State<Server>,
    UrlPath((feature, action)): UrlPath<(String, String)>,
    Extension(caller): Extension<Caller>,
    input: Bytes,
) -> Response {
    let run = async || -> Result<Value> {
        let op = operation::find(&format!("{feature}.{action}"))
            .ok_or_else(|| Error::NotFound("operation".into()))?;
        let input = serde_json::from_slice(&input).map_err(|e| Error::Invalid(e.to_string()))?;
        op.run(&server.portable, &caller, input).await
    };
    match run().await {
        Ok(value) => Json(value).into_response(),
        Err(e) => (e.status(), Json(e.to_json())).into_response(),
    }
}

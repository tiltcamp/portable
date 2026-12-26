//! The one long-running process. It alone opens the database.

use crate::{
    ai,
    dreaming::Dreaming,
    mcp, runtime,
    runtime::Runtime,
    setup, vault,
    web::{self, Sessions},
};
use anyhow::{Context, Result};
use axum::{
    Json, Router,
    extract::{Path as UrlPath, Request, State},
    http::{HeaderMap, HeaderValue, Method, StatusCode, Uri, header},
    middleware::{Next, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use portable_core::{Caller, Error, Scope, Store, ops, ops::Operation};
use serde_json::{Value, json};
use std::{io::Write, net::Ipv4Addr, path::Path, sync::Arc};
use subtle::ConstantTimeEq;

#[derive(Clone)]
struct App {
    store: Arc<Store>,
    owner_token: Arc<str>,
    sessions: Arc<Sessions>,
    home: Arc<Path>,
    port: u16,
    dreaming: Dreaming,
}

#[tokio::main]
pub async fn serve(home: &Path, port: u16, passphrase_file: Option<&Path>) -> Result<()> {
    let _lock = runtime::lock(home)?;
    let store = Arc::new(vault::open_store(home, passphrase_file)?);
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .await
        .with_context(|| format!("port {port} is unavailable"))?;
    let port = listener.local_addr()?.port();
    let runtime = Runtime::new(port)?;

    let app = App {
        store: store.clone(),
        owner_token: runtime.owner_token.as_str().into(),
        sessions: Arc::default(),
        dreaming: Dreaming::new(store.clone(), home.into()),
        home: home.into(),
        port,
    };
    let watching = tokio::spawn(app.dreaming.clone().watch());
    let router = Router::new()
        .route("/api/v1/status", get(status))
        .route("/api/v1/session/code", post(issue_code))
        .route("/api/v1/app/{action}", post(connect_app))
        .route("/api/v1/ai/{action}", post(think))
        .route("/api/v1/dreaming/{action}", post(think))
        .route("/api/v1/{resource}/{action}", post(operation))
        .nest_service("/mcp", mcp::service(store, port))
        // Added last so it wraps every route, including unknown ones.
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(from_fn_with_state(app.clone(), guard))
        .with_state(app);

    runtime.publish(home)?;
    // Whoever started us may not be reading, so failing to print is fine.
    let mut out = std::io::stdout();
    let _ = writeln!(out, "Portable is running at http://127.0.0.1:{port}");
    let _ = writeln!(out, "Run `portable open` to see your memories.");
    let result = axum::serve(listener, router)
        .with_graceful_shutdown(shutdown())
        .await;
    watching.abort();
    Runtime::remove(home);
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
async fn guard(State(app): State<App>, request: Request, next: Next) -> Response {
    let mut response = match admit(&app, request).await {
        Ok(request) => next.run(request).await,
        Err(response) => response,
    };
    web::harden(&mut response);
    response
}

/// Attaches the caller's identity, or answers the request right away.
async fn admit(app: &App, mut request: Request) -> Result<Request, Response> {
    let headers = request.headers();
    let path = request.uri().path();
    // A website can point its own domain at 127.0.0.1 (DNS rebinding), but it
    // can't make the browser send our Host or hide its Origin.
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default();
    let ours = [
        format!("127.0.0.1:{}", app.port),
        format!("localhost:{}", app.port),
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
    if request.method() == Method::POST && path == "/api/v1/session" {
        return Err(sign_in(app, headers));
    }

    let Some(token) = bearer(headers).map(str::to_owned) else {
        return Err(unauthorized());
    };
    let caller = if bool::from(token.as_bytes().ct_eq(app.owner_token.as_bytes()))
        || app.sessions.valid(&token)
    {
        Caller::owner()
    } else {
        let store = app.store.clone();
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
fn sign_in(app: &App, headers: &HeaderMap) -> Response {
    match bearer(headers).map(|code| app.sessions.redeem(code)) {
        Some(Ok(Some(token))) => {
            web::forget_launch(&app.home);
            Json(json!({ "token": token })).into_response()
        }
        Some(Err(_)) => failure(
            StatusCode::INTERNAL_SERVER_ERROR,
            "could not start a session",
        ),
        _ => unauthorized(),
    }
}

async fn issue_code(
    State(app): State<App>,
    axum::Extension(caller): axum::Extension<Caller>,
) -> Response {
    if let Err(e) = caller.require(Scope::Admin) {
        return (StatusCode::FORBIDDEN, Json(e.to_json())).into_response();
    }
    match app.sessions.issue_code() {
        Ok(code) => Json(json!({ "code": code })).into_response(),
        Err(_) => failure(StatusCode::INTERNAL_SERVER_ERROR, "could not create a code"),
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
    State(app): State<App>,
    UrlPath((resource, action)): UrlPath<(String, String)>,
    axum::Extension(caller): axum::Extension<Caller>,
    Json(input): Json<Value>,
) -> Response {
    let Some(op) = ops::find(&format!("{resource}.{action}")) else {
        return failure(StatusCode::NOT_FOUND, "unknown operation");
    };
    respond(run(app.store, op, caller, input).await)
}

/// Setting up the AI apps on this computer. Not a core operation, because it
/// changes their settings files rather than the database.
async fn connect_app(
    State(app): State<App>,
    UrlPath(action): UrlPath<String>,
    axum::Extension(caller): axum::Extension<Caller>,
    Json(input): Json<Value>,
) -> Response {
    let work = move || {
        caller.require(Scope::Admin)?;
        setup::Setup::new(&app.store, &app.home, app.port)?.run(&action, input)
    };
    match tokio::task::spawn_blocking(work).await {
        Ok(result) => respond(result),
        Err(panic) => std::panic::resume_unwind(panic.into_panic()),
    }
}

/// The AIs that Portable itself may use, and dreaming.
async fn think(
    State(app): State<App>,
    request: Uri,
    axum::Extension(caller): axum::Extension<Caller>,
    Json(input): Json<Value>,
) -> Response {
    fn parse<T: serde::de::DeserializeOwned>(input: Value) -> anyhow::Result<T> {
        Ok(serde_json::from_value(input)?)
    }
    #[derive(serde::Deserialize)]
    struct Automatic {
        automatic: bool,
    }
    #[derive(serde::Deserialize)]
    struct Which {
        provider: String,
    }
    if let Err(e) = caller.require(Scope::Admin) {
        return respond(Err(e));
    }
    let work = async {
        match request.path().trim_start_matches("/api/v1/") {
            "ai/list" => return ai::list(&app.store).await,
            "ai/accounts" => return ai::accounts(&app.home).await,
            "ai/models" => return ai::models(&app.store, parse(input)?).await,
            "ai/add" => ai::Allowed::add(&app.store, parse(input)?)?,
            "ai/remove" => ai::Allowed::remove(&app.store, &parse::<Which>(input)?.provider)?,
            "ai/arrange" => ai::Allowed::arrange(&app.store, parse(input)?)?,
            "dreaming/status" => {}
            "dreaming/configure" => app
                .dreaming
                .set_automatic(parse::<Automatic>(input)?.automatic)?,
            "dreaming/start" => app.dreaming.start()?,
            _ => return Err(Error::NotFound("operation".into()).into()),
        }
        app.dreaming.status()
    };
    respond(work.await.map_err(|e| {
        e.downcast()
            .unwrap_or_else(|e| Error::Invalid(format!("{e:#}")))
    }))
}

fn respond(result: Result<Value, Error>) -> Response {
    match result {
        Ok(value) => Json(value).into_response(),
        Err(e) => {
            let status = match e.code() {
                "invalid" => StatusCode::BAD_REQUEST,
                "not_found" => StatusCode::NOT_FOUND,
                "forbidden" => StatusCode::FORBIDDEN,
                "conflict" => StatusCode::CONFLICT,
                _ => StatusCode::INTERNAL_SERVER_ERROR,
            };
            (status, Json(e.to_json())).into_response()
        }
    }
}

/// Runs an operation off the async threads, since SQLite blocks.
pub async fn run(
    store: Arc<Store>,
    op: &'static Operation,
    caller: Caller,
    input: Value,
) -> Result<Value, Error> {
    match tokio::task::spawn_blocking(move || op.run(&store, &caller, input)).await {
        Ok(result) => result,
        Err(panic) => std::panic::resume_unwind(panic.into_panic()),
    }
}

//! The one long-running process. It alone opens the database.

use crate::{mcp, runtime, runtime::Runtime, vault};
use anyhow::{Context, Result};
use axum::{
    Json, Router,
    extract::{Path as UrlPath, Request, State},
    http::{HeaderMap, HeaderValue, StatusCode, header},
    middleware::{Next, from_fn_with_state},
    response::{IntoResponse, Response},
    routing::{get, post},
};
use portable_core::{Caller, Error, Store, ops, ops::Operation};
use serde_json::{Value, json};
use std::{net::Ipv4Addr, path::Path, sync::Arc};
use subtle::ConstantTimeEq;

#[derive(Clone)]
struct App {
    store: Arc<Store>,
    owner_token: Arc<str>,
    port: u16,
}

#[tokio::main]
pub async fn serve(home: &Path, port: u16) -> Result<()> {
    let _lock = runtime::lock(home)?;
    let store = Arc::new(vault::open_store(home)?);
    let listener = tokio::net::TcpListener::bind((Ipv4Addr::LOCALHOST, port))
        .await
        .with_context(|| format!("port {port} is unavailable"))?;
    let port = listener.local_addr()?.port();
    let runtime = Runtime::new(port)?;

    let app = App {
        store: store.clone(),
        owner_token: runtime.owner_token.as_str().into(),
        port,
    };
    let router = Router::new()
        .route("/api/v1/status", get(status))
        .route("/api/v1/{resource}/{action}", post(operation))
        .nest_service("/mcp", mcp::service(store, port))
        // Added last so it wraps every route, including unknown ones.
        .fallback(|| async { StatusCode::NOT_FOUND })
        .layer(from_fn_with_state(app.clone(), guard))
        .with_state(app);

    runtime.publish(home)?;
    println!("Portable is running at http://127.0.0.1:{port}");
    let result = axum::serve(listener, router)
        .with_graceful_shutdown(shutdown())
        .await;
    Runtime::remove(home);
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
async fn guard(State(app): State<App>, mut request: Request, next: Next) -> Response {
    let headers = request.headers();
    // A website can point its own domain at 127.0.0.1 (DNS rebinding), but it
    // can't make the browser send our Host or leave out its Origin.
    let host = headers
        .get(header::HOST)
        .and_then(|h| h.to_str().ok())
        .unwrap_or_default();
    let ours = [
        format!("127.0.0.1:{}", app.port),
        format!("localhost:{}", app.port),
    ];
    if !ours.iter().any(|h| h == host) || headers.contains_key(header::ORIGIN) {
        return failure(
            StatusCode::FORBIDDEN,
            "browser and cross-origin requests are not allowed",
        );
    }
    let Some(token) = bearer(headers).map(str::to_owned) else {
        return unauthorized();
    };
    let caller = if bool::from(token.as_bytes().ct_eq(app.owner_token.as_bytes())) {
        Caller::owner()
    } else {
        let store = app.store.clone();
        match tokio::task::spawn_blocking(move || store.authenticate(&token)).await {
            Ok(Ok(Some(caller))) => caller,
            Ok(Ok(None)) => return unauthorized(),
            _ => {
                return failure(
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "could not check credentials",
                );
            }
        }
    };
    request.extensions_mut().insert(caller);
    next.run(request).await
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
    Json(json!({ "version": env!("CARGO_PKG_VERSION") }))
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
    match run(app.store, op, caller, input).await {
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

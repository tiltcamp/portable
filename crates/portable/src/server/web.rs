//! The web UI: its embedded files, and how a browser signs in.
//!
//! `portable open` asks the server for a single-use code and hands it to the
//! browser, which trades it for a session token. The token goes in the
//! `Authorization` header rather than a cookie, because browsers share cookies
//! between every port on this machine. Sessions live in memory only, so
//! stopping the server ends them all.

use crate::{
    home,
    operation::{Nothing, Operation, op},
    store::secret,
};
use anyhow::{Context, Result};
use axum::{
    http::{HeaderValue, header},
    response::{Html, IntoResponse, Response},
};
use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    sync::Mutex,
    time::{Duration, Instant},
};

const CODE_LIFETIME: Duration = Duration::from_secs(120);

/// Built by `mise run ui`.
macro_rules! asset {
    ($name:literal, $mime:literal) => {
        (
            $mime,
            include_bytes!(concat!("../../../../ui/dist/", $name)).as_slice(),
        )
    };
}

pub fn file(path: &str) -> Option<Response> {
    let (mime, bytes) = match path {
        "/" => asset!("index.html", "text/html; charset=utf-8"),
        "/app.js" => asset!("app.js", "text/javascript; charset=utf-8"),
        "/app.css" => asset!("app.css", "text/css; charset=utf-8"),
        "/latin.woff2" => asset!("latin.woff2", "font/woff2"),
        "/latin-ext.woff2" => asset!("latin-ext.woff2", "font/woff2"),
        "/icon.svg" => asset!("icon.svg", "image/svg+xml"),
        _ => return None,
    };
    Some(([(header::CONTENT_TYPE, mime)], bytes).into_response())
}

/// What someone sees once they have signed in to a tool server.
pub fn signed_in(worked: bool) -> Response {
    let (title, next) = if worked {
        (
            "You're signed in",
            "You can close this page and go back to Portable.",
        )
    } else {
        (
            "That didn't work",
            "Go back to Portable, which says why, or try again from there.",
        )
    };
    Html(format!(
        "<!doctype html><html lang=en><meta charset=utf-8>\
         <meta name=viewport content=\"width=device-width\"><title>{title} · Portable</title>\
         <link rel=stylesheet href=/app.css><link rel=icon href=/icon.svg>\
         <main class=alone><img src=/icon.svg alt=\"\" width=48 height=48><h1>{title}</h1><p>{next}</p></main>"
    ))
    .into_response()
}

/// Memories are written by AI agents, so the page is locked down as if their
/// text were hostile: no outside scripts, images, connections or framing.
pub fn harden(response: &mut Response) {
    for (name, value) in [
        (
            header::CONTENT_SECURITY_POLICY,
            "default-src 'none'; script-src 'self'; style-src 'self'; img-src 'self' data:; font-src 'self'; \
             connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'",
        ),
        (header::X_CONTENT_TYPE_OPTIONS, "nosniff"),
        (header::REFERRER_POLICY, "no-referrer"),
        (header::CACHE_CONTROL, "no-store"),
    ] {
        response
            .headers_mut()
            .insert(name, HeaderValue::from_static(value));
    }
}

pub static OPERATIONS: &[Operation] = &[op!(
    "session.code",
    Nothing,
    Admin,
    [],
    "Get a code that signs one browser in.",
    |p, caller, _i| serde_json::json!({ "code": p.sessions.issue_code()? })
)];

#[derive(Default)]
pub struct Sessions {
    codes: Mutex<HashMap<String, Instant>>,
    tokens: Mutex<HashSet<String>>,
}

impl Sessions {
    pub fn issue_code(&self) -> Result<String> {
        let code = secret()?;
        let mut codes = self.codes.lock().unwrap();
        codes.retain(|_, issued| issued.elapsed() < CODE_LIFETIME);
        codes.insert(code.clone(), Instant::now());
        Ok(code)
    }

    /// Trades a code for a session token. Each code works once.
    pub fn redeem(&self, code: &str) -> Result<Option<String>> {
        let issued = self.codes.lock().unwrap().remove(code);
        if !issued.is_some_and(|at| at.elapsed() < CODE_LIFETIME) {
            return Ok(None);
        }
        let token = secret()?;
        self.tokens.lock().unwrap().insert(token.clone());
        Ok(Some(token))
    }

    pub fn valid(&self, token: &str) -> bool {
        self.tokens.lock().unwrap().contains(token)
    }
}

fn launch_page(home: &Path) -> PathBuf {
    home.join("open.html")
}

/// Opens the browser through a private file. Passing the code on the browser's
/// command line would show it to every user of this computer.
pub fn launch(home: &Path, url: &str) -> Result<()> {
    let page = launch_page(home);
    let html = format!(
        "<!doctype html><meta charset=utf-8><title>Opening Portable</title>\
         <meta http-equiv=refresh content=\"0;url={url}\"><a href=\"{url}\">Open Portable</a>"
    );
    home::write_private(&page, html.as_bytes())?;
    open::that(&page).context("opening the browser; try `portable open --print`")
}

pub fn forget_launch(home: &Path) {
    let _ = std::fs::remove_file(launch_page(home));
}

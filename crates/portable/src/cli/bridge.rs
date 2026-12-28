//! Lets apps that can only launch a program reach the server, by passing MCP
//! messages between standard input and output and `/mcp`.
//!
//! It decides nothing: identity, permissions and tools all stay in the server.

use super::api::local_agent;
use crate::home::Address;
use anyhow::{Context, Result, bail};
use serde_json::{Value, json};
use std::{
    io::{BufRead, ErrorKind, Write},
    path::Path,
    time::{Duration, Instant},
};

/// At login an app may start before the server does.
const PATIENCE: Duration = Duration::from_secs(15);

const VERSION: &str = "MCP-Protocol-Version";

pub fn run(home: &Path) -> Result<()> {
    let token = std::env::var("PORTABLE_TOKEN")
        .context("set PORTABLE_TOKEN to this app's token, from `portable app add`")?;
    let mut bridge = Bridge {
        home,
        authorization: format!("Bearer {token}"),
        agent: local_agent(),
        version: None,
    };
    let mut output = std::io::stdout().lock();
    for line in std::io::stdin().lock().lines() {
        let line = line?;
        if line.trim().is_empty() {
            continue;
        }
        if let Some(reply) = bridge.answer(&line) {
            // One message per line, whatever the server's formatting.
            writeln!(output, "{reply}")?;
            output.flush()?;
        }
    }
    Ok(())
}

struct Bridge<'a> {
    home: &'a Path,
    authorization: String,
    agent: ureq::Agent,
    /// Agreed in `initialize`. Newer apps state it in every message instead.
    version: Option<String>,
}

impl Bridge<'_> {
    fn answer(&mut self, line: &str) -> Option<Value> {
        let failure = |id: &Value, code: i32, message: String| json!({ "jsonrpc": "2.0", "id": id, "error": { "code": code, "message": message } });
        let Ok(message) = serde_json::from_str::<Value>(line) else {
            return Some(failure(&Value::Null, -32700, "not valid JSON".into()));
        };
        let reply = self.forward(&message);
        // Notifications have no id and must never be answered.
        let id = message.get("id")?;
        message.get("method")?;
        let reply = reply.unwrap_or_else(|e| failure(id, -32603, format!("Portable: {e:#}")));
        if message["method"] == "initialize" {
            self.version = reply["result"]["protocolVersion"].as_str().map(Into::into);
        }
        Some(reply)
    }

    fn forward(&self, message: &Value) -> Result<Value> {
        let deadline = Instant::now() + PATIENCE;
        let mut response = loop {
            match self.send(message) {
                // Refused means it never arrived, so repeating it is safe.
                Err(e) if Instant::now() >= deadline || !never_arrived(&e) => return Err(e),
                Err(_) => std::thread::sleep(Duration::from_millis(250)),
                Ok(response) => break response,
            }
        };
        let status = response.status();
        let body = response.body_mut().read_to_string()?;
        if status == 202 {
            return Ok(Value::Null);
        }
        match serde_json::from_str::<Value>(&body) {
            Ok(reply) if reply["jsonrpc"] == "2.0" => Ok(reply),
            _ if status == 401 => bail!("this app was disconnected; connect it again"),
            _ => bail!("unexpected response ({status})"),
        }
    }

    fn send(&self, message: &Value) -> Result<ureq::http::Response<ureq::Body>> {
        // Looked up every time, as a restart can change the port.
        let port = Address::load(self.home)?.port;
        let params = &message["params"];
        let version = params["_meta"]["io.modelcontextprotocol/protocolVersion"].as_str();
        let name = params["name"].as_str().or(params["uri"].as_str());
        let headers = [
            (VERSION, version.or(self.version.as_deref())),
            ("Mcp-Method", message["method"].as_str()),
            ("Mcp-Name", name),
        ];
        let mut request = self
            .agent
            .post(format!("http://127.0.0.1:{port}/mcp"))
            .header("Authorization", &self.authorization)
            .header("Accept", "application/json, text/event-stream");
        for (header, value) in headers {
            if let Some(value) = value {
                request = request.header(header, value);
            }
        }
        Ok(request.send_json(message)?)
    }
}

/// The server isn't up: it left no address, or nothing is listening there.
fn never_arrived(error: &anyhow::Error) -> bool {
    error.chain().any(|cause| {
        let io = match cause.downcast_ref::<ureq::Error>() {
            Some(ureq::Error::ConnectionFailed) => return true,
            Some(ureq::Error::Io(io)) => Some(io),
            _ => cause.downcast_ref::<std::io::Error>(),
        };
        io.is_some_and(|e| matches!(e.kind(), ErrorKind::ConnectionRefused | ErrorKind::NotFound))
    })
}

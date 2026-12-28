//! The server's HTTP API, as this program uses it.

use crate::home::Address;
use anyhow::{Context, Result, bail};
use serde_json::Value;
use std::path::Path;

/// For talking to the server on this machine and nowhere else.
pub fn local_agent() -> ureq::Agent {
    ureq::Agent::config_builder()
        .http_status_as_error(false)
        // Never let HTTP_PROXY route a token off this machine.
        .proxy(None)
        .max_redirects(0)
        .build()
        .into()
}

pub struct Api {
    agent: ureq::Agent,
    /// Where the server is.
    pub base: String,
    authorization: String,
}

impl Api {
    /// Finds the running server.
    pub fn connect(home: &Path) -> Result<Self> {
        let address = Address::load(home)?;
        Ok(Self {
            agent: local_agent(),
            base: format!("http://127.0.0.1:{}", address.port),
            authorization: format!("Bearer {}", address.owner_token),
        })
    }

    pub fn status(&self) -> Result<Value> {
        let request = self.agent.get(format!("{}/api/v1/status", self.base));
        Self::finish(request.header("Authorization", &self.authorization).call())
    }

    pub fn call(&self, operation: &str, input: Value) -> Result<Value> {
        let request = self.agent.post(format!("{}/api/v1/{operation}", self.base));
        Self::finish(
            request
                .header("Authorization", &self.authorization)
                .send_json(input),
        )
    }

    fn finish(response: Result<ureq::http::Response<ureq::Body>, ureq::Error>) -> Result<Value> {
        let mut response =
            response.context("Portable isn't responding; start it with `portable serve`")?;
        let body: Value = response
            .body_mut()
            .read_json()
            .context("unexpected response")?;
        if response.status().is_success() {
            return Ok(body);
        }
        let error = &body["error"];
        let message = error["message"].as_str().unwrap_or("something went wrong");
        match error["current"]["revision"].as_str() {
            Some(current) => bail!("{message} (current revision: {current})"),
            None => bail!("{message}"),
        }
    }
}

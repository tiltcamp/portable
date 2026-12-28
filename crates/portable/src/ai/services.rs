//! AI over HTTP: services the user has a key for, and models running on their
//! own computer. The `genai` library knows how to talk to each.

use super::{MAX_ERROR, Request, loose_json};
use crate::text::short;
use anyhow::{Context, Result, anyhow, bail};
use genai::{
    ModelIden, ServiceTarget,
    adapter::AdapterKind,
    chat::{ChatMessage, ChatOptions, ChatRequest, JsonSpec},
    resolver::{AuthData, Endpoint, ProviderConfig},
};
use serde_json::Value;
use std::{net::IpAddr, time::Duration};

pub struct Service {
    pub id: &'static str,
    pub name: &'static str,
    kind: AdapterKind,
    /// Where it is, unless the user says. Empty if they have to.
    pub address: &'static str,
    /// Whether it runs on this computer, needing no key and sending nothing away.
    pub local: bool,
}

pub static SERVICES: &[Service] = &[
    Service {
        id: "ollama",
        name: "Ollama",
        kind: AdapterKind::Ollama,
        address: "http://localhost:11434/",
        local: true,
    },
    Service {
        id: "lm-studio",
        name: "LM Studio",
        kind: AdapterKind::OpenAI,
        address: "http://localhost:1234/v1/",
        local: true,
    },
    Service {
        id: "anthropic",
        name: "Claude API",
        kind: AdapterKind::Anthropic,
        address: "https://api.anthropic.com/v1/",
        local: false,
    },
    Service {
        id: "openai",
        name: "OpenAI API",
        kind: AdapterKind::OpenAI,
        address: "https://api.openai.com/v1/",
        local: false,
    },
    Service {
        id: "gemini",
        name: "Gemini API",
        kind: AdapterKind::Gemini,
        address: "https://generativelanguage.googleapis.com/v1beta/",
        local: false,
    },
    Service {
        id: "openrouter",
        name: "OpenRouter",
        kind: AdapterKind::OpenRouter,
        address: "https://openrouter.ai/api/v1/",
        local: false,
    },
    Service {
        id: "custom",
        name: "Another service",
        kind: AdapterKind::OpenAI,
        address: "",
        local: false,
    },
];

impl Service {
    /// One of the user's own, that we know nothing about.
    pub fn is_custom(&self) -> bool {
        self.address.is_empty()
    }
}

/// A service and what it takes to use it.
pub struct Connection<'a> {
    pub service: &'static Service,
    pub model: Option<&'a str>,
    pub address: Option<&'a str>,
    pub key: Option<&'a str>,
}

impl Connection<'_> {
    pub fn endpoint(&self) -> Result<String> {
        let text = self.address.unwrap_or(self.service.address);
        let url = reqwest::Url::parse(text).context("the address isn't a web address")?;
        let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
        let nearby = host == "localhost"
            || host.ends_with(".local")
            || host.parse().is_ok_and(|ip: IpAddr| match ip {
                IpAddr::V4(ip) => ip.is_loopback() || ip.is_private(),
                IpAddr::V6(ip) => ip.is_loopback() || ip.is_unique_local(),
            });
        if url.scheme() != "https" && !(url.scheme() == "http" && nearby) {
            bail!("the address must start with https://, unless it is on your own network");
        }
        // The library appends to it.
        Ok(format!("{}/", text.trim_end_matches('/')))
    }

    pub async fn ask(&self, request: Request, schema: Value) -> Result<Value> {
        let model = self.model.context("choose a model")?;
        let target = ServiceTarget {
            endpoint: Endpoint::from_owned(self.endpoint()?),
            auth: self.auth(),
            model: ModelIden::new(self.service.kind, model),
        };
        // Not every service enforces the shape, so it is asked for in words too.
        let system = format!(
            "{}\n\nAnswer with JSON only, matching this schema:\n{}",
            request.instructions, schema
        );
        let chat = ChatRequest::new(vec![ChatMessage::user(request.input)]).with_system(system);
        let options = ChatOptions::default()
            .with_response_format(JsonSpec::new("answer", schema))
            .with_normalize_reasoning_content(true);
        let reply = client()?
            .exec_chat(target, chat, Some(&options))
            .await
            .map_err(|e| self.explain(e))?;
        loose_json(reply.first_text().context("it gave no answer")?)
    }

    fn auth(&self) -> AuthData {
        AuthData::from_single(self.key.unwrap_or("none"))
    }

    fn explain(&self, error: genai::Error) -> anyhow::Error {
        // Keep a key that a service repeats back out of our records.
        let mut text = error.to_string();
        if let Some(key) = self.key {
            text = text.replace(key, "(key)");
        }
        anyhow!("{}: {}", self.service.name, short(&text, MAX_ERROR))
    }

    /// The models a service offers.
    pub async fn models(&self) -> Result<Vec<String>> {
        let config = ProviderConfig {
            endpoint: Some(Endpoint::from_owned(self.endpoint()?)),
            auth: Some(self.auth()),
        };
        let client = client()?;
        let found = client.all_model_names(self.service.kind, config);
        let wait = Duration::from_secs(if self.service.local { 2 } else { 15 });
        let mut models = tokio::time::timeout(wait, found)
            .await
            .context("it didn't answer")?
            .map_err(|e| self.explain(e))?;
        models.sort();
        Ok(models)
    }
}

fn client() -> Result<genai::Client> {
    // The same encryption as the desktop app. Fails if it is already set, which is fine.
    #[allow(deprecated, reason = "the updater uses it too, and one is enough")]
    let ring = rustls::crypto::ring::default_provider();
    let _ = ring.install_default();
    let http = reqwest::Client::builder()
        .connect_timeout(Duration::from_secs(10))
        // Following one could take memories somewhere the user didn't choose.
        .redirect(reqwest::redirect::Policy::none())
        .build()?;
    Ok(genai::Client::builder().with_reqwest(http).build()?)
}

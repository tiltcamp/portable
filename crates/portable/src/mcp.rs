//! Exposes operations as MCP tools over Streamable HTTP.

use crate::server;
use portable_core::{Caller, Store, ops, ops::Operation};
use rmcp::{
    ErrorData, RoleServer, ServerHandler,
    model::{
        CallToolRequestParams, CallToolResponse, CallToolResult, DiscoverResult, Implementation,
        InitializeRequestParams, InitializeResult, ListToolsResult, PaginatedRequestParams,
        ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
    },
    service::RequestContext,
    transport::streamable_http_server::{
        StreamableHttpServerConfig, StreamableHttpService, session::never::NeverSessionManager,
    },
};
use serde_json::{Value, json};
use std::sync::Arc;

/// Clients may only show the start of this, so the first lines must stand alone.
const INSTRUCTIONS: &str = "\
Portable is the user's memory, shared across all of their AI apps. At the start of a \
conversation, call memory_open to see what is known (pass the project you are working in, if \
any), then memory_read whatever is relevant. Save what the user asks you to remember, and what \
they would otherwise have to tell you again, with memory_create or memory_update. If you learn \
that a memory is wrong, correct it.";

/// Claude Code cuts instructions at 4,096 characters.
const MAX_INSTRUCTIONS: usize = 4_000;

#[derive(Clone)]
struct Mcp {
    store: Arc<Store>,
}

pub fn service(
    store: Arc<Store>,
    port: u16,
) -> StreamableHttpService<impl ServerHandler, NeverSessionManager> {
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_allowed_hosts([format!("127.0.0.1:{port}"), format!("localhost:{port}")])
        .enforce_origin_validation();
    StreamableHttpService::new(
        move || {
            Ok(Mcp {
                store: store.clone(),
            })
        },
        Arc::new(NeverSessionManager::default()),
        config,
    )
}

/// The identity `server::guard` attached to the HTTP request.
fn caller(context: &RequestContext<RoleServer>) -> Result<Caller, ErrorData> {
    context
        .extensions
        .get::<axum::http::request::Parts>()
        .and_then(|parts| parts.extensions.get::<Caller>())
        .cloned()
        .ok_or_else(|| ErrorData::internal_error("request has no identity", None))
}

fn tool_name(op: &Operation) -> String {
    op.name.replace('.', "_")
}

fn tool(op: &Operation) -> Tool {
    let Value::Object(schema) = (op.input_schema)() else {
        unreachable!("schemas are objects")
    };
    Tool::new(tool_name(op), op.description, Arc::new(schema)).with_annotations(
        ToolAnnotations::new()
            .read_only(op.read_only)
            .destructive(op.destructive)
            .open_world(false),
    )
}

impl Mcp {
    /// The standing instructions plus as much of the memory index as fits.
    async fn instructions(
        &self,
        context: &RequestContext<RoleServer>,
    ) -> Result<String, ErrorData> {
        let mut text = INSTRUCTIONS.to_string();
        let open = ops::find("memory.open").expect("registered");
        // The index is a bonus; connecting must work without it.
        let Ok(index) = server::run(self.store.clone(), open, caller(context)?, json!({})).await
        else {
            return Ok(text);
        };
        let mut length = text.chars().count();
        for (n, m) in index["memories"]
            .as_array()
            .into_iter()
            .flatten()
            // Which project they are in isn't known yet, so leave out the rest.
            .filter(|m| m["project"].is_null() || m["pinned"] == true)
            .enumerate()
        {
            let field = |name: &str| m[name].as_str().unwrap_or_default();
            let scope = m["project"]
                .as_str()
                .map(|p| format!("[{p}] "))
                .unwrap_or_default();
            let heading = if n == 0 {
                "\n\nSome of what is known (memory_open has the rest):"
            } else {
                ""
            };
            let line = format!(
                "{heading}\n- {scope}{}: {} (id {})",
                field("title"),
                field("summary"),
                field("id")
            );
            length += line.chars().count();
            if length > MAX_INSTRUCTIONS {
                break;
            }
            text.push_str(&line);
        }
        Ok(text)
    }
}

impl ServerHandler for Mcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("portable", env!("CARGO_PKG_VERSION")))
            .with_instructions(INSTRUCTIONS)
    }

    // Older clients handshake with `initialize`, current ones with `discover`.
    async fn initialize(
        &self,
        request: InitializeRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<InitializeResult, ErrorData> {
        context.peer.set_peer_info(request.clone());
        Ok(self
            .negotiate_initialize(&request)?
            .with_instructions(self.instructions(&context).await?))
    }

    async fn discover(
        &self,
        context: RequestContext<RoleServer>,
    ) -> Result<DiscoverResult, ErrorData> {
        let info = self
            .get_info()
            .with_instructions(self.instructions(&context).await?);
        Ok(DiscoverResult::from_server_info(
            self.supported_protocol_versions().into_owned(),
            info,
        ))
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let caller = caller(&context)?;
        let usable = |op: &&Operation| op.agent_tool && caller.require(op.scope).is_ok();
        Ok(ListToolsResult::with_all_items(
            ops::all().iter().filter(usable).map(tool).collect(),
        ))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let op = ops::all()
            .iter()
            .find(|op| op.agent_tool && tool_name(op) == request.name)
            .ok_or_else(|| ErrorData::invalid_params("unknown tool", None))?;
        let input = Value::Object(request.arguments.unwrap_or_default());
        // Failures go back as results so the model can read them and recover.
        Ok(
            match server::run(self.store.clone(), op, caller(&context)?, input).await {
                Ok(value) => CallToolResult::structured(value),
                Err(e) => CallToolResult::structured_error(e.to_json()),
            }
            .into(),
        )
    }
}

//! Exposes operations as MCP tools over Streamable HTTP.

use crate::{
    access::Caller,
    memory,
    operation::{self, Operation, Portable},
};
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
use serde_json::Value;
use std::sync::Arc;

/// Claude Code cuts instructions at 4,096 characters.
const MAX_INSTRUCTIONS: usize = 4_000;

#[derive(Clone)]
struct Mcp {
    portable: Portable,
}

pub fn service(
    portable: Portable,
) -> StreamableHttpService<impl ServerHandler, NeverSessionManager> {
    let port = portable.port;
    let config = StreamableHttpServerConfig::default()
        .with_legacy_session_mode(false)
        .with_json_response(true)
        .with_allowed_hosts([format!("127.0.0.1:{port}"), format!("localhost:{port}")])
        .enforce_origin_validation();
    StreamableHttpService::new(
        move || {
            Ok(Mcp {
                portable: portable.clone(),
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

fn tool(op: &Operation) -> Tool {
    let Value::Object(schema) = (op.input_schema)() else {
        unreachable!("schemas are objects")
    };
    Tool::new(op.tool_name(), op.description, Arc::new(schema)).with_annotations(
        ToolAnnotations::new()
            .read_only(op.read_only)
            .destructive(op.destructive)
            .open_world(false),
    )
}

/// What to tell an app that connects. Connecting has to work even if the
/// memories can't be read.
async fn introduction(portable: &Portable) -> String {
    let store = portable.store.clone();
    let work = tokio::task::spawn_blocking(move || memory::introduction(&store, MAX_INSTRUCTIONS));
    match work.await {
        Ok(Ok(text)) => text,
        _ => memory::INTRODUCTION.into(),
    }
}

impl ServerHandler for Mcp {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("portable", env!("CARGO_PKG_VERSION")))
            .with_instructions(memory::INTRODUCTION)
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
            .with_instructions(introduction(&self.portable).await))
    }

    async fn discover(
        &self,
        _context: RequestContext<RoleServer>,
    ) -> Result<DiscoverResult, ErrorData> {
        let info = self
            .get_info()
            .with_instructions(introduction(&self.portable).await);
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
            operation::all().filter(usable).map(tool).collect(),
        ))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let op = operation::all()
            .find(|op| op.agent_tool && op.tool_name() == request.name)
            .ok_or_else(|| ErrorData::invalid_params("unknown tool", None))?;
        let input = Value::Object(request.arguments.unwrap_or_default());
        // Failures go back as results so the model can read them and recover.
        Ok(
            match op.run(&self.portable, &caller(&context)?, input).await {
                Ok(value) => CallToolResult::structured(value),
                Err(e) => CallToolResult::structured_error(e.to_json()),
            }
            .into(),
        )
    }
}

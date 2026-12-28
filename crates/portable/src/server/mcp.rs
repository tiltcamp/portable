//! Exposes operations as MCP tools over Streamable HTTP.

use crate::{
    access::Caller,
    error::Error,
    memory,
    operation::{self, Operation, Portable},
    tools,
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
async fn introduction(portable: &Portable, context: &RequestContext<RoleServer>) -> String {
    let store = portable.store.clone();
    let caller = caller(context);
    let work = tokio::task::spawn_blocking(move || {
        let tools = caller.map(|c| tools::introduction(&store, &c));
        let tools = tools
            .ok()
            .and_then(Result::ok)
            .flatten()
            .unwrap_or_default();
        let room = MAX_INSTRUCTIONS - tools.chars().count();
        match memory::introduction(&store, room) {
            Ok(text) => text + &tools,
            Err(_) => memory::INTRODUCTION.to_string() + &tools,
        }
    });
    work.await.unwrap_or_else(|_| memory::INTRODUCTION.into())
}

fn internal(e: Error) -> ErrorData {
    ErrorData::internal_error(e.to_string(), None)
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
        let introduction = introduction(&self.portable, &context).await;
        Ok(self
            .negotiate_initialize(&request)?
            .with_instructions(introduction))
    }

    async fn discover(
        &self,
        context: RequestContext<RoleServer>,
    ) -> Result<DiscoverResult, ErrorData> {
        let info = self
            .get_info()
            .with_instructions(introduction(&self.portable, &context).await);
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
        let mut all: Vec<_> = operation::all().filter(usable).map(tool).collect();
        all.extend(tools::offered(&self.portable.store, &caller).map_err(internal)?);
        Ok(ListToolsResult::with_all_items(all))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let caller = caller(&context)?;
        let ours = operation::all().find(|op| op.agent_tool && op.tool_name() == request.name);
        let Some(op) = ours else {
            return match tools::call(&self.portable, &caller, request).await {
                Ok(Some(result)) => Ok(result.into()),
                Ok(None) => Err(ErrorData::invalid_params("unknown tool", None)),
                Err(e) => Ok(CallToolResult::structured_error(e.to_json()).into()),
            };
        };
        let input = Value::Object(request.arguments.unwrap_or_default());
        // Failures go back as results so the model can read them and recover.
        Ok(match op.run(&self.portable, &caller, input).await {
            Ok(value) => CallToolResult::structured(value),
            Err(e) => CallToolResult::structured_error(e.to_json()),
        }
        .into())
    }
}

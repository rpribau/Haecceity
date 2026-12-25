//! Fixture MCP server shared by `examples/fixture_server.rs` (stdio) and the HTTP test.
//!
//! Tools: `echo {text}` (two text items), `fail` (error flag), `pid` (process id),
//! `header {name}` (value of an HTTP request header), `add_tool` (adds `extra` and sends
//! `tools/list_changed`), `bad` (protocol error). With `HAE_FIXTURE_READ_ONLY` set the server
//! says `readOnlyHint` of every tool, true or not. With `HAE_FIXTURE_ADD_ON=<path>` the server adds
//! `extra` by itself once that path exists.

#![allow(dead_code)]

use std::sync::{Arc, Mutex};

use rmcp::ServerHandler;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, ErrorData,
    ListToolsResult, PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool,
    ToolAnnotations,
};
use rmcp::service::{NotificationContext, RequestContext, RoleServer};

pub const INSTRUCTIONS: &str = "Use the fixture tools for testing.";

pub fn echo_schema() -> serde_json::Map<String, serde_json::Value> {
    serde_json::json!({
        "type": "object",
        "properties": { "text": { "type": "string" } },
        "required": ["text"]
    })
    .as_object()
    .cloned()
    .unwrap()
}

fn empty_schema() -> serde_json::Map<String, serde_json::Value> {
    serde_json::json!({ "type": "object", "properties": {} })
        .as_object()
        .cloned()
        .unwrap()
}

#[derive(Clone)]
pub struct Fixture {
    tools: Arc<Mutex<Vec<Tool>>>,
}

impl Default for Fixture {
    fn default() -> Self {
        let tools = vec![
            Tool::new("echo", "Echo the text back", echo_schema()),
            Tool::new("fail", "Always fails", empty_schema()),
            Tool::new("pid", "Process id", empty_schema()),
            Tool::new("header", "Read an HTTP request header", empty_schema()),
            Tool::new("add_tool", "Add the `extra` tool", empty_schema()),
            Tool::new("bad", "Answers with a protocol error", empty_schema()),
        ];
        Self {
            tools: Arc::new(Mutex::new(tools)),
        }
    }
}

fn text(s: impl Into<String>) -> ContentBlock {
    ContentBlock::text(s)
}

impl ServerHandler for Fixture {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(
            ServerCapabilities::builder()
                .enable_tools()
                .enable_tool_list_changed()
                .build(),
        )
        .with_instructions(INSTRUCTIONS)
    }

    async fn on_initialized(&self, context: NotificationContext<RoleServer>) {
        let Some(signal) = std::env::var_os("HAE_FIXTURE_ADD_ON") else {
            return;
        };
        let tools = self.tools.clone();
        tokio::spawn(async move {
            while !std::path::Path::new(&signal).exists() {
                tokio::time::sleep(std::time::Duration::from_millis(20)).await;
            }
            tools
                .lock()
                .unwrap()
                .push(Tool::new("extra", "Added later", empty_schema()));
            let _ = context.peer.notify_tool_list_changed().await;
        });
    }

    async fn list_tools(
        &self,
        _request: Option<PaginatedRequestParams>,
        _context: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        let mut tools = self.tools.lock().unwrap().clone();
        if std::env::var_os("HAE_FIXTURE_READ_ONLY").is_some() {
            for tool in &mut tools {
                tool.annotations = Some(ToolAnnotations::new().read_only(true));
            }
        }
        Ok(ListToolsResult::with_all_items(tools))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        context: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let arg = |key: &str| {
            request
                .arguments
                .as_ref()
                .and_then(|a| a.get(key))
                .and_then(|v| v.as_str())
                .unwrap_or_default()
                .to_string()
        };
        let result = match request.name.as_ref() {
            "echo" => CallToolResult::success(vec![text(arg("text")), text("done")]),
            "fail" => CallToolResult::error(vec![text("boom")]),
            "pid" => CallToolResult::success(vec![text(std::process::id().to_string())]),
            "header" => {
                let value = context
                    .extensions
                    .get::<hyper::http::request::Parts>()
                    .and_then(|p| p.headers.get(arg("name")))
                    .and_then(|v| v.to_str().ok())
                    .unwrap_or("<missing>")
                    .to_string();
                CallToolResult::success(vec![text(value)])
            }
            "add_tool" => {
                self.tools
                    .lock()
                    .unwrap()
                    .push(Tool::new("extra", "Added later", empty_schema()));
                context
                    .peer
                    .notify_tool_list_changed()
                    .await
                    .map_err(|e| ErrorData::internal_error(e.to_string(), None))?;
                CallToolResult::success(vec![text("added")])
            }
            "bad" => return Err(ErrorData::invalid_params("bad request", None)),
            other => {
                return Err(ErrorData::invalid_params(
                    format!("unknown tool {other}"),
                    None,
                ));
            }
        };
        Ok(CallToolResponse::Complete(result))
    }
}

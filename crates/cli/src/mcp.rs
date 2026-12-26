//! The same commands as MCP tools on stdio. The scene lives in the shared background process.
use base64::Engine;
use engine::spec::COMMANDS;
use rmcp::model::*;
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{Value, json};
use std::sync::Arc;

const INSTRUCTIONS: &str = "Build and render 3D scenes. Metres, degrees, Y up; cameras and lights face -Z. \
The scene stays in memory between calls. Typical use: create or open, set, render, look at the picture, \
repeat. inspect shows exact sizes and positions, views shows four sides, diff shows what changed.";

struct Server;

/// Tools whose result is a picture also return it, unless `show` is false.
const PICTURES: [&str; 3] = ["render", "views", "diff"];

fn tools() -> Vec<Tool> {
    COMMANDS
        .iter()
        .map(|c| {
            let mut schema = c.schema();
            if PICTURES.contains(&c.name) {
                schema["properties"]["show"] =
                    json!({"type": "boolean", "description": "return the picture too, default true"});
            }
            let notes =
                ToolAnnotations::new().read_only(c.reads_only).destructive(false).open_world(false);
            Tool::new(c.name, c.about, Arc::new(schema)).with_annotations(notes)
        })
        .collect()
}

fn call(name: &str, arguments: Option<JsonObject>) -> CallToolResult {
    let mut arguments = arguments.unwrap_or_default();
    let picture = PICTURES.contains(&name);
    let show = !picture || arguments.remove("show").is_none_or(|v| v != Value::Bool(false));
    let reply = crate::request(name, arguments.into()).unwrap_or_else(|e| e);
    let mut content = vec![ContentBlock::text(reply.to_string())];
    if reply["ok"] != true {
        return CallToolResult::error(content);
    }
    if picture && show
        && let Some(data) = reply["result"]["path"].as_str().and_then(|p| std::fs::read(p).ok())
    {
        let data = base64::engine::general_purpose::STANDARD.encode(data);
        content.push(ContentBlock::image(data, "image/png"));
    }
    CallToolResult::success(content)
}

impl ServerHandler for Server {
    fn get_info(&self) -> ServerConfig {
        let mut info = ServerConfig::new(ServerCapabilities::builder().enable_tools().build());
        info.server_info = Implementation::new("agent-render", env!("CARGO_PKG_VERSION"));
        info.instructions = Some(INSTRUCTIONS.into());
        info
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(tools()))
    }

    async fn call_tool(
        &self,
        request: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        if !COMMANDS.iter().any(|c| c.name == request.name) {
            return Err(ErrorData::invalid_params(format!("unknown tool {}", request.name), None));
        }
        tokio::task::spawn_blocking(move || call(&request.name, request.arguments))
            .await
            .map(Into::into)
            .map_err(|e| ErrorData::internal_error(e.to_string(), None))
    }
}

pub fn serve() -> Result<(), Box<dyn std::error::Error>> {
    tokio::runtime::Builder::new_current_thread().enable_all().build()?.block_on(async {
        Server.serve(rmcp::transport::stdio()).await?.waiting().await?;
        Ok(())
    })
}

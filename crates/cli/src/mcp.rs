//! The same commands as MCP tools on stdio. The scene lives in the shared background process.
use base64::Engine;
use engine::spec::COMMANDS;
use rmcp::model::*;
use rmcp::service::RequestContext;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{Value, json};
use std::io::Read;
use std::sync::Arc;

const INSTRUCTIONS: &str = "Build and render 3D scenes. Metres, degrees, Y up; cameras and lights face -Z. \
The scene stays in memory between calls. Typical use: create or open, set, render, look at the picture, \
repeat. inspect shows exact sizes and positions, views shows four sides, diff shows what changed. \
Use batch with steps [{\"command\":\"create\",\"args\":{\"kind\":\"cube\"}},{\"command\":\"render\",\"args\":{}}] \
for a sequence. Save work with checkpoint or export before changing scenes. Relative paths use the server's working directory.";

struct Server;

/// Tools whose result is a picture also return it, unless `show` is false.
const PICTURES: [&str; 4] = ["render", "views", "diff", "batch"];
const MAX_PREVIEW: u64 = 4 << 20;

fn tools() -> Vec<Tool> {
    COMMANDS
        .iter()
        .map(|c| {
            let mut schema = c.schema();
            if PICTURES.contains(&c.name) {
                schema["properties"]["show"] =
                    json!({"type": "boolean", "default": true,
                        "description": "Include the PNG (up to 4 MiB) from the last step, when available."});
            }
            // Opening a scene discards unsaved work. Output files may also be overwritten.
            let destructive = !c.reads_only && !matches!(c.name, "create" | "copy");
            let notes = ToolAnnotations::new().read_only(c.reads_only)
                .destructive(destructive).open_world(false);
            Tool::new(c.name, c.about, Arc::new(schema)).with_annotations(notes)
        })
        .collect()
}

fn read_preview(path: &str) -> Result<Vec<u8>, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    png_preview(file)
}

fn png_preview(reader: impl Read) -> Result<Vec<u8>, String> {
    let mut data = Vec::new();
    reader.take(MAX_PREVIEW + 1).read_to_end(&mut data).map_err(|e| e.to_string())?;
    if data.len() as u64 > MAX_PREVIEW {
        return Err("PNG exceeds 4 MiB. Use the saved file or request a smaller render.".into());
    }
    if !data.starts_with(b"\x89PNG\r\n\x1a\n") {
        return Err("output is not a PNG".into());
    }
    Ok(data)
}

fn result(reply: Value, picture: Option<Vec<u8>>) -> CallToolResult {
    let mut content = vec![ContentBlock::text(reply.to_string())];
    if let Some(data) = picture {
        let data = base64::engine::general_purpose::STANDARD.encode(data);
        content.push(ContentBlock::image(data, "image/png"));
    }
    let mut result = if reply["ok"] == true {
        CallToolResult::success(content)
    } else {
        CallToolResult::error(content)
    };
    result.structured_content = Some(reply);
    result
}

fn call(name: &str, arguments: Option<JsonObject>) -> CallToolResult {
    let mut arguments = arguments.unwrap_or_default();
    let show = PICTURES.contains(&name)
        && match arguments.remove("show") {
            None => true,
            Some(Value::Bool(b)) => b,
            _ => return result(crate::failure("bad_value", "show must be true or false"), None),
        };
    let mut picture = None;
    let reply = crate::request(name, arguments.into(), |reply| {
        if show
            && reply["ok"] == true
            && let Some(path) = reply["result"]["path"].as_str()
            && path.to_ascii_lowercase().ends_with(".png")
        {
            match read_preview(path) {
                Ok(data) => picture = Some(data),
                Err(message) => {
                    if let Some(warnings) = reply["warnings"].as_array_mut() {
                        warnings.push(json!({"code":"preview_omitted", "message":message}));
                    }
                }
            }
        }
    })
    .unwrap_or_else(|e| e);
    result(reply, picture)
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_tool_is_described_and_only_images_have_show() {
        let list = tools();
        assert_eq!(list.len(), COMMANDS.len());
        for tool in list {
            let schema = &tool.input_schema;
            assert_eq!(schema["type"], "object");
            assert_eq!(schema["additionalProperties"], false);
            assert_eq!(
                schema["properties"]["show"].is_object(),
                PICTURES.contains(&tool.name.as_ref())
            );
            if tool.name == "batch" {
                assert_eq!(schema["properties"]["steps"]["type"], "array");
                assert_eq!(schema["required"], json!(["steps"]));
            }
        }
    }

    #[test]
    fn invalid_show_is_an_actionable_tool_error() {
        let arguments = JsonObject::from_iter([("show".into(), json!("false"))]);
        let reply = call("render", Some(arguments));
        assert_eq!(reply.is_error, Some(true));
        assert_eq!(reply.structured_content.unwrap()["error"]["code"], "bad_value");
        assert_eq!(reply.content.len(), 1);
    }

    #[test]
    fn inline_preview_requires_png_and_stops_at_limit() {
        assert!(png_preview(&b"not an image"[..]).is_err());
        let png = &b"\x89PNG\r\n\x1a\n"[..];
        assert_eq!(png_preview(png).unwrap(), png);
        let err = png_preview(png.chain(std::io::repeat(0))).unwrap_err();
        assert!(err.contains("4 MiB"));
    }
}

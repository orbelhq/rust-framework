use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, JsonObject, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::transport::stdio;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::{Value, json};

use crate::inspect::routes;
use crate::output::{Failure, Output};

/// The commands that describe the API, as tools of an agent.
struct Tools {
    openapi: Value,
}

/// Answers the messages of the standard input until it ends.
pub(crate) async fn serve(openapi: Value) -> Result<Output, Failure> {
    Tools { openapi }.serve(stdio()).await?.waiting().await?;

    Ok(Output { json: json!({ "ended": true }), text: String::new() })
}

fn tool(name: &'static str, description: &'static str) -> Tool {
    let schema = JsonObject::from_iter([(String::from("type"), json!("object"))]);

    Tool::new(name, description, schema).with_annotations(ToolAnnotations::new().read_only(true))
}

impl ServerHandler for Tools {
    fn get_info(&self) -> ServerConfig {
        ServerConfig::new(ServerCapabilities::builder().enable_tools().build())
            .with_server_info(Implementation::new("orbel", env!("CARGO_PKG_VERSION")))
    }

    async fn list_tools(
        &self,
        _: Option<PaginatedRequestParams>,
        _: RequestContext<RoleServer>,
    ) -> Result<ListToolsResult, ErrorData> {
        Ok(ListToolsResult::with_all_items(vec![
            tool("routes", "List the routes of the API: method, path, session and summary"),
            tool("openapi", "Give the OpenAPI document of the routes"),
        ]))
    }

    async fn call_tool(
        &self,
        call: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let answer = match call.name.as_ref() {
            "routes" => routes(&self.openapi).json,
            "openapi" => self.openapi.clone(),
            unknown => return Err(ErrorData::invalid_params(format!("Unknown tool: {unknown}"), None)),
        };

        Ok(CallToolResult::success(vec![ContentBlock::text(answer.to_string())]).into())
    }
}

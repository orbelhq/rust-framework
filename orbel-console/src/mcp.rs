use std::path::{Path, PathBuf};

use orbel::Api;
use rmcp::model::{
    CallToolRequestParams, CallToolResponse, CallToolResult, ContentBlock, Implementation, JsonObject, ListToolsResult,
    PaginatedRequestParams, ServerCapabilities, ServerConfig, Tool, ToolAnnotations,
};
use rmcp::service::RequestContext;
use rmcp::transport::stdio;
use rmcp::{ErrorData, RoleServer, ServerHandler, ServiceExt};
use serde_json::json;

use crate::inspect::routes;
use crate::output::{Failure, Output};
use crate::process::check;

/// The commands that check the project and describe its API, as tools of an agent.
struct Tools {
    api: Api,
    folder: PathBuf,
}

/// Answers the messages of the standard input until it ends.
pub(crate) async fn serve(api: Api, folder: &Path) -> Result<Output, Failure> {
    Tools { api, folder: folder.to_owned() }.serve(stdio()).await?.waiting().await?;

    Ok(Output::silent())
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
            tool("check", "Run every check of the project: the work is done when it passes"),
            tool("routes", "List the routes of the API, with their handler, their summary and their input"),
            tool("openapi", "Give the OpenAPI document of the routes"),
        ]))
    }

    async fn call_tool(
        &self,
        call: CallToolRequestParams,
        _: RequestContext<RoleServer>,
    ) -> Result<CallToolResponse, ErrorData> {
        let answer = match call.name.as_ref() {
            "check" => check(&self.folder).unwrap_or_else(Failure::into_output).json,
            "routes" => routes(&self.api).json,
            "openapi" => self.api.openapi().clone(),
            unknown => return Err(ErrorData::invalid_params(format!("Unknown tool: {unknown}"), None)),
        };

        Ok(CallToolResult::success(vec![ContentBlock::text(answer.to_string())]).into())
    }
}

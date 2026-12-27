//! `orbel mcp`, as an AI agent starts it: this test starts itself again as the command of a project.

use std::env::{args_os, current_exe};
use std::error::Error;
use std::fs;
use std::path::Path;
use std::process::ExitCode;

use orbel::{App, Config, NoContent, Routes, get};
use orbel_console::Console;
use rmcp::model::{CallToolRequestParams, ContentBlock};
use rmcp::transport::TokioChildProcess;
use rmcp::{Peer, RoleClient, ServiceExt};
use serde_json::Value;
use tokio::process::Command;

type Test = Result<(), Box<dyn Error + Send + Sync>>;

/// The commands that are tools too.
const COMMANDS: [&str; 3] = ["check", "routes", "openapi"];

async fn nothing() -> NoContent {
    NoContent
}

fn api(config: Config) -> App {
    App::new(config).version(1, |_| Routes::new([get("/users", nothing)]))
}

/// Starts the server from a folder of the project, and asks it everything that it answers.
async fn agent() -> Test {
    // Out of a repository: the tool `check` has nothing to run.
    let folder = tempfile::tempdir()?;
    let inside = folder.path().join("src");
    fs::create_dir(&inside)?;
    fs::write(folder.path().join(".env"), "APP_NAME=Shop")?;
    let mut command = Command::new(current_exe()?);
    command.arg("mcp").current_dir(inside).env("CARGO_MANIFEST_DIR", folder.path());
    let server = ().serve(TokioChildProcess::new(command)?).await?;
    lists(server.peer()).await?;
    answers(server.peer(), folder.path()).await?;

    Ok(server.cancel().await.map(drop)?)
}

async fn lists(server: &Peer<RoleClient>) -> Test {
    let tools = server.list_all_tools().await?;
    let unknown = server.call_tool(CallToolRequestParams::new("migrate")).await;

    assert_eq!(tools.iter().map(|tool| tool.name.as_ref()).collect::<Vec<_>>(), COMMANDS);
    assert!(unknown.is_err_and(|error| error.to_string().contains("Unknown tool: migrate")));
    Ok(())
}

/// A tool answers what its command prints.
async fn answers(server: &Peer<RoleClient>, folder: &Path) -> Test {
    for name in COMMANDS {
        let config = Config::load(&folder.join(".env"))?;
        let printed = Console::new(api).call(folder, config, &[name, "--json"]).await;
        let answer = server.call_tool(CallToolRequestParams::new(name)).await?;
        let text = answer.content.first().and_then(ContentBlock::as_text).ok_or("no text")?;

        assert_eq!(serde_json::from_str::<Value>(&text.text)?, serde_json::from_str::<Value>(&printed.output)?);
    }

    Ok(())
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<ExitCode, Box<dyn Error + Send + Sync>> {
    if args_os().any(|argument| argument == "mcp") {
        return Ok(Console::new(api).run().await);
    }

    agent().await?;
    Ok(ExitCode::SUCCESS)
}

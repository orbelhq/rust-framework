use std::path::PathBuf;

use clap::{Args, CommandFactory, Parser, Subcommand};
use serde_json::{Value, json};
use time::Date;
use time::error::Parse;
use time::macros::format_description;

use crate::field::Field;
use crate::names::Names;
use crate::output::{Output, aligned};

/// The commands of an Orbel API.
#[derive(Debug, Parser)]
#[command(name = "orbel", version)]
pub(crate) struct Line {
    /// Print one JSON object.
    #[arg(long, global = true)]
    pub(crate) json: bool,
    #[command(subcommand)]
    pub(crate) command: Option<Command>,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    /// List the commands.
    List,
    #[command(flatten)]
    Run(Run),
    #[command(flatten)]
    Code(Code),
    #[command(flatten)]
    Api(Asked),
}

/// What runs a program in the project.
#[derive(Debug, Clone, Copy, Subcommand)]
pub(crate) enum Run {
    /// Run every check of the project: the work is done when this passes.
    Check,
    /// Build and start the API with Docker, in the background.
    Up,
    /// Stop and remove the containers of the project.
    Down,
    /// Follow the logs of the containers.
    Logs,
}

/// What changes the code of the project.
#[derive(Debug, Subcommand)]
pub(crate) enum Code {
    /// Start or end a version of the API.
    #[command(subcommand)]
    Version(VersionChange),
    /// Help the AI agents of the project.
    #[command(subcommand)]
    Ai(Ai),
    /// Write the code of the project.
    #[command(subcommand)]
    Make(Make),
}

/// What needs the settings of the project, and its API.
#[derive(Debug, Subcommand)]
pub(crate) enum Asked {
    #[command(flatten)]
    Inspect(Inspect),
    /// Give the commands check, openapi and routes to an AI agent, by the standard input and output.
    #[cfg(feature = "mcp")]
    Mcp,
    /// Serve the API on <http://127.0.0.1:8000>, or the address of HOST and PORT.
    Serve,
    #[command(flatten)]
    Stored(Stored),
}

/// What describes the API.
#[derive(Debug, Subcommand)]
pub(crate) enum Inspect {
    /// Show the versions and the settings of the project.
    About,
    /// List the routes by version, with their handler.
    Routes,
    /// Print the `OpenAPI` document of the routes.
    Openapi {
        /// Write the document to this file instead.
        #[arg(long)]
        output: Option<PathBuf>,
    },
}

/// What changes the cache and the tables.
#[derive(Debug, Clone, Copy, Subcommand)]
pub(crate) enum Stored {
    /// Change the cache.
    #[command(subcommand)]
    Cache(CacheChange),
    /// Change the tables.
    #[command(subcommand)]
    Db(Db),
    /// Apply the migrations of `src/database/migrations` that wait.
    Migrate {
        #[command(subcommand)]
        instead: Option<Migrations>,
    },
}

#[derive(Debug, Clone, Copy, Subcommand)]
pub(crate) enum CacheChange {
    /// Remove every entry of the cache, the sessions included.
    Clear,
    /// Delete the expired entries of the cache and idempotency keys, for cron.
    Prune,
}

#[derive(Debug, Clone, Copy, Subcommand)]
pub(crate) enum Db {
    /// Erase the whole database, then apply the migrations again; refused out of `APP_ENV=local`, `development` or
    /// `testing`.
    Reset,
    /// Add the rows of the seeds of the API, in their order.
    Seed,
}

#[derive(Debug, Clone, Copy, Subcommand)]
pub(crate) enum Migrations {
    /// List the migrations, with when each was applied.
    Status,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Make {
    /// Create the next migration of `src/database/migrations`: `make migration create_orders`, or `idempotency`.
    Migration {
        /// What it does, such as `create_orders`; `idempotency` creates the table of the idempotent routes.
        name: String,
    },
    /// Create a seed of `src/database/seeds`, run after the others: `make seed orders`.
    Seed {
        /// What it adds, such as `orders`.
        name: String,
    },
    /// Create a domain and its table, in the last version: `make resource Product name:string price:number`.
    Resource(Asking),
    /// Create a domain for each `POST /v1/products` of an `OpenAPI` document, with the rules of its body.
    ///
    /// It exits with 1 when it cannot write one of them, and writes the others.
    Api {
        /// The document, in JSON.
        #[arg(default_value = "openapi.json")]
        document: PathBuf,
    },
}

#[derive(Debug, Clone, Args)]
pub(crate) struct Asking {
    /// The model, such as `Product` or `ProductLine`.
    #[arg(value_name = "MODEL")]
    pub(crate) names: Names,
    /// Its fields, such as `name:string`: string, integer, number, boolean, date, datetime, email, url or uuid.
    #[arg(value_name = "NAME:TYPE", required = true)]
    pub(crate) fields: Vec<Field>,
}

#[derive(Debug, Clone, Copy, Subcommand)]
pub(crate) enum Ai {
    /// Copy the skills of `.ai/skills` where the agents read them, `.claude/skills` and `.agents/skills`.
    Install,
}

#[derive(Debug, Clone, Copy, Subcommand)]
pub(crate) enum VersionChange {
    /// Start the next version from the last one.
    New,
    /// Announce to its clients that a version ends: `version deprecate --sunset=2027-07-01 1`.
    Deprecate {
        /// Its number, such as `1`.
        version: u32,
        /// The day it stops answering, such as `2027-07-01`.
        #[arg(long, value_parser = day)]
        sunset: Option<Date>,
    },
}

fn day(text: &str) -> Result<Date, Parse> {
    Date::parse(text, format_description!("[year]-[month]-[day]"))
}

/// Every command, with what it does.
pub(crate) fn list() -> Output {
    let known = under("", &Line::command());
    let listed: Vec<Value> = known.iter().map(|(name, about)| json!({ "name": name, "description": about })).collect();
    let rows: Vec<_> = known.into_iter().map(|(name, about)| vec![name, about]).collect();

    Output::new(json!({ "version": env!("CARGO_PKG_VERSION"), "commands": listed }), aligned(&rows))
}

/// The commands under these words, such as `make api` under `make`: a command that only holds others is none.
fn under(words: &str, command: &clap::Command) -> Vec<(String, String)> {
    command.get_subcommands().flat_map(|inside| with_those_inside(words, inside)).collect()
}

fn with_those_inside(words: &str, command: &clap::Command) -> Vec<(String, String)> {
    let name = format!("{words} {}", command.get_name()).trim_start().to_owned();
    let inside = under(&name, command);
    let about = command.get_about().map(ToString::to_string).unwrap_or_default();
    let alone = (!command.is_subcommand_required_set()).then_some((name, about));

    alone.into_iter().chain(inside).collect()
}

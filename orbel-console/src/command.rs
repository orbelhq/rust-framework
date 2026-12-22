use std::path::PathBuf;

use clap::{Args, Parser, Subcommand};
use time::Date;
use time::error::Parse;
use time::macros::format_description;

use crate::field::Field;
use crate::names::Names;

/// The commands of an Orbel API.
#[derive(Debug, Parser)]
#[command(name = "orbel", version)]
pub(crate) struct Line {
    /// Print one JSON object.
    #[arg(long, global = true)]
    pub(crate) json: bool,
    #[command(subcommand)]
    pub(crate) command: Command,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Command {
    #[command(flatten)]
    Inspect(Inspect),
    #[command(flatten)]
    Stored(Stored),
    #[command(flatten)]
    Code(Code),
}

/// What changes the code of the project, and needs no settings.
#[derive(Debug, Subcommand)]
pub(crate) enum Code {
    /// Start or end a version of the API.
    Version {
        /// The folder of the project.
        #[arg(long, global = true, default_value = ".")]
        folder: PathBuf,
        #[command(subcommand)]
        change: VersionChange,
    },
    /// Help the AI agents of the project.
    #[command(subcommand)]
    Ai(Ai),
    /// Write the code of the project.
    #[command(subcommand)]
    Make(Make),
}

/// What describes the API.
#[derive(Debug, Subcommand)]
pub(crate) enum Inspect {
    /// List the routes.
    Routes,
    /// Serve `routes` and `openapi` to the AI agents of the project, by the Model Context Protocol on stdio.
    Mcp,
    /// Print the `OpenAPI` document of the routes.
    Openapi {
        /// Write the document to this file instead.
        #[arg(long)]
        output: Option<PathBuf>,
    },
}

/// What changes the database, the tables and the cache.
#[derive(Debug, Subcommand)]
pub(crate) enum Stored {
    /// Change the cache.
    #[command(subcommand)]
    Cache(CacheChange),
    /// Change the tables.
    #[command(subcommand)]
    Db(Db),
    /// Apply the migrations that the database has not applied yet.
    Migrate {
        #[command(subcommand)]
        instead: Option<Migrations>,
    },
}

#[derive(Debug, Clone, Copy, Subcommand)]
pub(crate) enum CacheChange {
    /// Forget every value.
    Clear,
    /// Remove the expired values.
    Prune,
}

#[derive(Debug, Clone, Copy, Subcommand)]
pub(crate) enum Db {
    /// Fill the tables with the seed of the project.
    Seed,
}

#[derive(Debug, Clone, Copy, Subcommand)]
pub(crate) enum Migrations {
    /// List the migrations, and tell which are applied.
    Status,
}

#[derive(Debug, Subcommand)]
pub(crate) enum Make {
    /// Create the next migration, an empty SQL file.
    Migration {
        /// What it does, such as `create_orders`.
        name: String,
        /// The folder of the migrations.
        #[arg(long, default_value = "database/migrations")]
        folder: PathBuf,
    },
    /// Create a domain with its routes: `make resource Product name:string price:float`.
    Resource(Box<Resource>),
    /// Create the domain of each `POST /v1/products` of an `OpenAPI` document, with the rules of its body.
    ///
    /// A domain has five operations: list, create, show, change and delete. The command names the other operations of
    /// the document, whose routes are to write by hand, and those of the domains that the document does not have. It
    /// reads the JSON body of the `POST`; it does not read the parameters, the answers, nor the security. It exits
    /// with 1 when it refuses a domain, and writes the others: it then prints its report as an error.
    Api {
        /// The document, in JSON.
        #[arg(default_value = "openapi.json")]
        document: PathBuf,
        /// The folder of the project.
        #[arg(long, default_value = ".")]
        folder: PathBuf,
    },
}

#[derive(Debug, Subcommand)]
pub(crate) enum Ai {
    /// Copy the skills of `.ai/skills` where the agents read them, `.claude/skills` and `.agents/skills`.
    Install {
        /// The folder of the project.
        #[arg(long, default_value = ".")]
        folder: PathBuf,
    },
}

#[derive(Debug, Clone, Copy, Subcommand)]
pub(crate) enum VersionChange {
    /// Start the next version from the last one.
    New,
    /// Announce to its clients that a version ends.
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

#[derive(Debug, Clone, Args)]
pub(crate) struct Resource {
    /// The model, such as `Product` or `ProductLine`.
    #[arg(value_name = "MODEL")]
    pub(crate) names: Names,
    /// Its fields, such as `name:string`, of the types string, int, float, bool and array.
    #[arg(value_name = "NAME:TYPE", required = true)]
    pub(crate) fields: Vec<Field>,
    /// The version that serves it.
    #[arg(skip = 1_u32)]
    pub(crate) version: u32,
    /// The folder of the project.
    #[arg(long, default_value = ".")]
    pub(crate) folder: PathBuf,
}

use std::path::PathBuf;

use clap::{Parser, Subcommand};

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
    /// Write the code of the project.
    #[command(subcommand)]
    Make(Make),
}

/// What describes the API.
#[derive(Debug, Subcommand)]
pub(crate) enum Inspect {
    /// List the routes.
    Routes,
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
}

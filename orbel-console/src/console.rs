use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;
use std::{env, io, iter};

use clap::Parser;
use orbel::{Api, App, Config, ConfigError};
use serde_json::{Map, json};

use crate::command::{Ai, Asked, CacheChange, Code, Command, Db, Line, Make, Stored, list};
use crate::output::{Failure, Outcome, Output};
use crate::{ai, api, inspect, migration, process, resource, version};

/// The commands of one project, which reads its routes, its migrations and its seeds from its [`App`].
///
/// ```no_run
/// use std::process::ExitCode;
///
/// use orbel::{Api, App, Config};
/// use orbel_console::Console;
///
/// fn api(config: Config) -> App {
///     App::new(config)
/// }
///
/// #[tokio::main]
/// async fn main() -> ExitCode {
///     Console::new(api).run().await
/// }
/// ```
#[derive(Debug, Clone, Copy)]
pub struct Console {
    api: fn(Config) -> App,
}

/// The folder of the project, and its settings.
type Project<'a> = (&'a Path, Result<Config, ConfigError>);

/// Goes to the root of the project that Cargo runs, where its paths start.
fn enter() -> io::Result<()> {
    env::var_os("CARGO_MANIFEST_DIR").map_or(Ok(()), env::set_current_dir)
}

impl Console {
    /// The commands of the API that `api` declares from the settings.
    #[must_use]
    pub const fn new(api: fn(Config) -> App) -> Self {
        Self { api }
    }

    /// Runs the command that this process was started with, with the settings of `.env` and of the environment. The
    /// project is the one that Cargo runs, from any of its folders, or that of the current folder without Cargo.
    pub async fn run(&self) -> ExitCode {
        let entered = enter().map_err(Into::into).map_err(ConfigError::File);
        let settings = entered.and_then(|()| Config::load(Path::new(".env")));

        self.answer(env::args_os().collect(), (Path::new("."), settings)).await.print()
    }

    /// The outcome of a command in the project of this folder, for tests:
    /// `call(Path::new("."), config, &["routes"])`.
    pub async fn call(&self, folder: &Path, config: Config, arguments: &[&str]) -> Outcome {
        let line = iter::once(&"orbel").chain(arguments).map(OsString::from).collect();

        self.answer(line, (folder, Ok(config))).await
    }

    async fn answer(&self, arguments: Vec<OsString>, project: Project<'_>) -> Outcome {
        match Line::try_parse_from(arguments) {
            Ok(Line { json, command }) => {
                Outcome::of(self.execute(command.unwrap_or(Command::List), project).await, json)
            }
            Err(refusal) => Outcome::refused(&refusal),
        }
    }

    /// Only a command that asks the API fails when the settings are wrong.
    async fn execute(&self, command: Command, (folder, settings): Project<'_>) -> Result<Output, Failure> {
        match command {
            Command::List => Ok(list()),
            Command::Run(program) => process::run(program, folder),
            Command::Code(code) => write(code, folder, settings),
            Command::Api(asked) => ask((self.api)(settings?), asked, folder).await,
        }
    }
}

/// Only a domain needs the settings, which say what its database is.
fn write(code: Code, folder: &Path, settings: Result<Config, ConfigError>) -> Result<Output, Failure> {
    match code {
        Code::Ai(Ai::Install) => ai::install(folder),
        Code::Version(change) => version::change(folder, change),
        Code::Make(code) => make(code, folder, settings),
    }
}

fn make(code: Make, folder: &Path, settings: Result<Config, ConfigError>) -> Result<Output, Failure> {
    match code {
        Make::Migration { name } if name == "idempotency" => migration::make_keys((folder, &settings?)),
        Make::Migration { name } => migration::make(&name, folder),
        Make::Resource(asking) => resource::make(asking, (folder, &settings?)),
        Make::Api { document } => api::make(&folder.join(document), (folder, &settings?)),
    }
}

async fn ask(app: App, asked: Asked, folder: &Path) -> Result<Output, Failure> {
    match asked {
        Asked::Inspect(question) => inspect::answer(question, app, folder),
        #[cfg(feature = "mcp")]
        Asked::Mcp => crate::mcp::serve(app.build()?, folder).await,
        Asked::Serve => serve(app).await,
        Asked::Stored(change) => store(app, change).await,
    }
}

async fn store(app: App, change: Stored) -> Result<Output, Failure> {
    match change {
        Stored::Cache(CacheChange::Clear) => clear(&app).await,
        Stored::Cache(CacheChange::Prune) => prune(&app.build()?).await,
        Stored::Db(Db::Reset) => migration::reset(&app).await,
        Stored::Db(Db::Seed) => seed(&app.build()?).await,
        Stored::Migrate { instead } => migration::run(&app, instead).await,
    }
}

/// The API writes its log on the standard output, until the process is told to stop.
async fn serve(app: App) -> Result<Output, Failure> {
    app.run().await.map(|()| Output::silent()).map_err(|error| Failure::new(error.to_string()))
}

async fn clear(app: &App) -> Result<Output, Failure> {
    app.cache().clear().await?;

    Ok(Output::new(json!({ "cleared": true }), "Cache cleared."))
}

async fn prune(api: &Api) -> Result<Output, Failure> {
    api.prune().await?;

    Ok(Output::new(json!({ "pruned": true }), "Expired entries deleted."))
}

async fn seed(api: &Api) -> Result<Output, Failure> {
    let seeded = api.seed().await?;
    let counts: Vec<String> = seeded.iter().map(|(name, count)| format!("{name}: {count} rows")).collect();
    let text = format!("Seeded {}", counts.join(", "));
    let counted: Map<_, _> = seeded.into_iter().map(|(name, count)| (name, count.into())).collect();
    let nothing = "Nothing to seed: add a seed with `.seeds(...)` in src/bootstrap/app.rs.";

    Ok(Output::new(json!({ "seeded": counted }), if counts.is_empty() { nothing } else { &text }))
}

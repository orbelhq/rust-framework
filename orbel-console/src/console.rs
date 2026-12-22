use std::error::Error;
use std::ffi::OsString;
use std::path::Path;
use std::process::ExitCode;

use clap::Parser;
use futures_util::FutureExt;
use futures_util::future::BoxFuture;
use orbel::{Api, Cache, Config, ConfigError};
use serde_json::json;
use sqlx::migrate::Migrator;

use crate::command::{Ai, CacheChange, Code, Command, Inspect, Line, Make, Stored};
use crate::output::{Failure, Outcome, Output};
use crate::{ai, api, inspect, mcp, migration, resource, version};

/// What the project does with its settings.
type Task<T> = Box<dyn Fn(Config) -> BoxFuture<'static, Result<T, Failure>> + Send + Sync>;

/// The commands of one project.
///
/// ```no_run
/// use std::error::Error;
/// use std::process::ExitCode;
///
/// use orbel::{Api, App, Config, Storage};
/// use orbel_console::Console;
///
/// async fn api(config: Config) -> Result<Api, Box<dyn Error>> {
///     Ok(App::new(config).build()?)
/// }
///
/// async fn seed(config: Config) -> Result<(), Box<dyn Error>> {
///     let storage = Storage::open(&config).await?;
///     // Create the rows with the use cases of each domain.
///     Ok(())
/// }
///
/// #[tokio::main(flavor = "current_thread")]
/// async fn main() -> ExitCode {
///     Console::new(api).seed(seed).run(std::env::args_os()).await
/// }
/// ```
pub struct Console {
    api: Task<Api>,
    seed: Option<Task<()>>,
    migrations: Option<Migrator>,
}

impl Console {
    /// The commands of the API that `api` builds from the settings.
    #[must_use]
    pub fn new<F>(api: impl Fn(Config) -> F + Send + Sync + 'static) -> Self
    where
        F: Future<Output = Result<Api, Box<dyn Error>>> + Send + 'static,
    {
        Self { api: task(api), seed: None, migrations: None }
    }

    /// The same commands, with the migrations of the project, `sqlx::migrate!("database/migrations")`, for
    /// `orbel migrate`.
    #[must_use]
    pub fn migrations(self, migrations: Migrator) -> Self {
        Self { migrations: Some(migrations), ..self }
    }

    /// The same commands, with what fills the tables, for `orbel db seed`.
    #[must_use]
    pub fn seed<F>(self, seed: impl Fn(Config) -> F + Send + Sync + 'static) -> Self
    where
        F: Future<Output = Result<(), Box<dyn Error>>> + Send + 'static,
    {
        Self { seed: Some(task(seed)), ..self }
    }

    /// Runs the command of the arguments, the first of which is the name of the program, with the settings of `.env`
    /// and of the environment.
    pub fn run(&self, arguments: impl IntoIterator<Item = OsString>) -> impl Future<Output = ExitCode> + Send {
        let arguments = arguments.into_iter().collect();

        async { self.answer(arguments, settings).await.print().into() }
    }

    /// The outcome of a command with these settings, for tests: `call(config, &["orbel", "routes"])`.
    pub async fn call(&self, config: Config, arguments: &[&str]) -> Outcome {
        self.answer(arguments.iter().map(OsString::from).collect(), || Ok(config)).await
    }

    async fn answer(
        &self,
        arguments: Vec<OsString>,
        settings: impl FnOnce() -> Result<Config, ConfigError> + Send,
    ) -> Outcome {
        match Line::try_parse_from(arguments) {
            Ok(line) => Outcome::of(self.execute(line.command, settings).await, line.json),
            Err(refusal) => Outcome::refused(&refusal),
        }
    }

    /// A command that writes code needs no settings: it runs even when they are wrong.
    async fn execute(
        &self,
        command: Command,
        settings: impl FnOnce() -> Result<Config, ConfigError> + Send,
    ) -> Result<Output, Failure> {
        match command {
            Command::Code(code) => write(code),
            Command::Inspect(question) => self.inspect(question, settings()?).await,
            Command::Stored(change) => self.change(change, settings()?).await,
        }
    }

    async fn inspect(&self, question: Inspect, config: Config) -> Result<Output, Failure> {
        let api = (self.api)(config).await?;

        match question {
            Inspect::Mcp => mcp::serve(api.openapi().clone()).await,
            Inspect::Routes => Ok(inspect::routes(api.openapi())),
            Inspect::Openapi { output } => inspect::document(api.openapi(), output.as_deref()),
        }
    }

    async fn change(&self, change: Stored, config: Config) -> Result<Output, Failure> {
        match change {
            Stored::Cache(change) => empty(&Cache::new(config.cache_path), change).await,
            Stored::Db(_) => self.fill(config).await,
            Stored::Migrate { instead } => migration::run(self.migrations.as_ref(), &config, instead).await,
        }
    }

    async fn fill(&self, config: Config) -> Result<Output, Failure> {
        let seed = self.seed.as_ref().ok_or_else(|| Failure::new("Nothing to seed: call `Console::seed`."))?;
        seed(config).await?;

        Ok(Output { json: json!({ "seeded": true }), text: String::from("Tables seeded.") })
    }
}

fn write(code: Code) -> Result<Output, Failure> {
    match code {
        Code::Ai(Ai::Install { folder }) => ai::install(&folder),
        Code::Make(code) => make(code),
        Code::Version { folder, change } => version::change(&folder, change),
    }
}

fn make(code: Make) -> Result<Output, Failure> {
    match code {
        Make::Migration { name, folder } => migration::make(&name, &folder),
        Make::Resource(asked) => resource::make(&asked),
        Make::Api { document, folder } => api::make(&document, &folder),
    }
}

/// The settings of the project that the command runs in.
fn settings() -> Result<Config, ConfigError> {
    Config::load(Path::new(".env"))
}

/// The work, with an error that another thread can hold.
fn task<T: 'static, F>(work: impl Fn(Config) -> F + Send + Sync + 'static) -> Task<T>
where
    F: Future<Output = Result<T, Box<dyn Error>>> + Send + 'static,
{
    Box::new(move |config| work(config).map(in_words).boxed())
}

fn in_words<T>(done: Result<T, Box<dyn Error>>) -> Result<T, Failure> {
    done.map_err(|error| Failure::new(error.to_string()))
}

async fn empty(cache: &Cache, change: CacheChange) -> Result<Output, Failure> {
    let (text, emptied) = match change {
        CacheChange::Clear => ("Cache cleared.", cache.clear().await),
        CacheChange::Prune => ("Cache pruned.", cache.prune().await),
    };
    emptied?;

    Ok(Output { json: json!({ "done": true }), text: text.to_owned() })
}

impl std::fmt::Debug for Console {
    fn fmt(&self, formatter: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        formatter.debug_struct("Console").field("migrations", &self.migrations).finish_non_exhaustive()
    }
}

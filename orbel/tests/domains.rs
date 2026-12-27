//! The domains of a project, which `orbel::project!()` finds and [`App::domains`] serves.

use std::error::Error;

use orbel::testing::Client;
use orbel::{App, Config, Domain, NoContent, RouteError, Routes, StatusCode, get};
use serde_json::{Value, json};

type Test = Result<(), Box<dyn Error + Send + Sync>>;
type Entry = fn(&App) -> Routes;

/// The cases that the core of every language proves. `orbel-macros` proves those that are refused.
const CASES: &str = include_str!("domains.json");

/// The entries that the cases serve, whose path names each one.
const ENTRIES: [(&str, &str, Entry); 5] = [
    ("orders", "module:1", |_| answering("/orders-module-1")),
    ("orders", "routes:1", |_| answering("/orders-routes-1")),
    ("orders", "routes:2", |_| answering("/orders-routes-2")),
    ("users", "routes:1", |_| answering("/users-routes-1")),
    ("users", "routes:2", |_| answering("/users-routes-2")),
];

mod bootstrap {
    use orbel::App;

    pub(crate) fn configure(app: App) -> App {
        app.versions(2).routes(|_| crate::answering("/webhook"))
    }
}

orbel::project!();

async fn nothing() -> NoContent {
    NoContent
}

fn answering(path: &str) -> Routes {
    Routes::new([get(path, nothing)])
}

/// The domain with the entries of a case, where a version has its module in place of its routes: in Rust, the file of
/// the domain exports one of them.
fn domain(name: &'static str, entries: &[Value]) -> Domain {
    let known = ENTRIES.iter().filter(|(of, entry, _)| *of == name && entries.contains(&json!(entry)));
    let known = known.filter(|(_, entry, _)| {
        !entries.contains(&json!(entry.replace("routes", "module"))) || entry.starts_with("module")
    });

    known.fold(Domain::new(name), |domain, (_, entry, routes)| {
        domain.entry(if entry.ends_with('1') { 1 } else { 2 }, *routes)
    })
}

/// The domains of a case, in the order of their names.
fn domains(case: &Value) -> Vec<Domain> {
    let written = |name| case.pointer(&format!("/domains/{name}")).and_then(Value::as_array);

    ["orders", "users"].into_iter().filter_map(|name| Some(domain(name, written(name)?))).collect()
}

/// The paths that the case serves, such as `/v1/users-routes-1`.
fn paths(case: &Value) -> Vec<String> {
    let versions = case.get("served").and_then(Value::as_object).into_iter().flatten();
    let entries = versions.flat_map(|(version, entries)| {
        entries.as_array().into_iter().flatten().filter_map(Value::as_str).map(move |entry| (version, entry))
    });

    entries.map(|(version, entry)| format!("/v{version}/{}", entry.replace([' ', ':'], "-"))).collect()
}

/// The entries that the case does not serve yet, as Rust names them.
fn pending(case: &Value) -> Vec<String> {
    let entries = case.get("pending").and_then(Value::as_array).into_iter().flatten().filter_map(Value::as_str);

    entries.map(|entry| entry.replace(" routes:", "::routes_v")).collect()
}

#[test]
fn serves_the_domains_as_every_language_does() -> Test {
    let cases: Value = serde_json::from_str(CASES)?;
    let cases = cases.get("cases").and_then(Value::as_array).ok_or("no cases")?;

    for case in cases.iter().filter(|case| case.get("refused").is_none()) {
        let opened = case.get("opened").and_then(Value::as_u64).ok_or("no version")?;
        let api = App::new(Config::default()).versions(u32::try_from(opened)?).domains(domains(case)).build()?;
        let served: Vec<String> = api.endpoints().iter().map(|endpoint| endpoint.path.clone()).collect();

        assert_eq!(served, paths(case), "{case}");
        assert_eq!(api.pending(), pending(case), "{case}");
    }

    Ok(())
}

/// The macro reads the `src/` of the crate that calls it: this one has no domain. `orbel-console` proves the domains of
/// a project.
#[tokio::test]
async fn serves_what_the_project_adds() -> Test {
    let client = Client::new(api).await?;

    assert_eq!(client.get("/webhook").await?.status(), StatusCode::NO_CONTENT);
    Ok(())
}

#[test]
fn refuses_a_version_that_the_domains_do_not_answer_in() {
    let users = || Domain::new("users").entry(1, |_| answering("/users"));
    let named = App::new(Config::default()).version(3, |_| answering("/beta"));
    let closed = App::new(Config::default()).versions(0).domains([users()]);

    assert_eq!(named.domains([users()]).build().err(), Some(RouteError::Closed(3)));
    assert_eq!(closed.build().err(), Some(RouteError::Closed(1)));
}

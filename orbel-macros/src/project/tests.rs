use std::error::Error;
use std::fs;
use std::path::Path;

use serde_json::Value;
use tempfile::TempDir;

use super::api;

type Test = Result<(), Box<dyn Error>>;

/// The cases that the core of every language proves: `orbel` proves what they serve.
const CASES: &str = include_str!("../../../orbel/tests/domains.json");

/// The case that rustc refuses: a file imports a name once.
const TWICE: &str = "two entries of one version are refused";

/// A project with these files, by their path in `src/`.
fn project(files: &[(String, String)]) -> Result<TempDir, Box<dyn Error>> {
    let folder = tempfile::tempdir()?;

    for (path, code) in files {
        let path = folder.path().join(path);
        fs::create_dir_all(path.parent().ok_or("no folder")?)?;
        fs::write(path, code)?;
    }

    Ok(folder)
}

/// The domains that the function `api` serves, or why the crate does not compile.
fn served(files: &[(&str, &str)]) -> Result<String, Box<dyn Error>> {
    let files: Vec<_> = files.iter().map(|(path, code)| ((*path).to_owned(), (*code).to_owned())).collect();
    let project = project(&files)?;
    let code = api(project.path()).map_or_else(|refusal| refusal.to_string(), |code| code.to_string());

    Ok(code.split_once(". domains (").map(|(_, domains)| domains.replace(' ', "")).unwrap_or(code))
}

/// The file that holds an entry of a case, and what the domain exports of it.
fn entry(written: &str) -> (String, String) {
    let Some((kind, version)) = written.split_once(':') else {
        return (written.replace("controller", "handlers"), String::new());
    };
    let name = if version == "1" { String::from("routes") } else { format!("routes_v{}", version.replace('V', "")) };

    (kind.to_owned(), format!("pub(crate) use {kind}::{name};\n"))
}

/// The files of a domain of a case.
fn files((name, entries): (&String, &Value)) -> Vec<(String, String)> {
    let entries: Vec<_> = entries.as_array().into_iter().flatten().filter_map(Value::as_str).map(entry).collect();
    let exports = entries.iter().map(|(_, export)| export.as_str()).collect();
    let held = entries.iter().map(|(file, _)| (format!("{name}/{file}.rs"), String::new()));

    held.chain([(format!("{name}.rs"), exports)]).collect()
}

#[test]
fn refuses_what_every_language_refuses() -> Test {
    let cases: Value = serde_json::from_str(CASES)?;
    let cases = cases.get("cases").and_then(Value::as_array).ok_or("no cases")?;

    for case in cases.iter().filter(|case| case.get("name").is_some_and(|name| name != TWICE)) {
        let domains = case.get("domains").and_then(Value::as_object).ok_or("no domains")?;
        let project = project(&domains.iter().flat_map(files).collect::<Vec<_>>())?;

        assert_eq!(api(project.path()).is_err(), case.get("refused").is_some(), "{case}");
    }

    Ok(())
}

#[test]
fn gives_the_entries_of_each_domain_in_the_order_of_their_names() -> Test {
    let users = "mod handlers;\nmod routes;\npub(crate) use routes::{routes, listed as routes_v2};\n";
    let orders = "pub(crate) use module::*;\npub(crate) fn routes_v10(app: &App) -> Routes {}\nfn routes_view() {}\n";
    let files = [
        ("users.rs", users),
        ("orders.rs", orders),
        ("lib.rs", "fn routes() {}"),
        ("main.rs", "fn routes() {}"),
        ("bootstrap/handlers.rs", ""),
        ("database/handlers.rs", ""),
        ("bin/handlers.rs", ""),
        ("notes.md", "routes"),
    ];

    assert_eq!(
        served(&files)?,
        "[::orbel::Domain::new(\"orders\").entry(10u32,crate::orders::routes_v10),\
         ::orbel::Domain::new(\"users\").entry(1u32,crate::users::routes).entry(2u32,crate::users::routes_v2)])}"
    );
    Ok(())
}

#[test]
fn serves_a_project_without_domains() -> Test {
    assert_eq!(served(&[("lib.rs", "")])?, "[])}");
    Ok(())
}

/// The project places the routes out of every version itself.
#[test]
fn lets_the_webhooks_answer_for_a_domain() -> Test {
    let files = [("payments.rs", "pub(crate) use routes::webhooks;"), ("payments/handlers.rs", "")];

    assert_eq!(served(&files)?, "[::orbel::Domain::new(\"payments\")])}");
    Ok(())
}

#[test]
fn says_what_to_write_in_place_of_what_it_refuses() -> Test {
    let nobody = "the domain `users` answers nobody: export `routes`, of its `module.rs` or its `routes.rs`, in \
                  src/users.rs";
    let unversioned = "`users::routes_v1` names no version: write `routes` for version 1, `routes_v2` for version 2";

    assert_eq!(served(&[("users.rs", ""), ("users/handlers/list.rs", "")])?, nobody);
    assert_eq!(served(&[("users.rs", ""), ("users/http/handlers.rs", "")])?, nobody);
    // Without `src/users.rs`, rustc reads nothing of the folder.
    assert_eq!(served(&[("users/interfaces/routes.rs", "")])?, nobody);
    assert_eq!(served(&[("users.rs", "use routes::{routes, routes_v1};")])?, unversioned);
    assert_eq!(served(&[("my-users.rs", "fn routes() {}")])?, "src/my-users.rs has not the name of a module");
    assert!(served(&[("users.rs", "fn {")])?.starts_with("src/users.rs does not parse: "));
    Ok(())
}

#[test]
fn needs_the_folder_of_the_code() {
    let refused = api(Path::new("missing")).map_err(|refusal| refusal.to_string());

    assert!(refused.is_err_and(|reason| reason.starts_with("missing: No such file")));
}

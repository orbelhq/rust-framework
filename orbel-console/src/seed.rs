use std::path::Path;
use std::slice;

use minijinja::value::Serde;
use orbel::Api;
use orbel_check::vague_word;
use serde_json::{Map, json};
use syn::Ident;

use crate::edit::{end_of, imported, inserted, seeded};
use crate::output::{Failure, Output};
use crate::project::{Source, create, format, read, write};
use crate::resource::filled;

/// The file of the project that sets what every domain shares, and the seeds.
const APP: &str = "src/bootstrap/app.rs";

/// The file of the project that declares its modules: only the root of a crate may hold `pub(crate) mod seeds`.
const LIBRARY: &str = "src/lib.rs";

/// Adds the rows of the seeds of the API.
pub(crate) async fn run(api: &Api) -> Result<Output, Failure> {
    let seeded = api.seed().await?;
    let counts: Vec<String> = seeded.iter().map(|(name, count)| format!("{name}: {count} rows")).collect();
    let text = format!("Seeded {}", counts.join(", "));
    let counted: Map<_, _> = seeded.into_iter().map(|(name, count)| (name, count.into())).collect();
    let nothing = "Nothing to seed: write a seed with `cargo orbel make seed users`.";

    Ok(Output::new(json!({ "seeded": counted }), if counts.is_empty() { nothing } else { &text }))
}

/// Creates a seed, declares its module and adds it after the other seeds of the API.
pub(crate) fn make(name: &str, folder: &Path) -> Result<Output, Failure> {
    let path = format!("src/database/seeds/{name}.rs");
    check(name, &path, folder)?;
    let words = Serde(json!({ "name": name })).into();
    let seed = (path, filled(include_str!("../templates/seed.rs.jinja"), &words)?);
    let changed = [declared(name, folder)?, run_by_the_api(name, folder)?];
    create(folder, &seed)?;
    changed.iter().try_for_each(|file| write(folder, file))?;
    format(folder)?;

    Ok(Output::written(
        &[slice::from_ref(&seed), &changed].concat(),
        "Write its rows, then add them: cargo orbel db seed",
    ))
}

fn check(name: &str, path: &str, folder: &Path) -> Result<(), Failure> {
    if !is_name(name) {
        return Err(Failure::new(format!("{name:?} is not a name of rows such as orders.")));
    }

    if folder.join(path).exists() {
        return Err(Failure::new(format!("{path} already exists.")));
    }

    Ok(())
}

fn is_name(name: &str) -> bool {
    let is_snake = name.bytes().all(|byte| matches!(byte, b'a'..=b'z' | b'0'..=b'9' | b'_'));

    is_snake && syn::parse_str::<Ident>(name).is_ok() && vague_word(name).is_none()
}

/// The library with the module of one more seed.
fn declared(name: &str, folder: &Path) -> Result<Source, Failure> {
    let missing = || Failure::new(format!("{LIBRARY} has a `mod database` without `mod seeds {{ ... }}` in it."));
    let code = seeded(&read(folder, LIBRARY)?, name)?.ok_or_else(missing)?;

    Ok((LIBRARY.to_owned(), code))
}

/// The API with one more seed, after the others.
fn run_by_the_api(name: &str, folder: &Path) -> Result<Source, Failure> {
    let code = read(folder, APP)?;
    let missing = || Failure::new(format!("{APP} declares no API: its function `app` returns the `App`."));
    let end = end_of("app", &code)?.ok_or_else(missing)?;
    let code = inserted(&code, end, &format!("\n.seeds(seeds::{name})"));
    let import = "database::seeds";

    Ok((APP.to_owned(), if code.contains(import) { code } else { imported(&code, import)? }))
}

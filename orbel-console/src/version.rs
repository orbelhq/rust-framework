use std::ffi::OsStr;
use std::fs;
use std::path::Path;

use regex::Regex;
use serde_json::json;
use time::{Date, UtcDateTime};

use crate::calls::{Call, call};
use crate::command::VersionChange;
use crate::edit::{declared, inserted};
use crate::output::{Failure, Output};
use crate::project::{Source, cargo, format, read, write};

/// The file of the project that declares each version.
const VERSIONS: &str = "src/routes.rs";

pub(crate) fn change(folder: &Path, change: VersionChange) -> Result<Output, Failure> {
    match change {
        VersionChange::New => start(folder),
        VersionChange::Deprecate { version, sunset } => deprecate(folder, version, sunset),
    }
}

/// Copies the last version as the next one, and declares it after the last one.
fn start(folder: &Path) -> Result<Output, Failure> {
    let last = last(folder)?;
    let sources = next(folder, last)?;
    sources.iter().try_for_each(|source| write(folder, source))?;
    format(folder)?;
    let file = path(last + 1);
    let next = format!("Change in {file} only what breaks clients; v{last} keeps working.");
    let text = format!("Created: {file}\nUpdated: {VERSIONS}\n{next}");

    Ok(Output { json: json!({ "files": [file, VERSIONS], "next": next }), text })
}

/// The code of the version that follows the last one, and of the file that declares it.
fn next(folder: &Path, last: u32) -> Result<[Source; 2], Failure> {
    let routes = renamed(&read(folder, &path(last))?, last)?;
    let versions = registered(&read(folder, VERSIONS)?, last)?;
    let versions = declared(&versions, &format!("v{}", last + 1))?;

    Ok([(path(last + 1), routes), (VERSIONS.to_owned(), versions)])
}

/// The file of the routes of a version.
pub(crate) fn path(version: u32) -> String {
    format!("src/routes/v{version}.rs")
}

/// The number of the last version that has a file.
pub(crate) fn last(folder: &Path) -> Result<u32, Failure> {
    let files = fs::read_dir(folder.join("src/routes")).into_iter().flatten().flatten();
    let versions = files.filter_map(|file| number(&file.file_name()));

    versions.max().ok_or_else(|| Failure::new("No src/routes/v1.rs: there is no version to start from."))
}

/// The number in the name of a file such as `v2.rs`.
fn number(file: &OsStr) -> Option<u32> {
    file.to_str()?.strip_prefix('v')?.strip_suffix(".rs")?.parse().ok()
}

/// The code of a version for the next one, with what its comments say of its number.
fn renamed(code: &str, last: u32) -> Result<String, Failure> {
    let number = Regex::new(&format!(r"(?i)(\bv|\bversion ){last}\b"))?;

    Ok(number.replace_all(code, format!("${{1}}{}", last + 1)).into_owned())
}

fn registered(code: &str, last: u32) -> Result<String, Failure> {
    let Call { whole, rest } = declaration(code, last)?;
    let routes = renamed(code.get(rest).unwrap_or_default(), last)?;

    Ok(inserted(code, whole.end, &format!("\n.version({}, {routes})", last + 1)))
}

fn declaration(code: &str, version: u32) -> Result<Call, Failure> {
    let missing = || Failure::new(format!("{VERSIONS} has no `.version({version}, ...)`: give a version of the API."));

    call(code, "version", version)?.ok_or_else(missing)
}

/// Announces the end of a version from today, in place of what was announced before.
fn deprecate(folder: &Path, version: u32, sunset: Option<Date>) -> Result<Output, Failure> {
    let today = UtcDateTime::now().date();

    if sunset.is_some_and(|sunset| sunset <= today) {
        return Err(Failure::new("The version must stop answering after today."));
    }

    let code = announced(&read(folder, VERSIONS)?, version, &dates(today, sunset))?;
    cargo(folder, &["add", "--quiet", "time", "--features", "macros"])?;
    write(folder, &(VERSIONS.to_owned(), code))?;
    format(folder)?;

    Ok(deprecated(version, sunset))
}

/// The dates as code writes them.
fn dates(since: Date, sunset: Option<Date>) -> String {
    let sunset = sunset.map_or_else(|| String::from("None"), |sunset| format!("Some({})", date(sunset)));

    format!("{}, {sunset}", date(since))
}

fn date(day: Date) -> String {
    format!("time::macros::date!({day})")
}

fn announced(code: &str, version: u32, dates: &str) -> Result<String, Failure> {
    let earlier = call(code, "deprecate", version)?.map_or(0..0, |earlier| earlier.whole);
    let mut code = code.to_owned();
    code.replace_range(earlier, "");
    let end = declaration(&code, version)?.whole.end;

    Ok(inserted(&code, end, &format!("\n.deprecate({version}, {dates})")))
}

fn deprecated(version: u32, sunset: Option<Date>) -> Output {
    let stop = sunset.map(|sunset| format!(" and Sunset {sunset}")).unwrap_or_default();
    let next = format!("Every v{version} response now carries the header Deprecation{stop}.");
    let text = format!("Updated: {VERSIONS}\n{next}");

    Output { json: json!({ "files": [VERSIONS], "next": next }), text }
}

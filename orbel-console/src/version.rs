use std::path::Path;

use regex::Regex;
use serde_json::json;
use time::{Date, UtcDateTime};

use crate::calls::{Call, call};
use crate::command::VersionChange;
use crate::edit::{self, inserted};
use crate::output::{Failure, Output};
use crate::project::{cargo, format, read, write};

/// The file of the project that lists the domains of each version.
pub(crate) const VERSIONS: &str = "src/routes/api.rs";

pub(crate) fn change(folder: &Path, change: VersionChange) -> Result<Output, Failure> {
    match change {
        VersionChange::New => start(folder),
        VersionChange::Deprecate { version, sunset } => deprecate(folder, version, sunset),
    }
}

/// Starts the next version with the domains of the last one, and serves it after the last one.
fn start(folder: &Path) -> Result<Output, Failure> {
    let last = last(folder)?;
    let code = copied(&read(folder, VERSIONS)?, last)?;
    write(folder, &(VERSIONS.to_owned(), registered(&code, last)?))?;
    format(folder)?;

    Ok(started(last))
}

fn started(last: u32) -> Output {
    let next = format!("Change in v{} only what breaks clients; v{last} keeps working.", last + 1);
    let text = format!("Updated: {VERSIONS}\n{next}");

    Output { json: json!({ "files": [VERSIONS], "next": next }), text }
}

/// The code with a list for the next version, the same as that of the last one.
fn copied(api: &str, last: u32) -> Result<String, Failure> {
    let (place, domains) = edit::version(api, last)?;

    Ok(inserted(api, place.end, &format!("\n\n{}", renamed(domains, last)?)))
}

/// The number of the last version of the project.
pub(crate) fn last(folder: &Path) -> Result<u32, Failure> {
    let missing = || Failure::new(format!("{VERSIONS} has no list `V1`: there is no version to start from."));

    edit::last(&read(folder, VERSIONS)?)?.ok_or_else(missing)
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

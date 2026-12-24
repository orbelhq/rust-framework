use std::path::Path;

use time::{Date, UtcDateTime};

use crate::command::VersionChange;
use crate::edit::{Call, calls, end_of, inserted};
use crate::output::{Failure, Output};
use crate::project::{format, read, write};

/// The file of the project that declares the domains of each version.
pub(crate) const API: &str = "src/bootstrap/routes.rs";

pub(crate) fn change(folder: &Path, change: VersionChange) -> Result<Output, Failure> {
    let code = read(folder, API)?;
    let (code, next) = match change {
        VersionChange::New => started(&code)?,
        VersionChange::Deprecate { version, sunset } => deprecated(&code, version, sunset)?,
    };
    let changed = [(API.to_owned(), code)];
    changed.iter().try_for_each(|file| write(folder, file))?;
    format(folder)?;

    Ok(Output::written(&changed, &next))
}

/// The number of the last version of the API, 0 when it has none.
pub(crate) fn last(code: &str) -> Result<u32, Failure> {
    Ok(calls(code, "version")?.iter().map(|call| call.version).max().unwrap_or_default())
}

/// The code with the routes of one more domain, after the others of the version.
pub(crate) fn served(code: &str, version: u32, routes: &str) -> Result<String, Failure> {
    let calls = calls(code, "version")?;
    let after = calls.iter().rfind(|call| call.version == version).or_else(|| calls.last());
    let missing = || Failure::new(format!("{API} declares no API: its function `api` returns the `App`."));
    let place = after.map_or_else(|| end_of("api", code), |call| Ok(Some(call.place.end)))?.ok_or_else(missing)?;

    Ok(inserted(code, place, &format!("\n.version({version}, {routes})")))
}

/// The code with the next version, which serves the domains of the last one.
fn started(code: &str) -> Result<(String, String), Failure> {
    let calls = calls(code, "version")?;
    let end = calls.last().map(|call| call.place.end);
    let end = end.ok_or_else(|| Failure::new(format!("{API} has no `.version(1, ...)` to start from.")))?;
    let last = last(code)?;
    let copied = calls.iter().filter(|call| call.version == last).map(|call| next(code, call));
    let copied: String = copied.collect();

    Ok((
        inserted(code, end, &copied),
        format!("Change in v{} only what breaks clients; v{last} keeps working.", last + 1),
    ))
}

/// The same call for the version that follows its own.
fn next(code: &str, call: &Call) -> String {
    let arguments: Vec<&str> = call.arguments.iter().filter_map(|argument| code.get(argument.clone())).collect();

    format!("\n.version({}, {})", call.version + 1, arguments.join(", "))
}

/// The code that announces the end of a version, from today unless it was announced before.
fn deprecated(code: &str, version: u32, sunset: Option<Date>) -> Result<(String, String), Failure> {
    let today = UtcDateTime::now().date();

    if sunset.is_some_and(|sunset| sunset <= today) {
        return Err(Failure::new("The version must stop answering after today."));
    }

    let earlier = calls(code, "deprecate")?.into_iter().find(|call| call.version == version);
    let since = earlier.as_ref().and_then(|call| code.get(call.arguments.first()?.clone()));
    let since = since.map_or_else(|| format!("\"{today}\""), str::to_owned);
    let stop = sunset.map_or_else(|| String::from("None"), |sunset| format!("Some(\"{sunset}\")"));
    let mut kept = code.to_owned();
    kept.replace_range(earlier.map_or(0..0, |call| call.place), "");
    let announcement = format!("\n.deprecate({version}, {since}, {stop})");

    Ok((inserted(&kept, end_of_version(&kept, version)?, &announcement), told(version, sunset)))
}

/// Where the last domain of a version ends.
fn end_of_version(code: &str, version: u32) -> Result<usize, Failure> {
    let last = calls(code, "version")?.into_iter().rfind(|call| call.version == version);
    let missing = || Failure::new(format!("{API} has no `.version({version}, ...)`: give a version of the API."));

    last.map(|call| call.place.end).ok_or_else(missing)
}

fn told(version: u32, sunset: Option<Date>) -> String {
    let stop = sunset.map(|sunset| format!(" and Sunset {sunset}")).unwrap_or_default();

    format!("Every v{version} response now carries the header Deprecation{stop}.")
}

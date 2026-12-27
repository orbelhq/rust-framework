use std::path::Path;

use time::{Date, UtcDateTime};

use crate::command::VersionChange;
use crate::edit::{calls, end_of, inserted};
use crate::output::{Failure, Output};
use crate::project::{format, read, write};

/// The file of the project that says what it adds to Orbel, in its function `configure`.
pub(crate) const APP: &str = "src/bootstrap/app.rs";

pub(crate) fn change(folder: &Path, change: VersionChange) -> Result<Output, Failure> {
    let code = read(folder, APP)?;
    let (code, next) = match change {
        VersionChange::New => started(&code)?,
        VersionChange::Deprecate { version, sunset } => deprecated(&code, version, sunset)?,
    };
    let changed = [(APP.to_owned(), code)];
    changed.iter().try_for_each(|file| write(folder, file))?;
    format(folder)?;

    Ok(Output::written(&changed, &next))
}

/// The number of the last version that the API opens: 1 when the project says nothing.
pub(crate) fn last(code: &str) -> Result<u32, Failure> {
    Ok(calls(code, "versions")?.first().map_or(1, |call| call.version))
}

/// The code that opens the versions up to this one, before the line that ends one of them.
pub(crate) fn opened(code: &str, version: u32) -> Result<String, Failure> {
    let opening = format!("\n.versions({version})");
    let mut code = code.to_owned();

    if let Some(call) = calls(&code, "versions")?.first() {
        code.replace_range(call.place.clone(), &opening);

        return Ok(code);
    }

    let ended = calls(&code, "deprecate")?.first().map(|call| call.place.start);

    Ok(inserted(&code, ended.map_or_else(|| end(&code), Ok)?, &opening))
}

/// Where the API that the project configures ends.
pub(crate) fn end(code: &str) -> Result<usize, Failure> {
    end_of("configure", code)?
        .ok_or_else(|| Failure::new(format!("{APP} declares no API: its function `configure` returns the `App`.")))
}

/// The code with the next version, where each domain answers as in the last one.
fn started(code: &str) -> Result<(String, String), Failure> {
    let last = last(code)?;
    let next = last + 1;

    Ok((
        opened(code, next)?,
        format!(
            "v{next} answers as v{last}: export `routes_v{next}` from a domain that changes. v{last} keeps working."
        ),
    ))
}

/// The code that announces the end of a version, from today unless it was announced before.
fn deprecated(code: &str, version: u32, sunset: Option<Date>) -> Result<(String, String), Failure> {
    let today = UtcDateTime::now().date();
    check(last(code)?, version, sunset.is_none_or(|sunset| sunset > today))?;
    let earlier = calls(code, "deprecate")?.into_iter().find(|call| call.version == version);
    let since = earlier.as_ref().and_then(|call| code.get(call.arguments.first()?.clone()));
    let since = since.map_or_else(|| format!("\"{today}\""), str::to_owned);
    let stop = sunset.map_or_else(|| String::from("None"), |sunset| format!("Some(\"{sunset}\")"));
    let mut kept = code.to_owned();
    kept.replace_range(earlier.map_or(0..0, |call| call.place), "");
    let announcement = format!("\n.deprecate({version}, {since}, {stop})");

    Ok((inserted(&kept, end(&kept)?, &announcement), told(version, sunset)))
}

/// Refuses to end a version that the API does not open, or before tomorrow.
fn check(last: u32, version: u32, ends_later: bool) -> Result<(), Failure> {
    if !(1..=last).contains(&version) {
        return Err(Failure::new(format!("The last version is {last}: give a version of the API.")));
    }

    if ends_later { Ok(()) } else { Err(Failure::new("The version must stop answering after today.")) }
}

fn told(version: u32, sunset: Option<Date>) -> String {
    let stop = sunset.map(|sunset| format!(" and Sunset {sunset}")).unwrap_or_default();

    format!("Every v{version} response now carries the header Deprecation{stop}.")
}

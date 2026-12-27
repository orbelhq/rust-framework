//! The macro where a crate calls it, on types that stand for those of Orbel.

// The code of the macro names `::orbel`.
extern crate self as orbel;

/// The settings of the API.
#[derive(Debug)]
pub struct Config;

/// A domain, which the macro gives by its name.
#[derive(Debug)]
pub struct Domain(&'static str);

impl Domain {
    /// The domain of this name.
    #[must_use]
    pub const fn new(name: &'static str) -> Self {
        Self(name)
    }
}

/// What the API received, in order.
#[derive(Debug)]
pub struct App(Vec<&'static str>);

impl App {
    /// An API without anything.
    #[must_use]
    pub const fn new(_: Config) -> Self {
        Self(Vec::new())
    }

    /// Serves the domains.
    #[must_use]
    pub fn domains<const COUNT: usize>(mut self, domains: [Domain; COUNT]) -> Self {
        self.0.extend(domains.map(|domain| domain.0));
        self
    }
}

mod bootstrap {
    use crate::App;

    pub(crate) fn configure(mut app: App) -> App {
        app.0.push("configure");
        app
    }
}

orbel_macros::project!();

/// The folder of this crate has two modules beside `lib.rs`.
#[test]
fn reads_the_folder_of_the_crate_that_calls_it() {
    assert_eq!(api(Config).0, ["configure", "domain", "project"]);
}

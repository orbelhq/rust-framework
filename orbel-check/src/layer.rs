use std::path::Path;

/// A layer of a domain: the module of that name below its façade.
#[derive(Debug)]
pub(crate) struct Layer {
    pub(crate) name: &'static str,
    /// The names that its files never use: the layers over it, HTTP except in `interface`, and SQL except in
    /// `infrastructure`. A model still derives `sqlx::FromRow`: the content of an attribute is not a use.
    refused: &'static [&'static str],
}

static LAYERS: [Layer; 4] = [
    Layer { name: "interface", refused: &["infrastructure", "sqlx"] },
    Layer { name: "application", refused: &["interface", "http", "hyper", "axum", "tower", "sqlx"] },
    Layer {
        name: "domain",
        refused: &["interface", "application", "infrastructure", "http", "hyper", "axum", "tower", "sqlx"],
    },
    Layer { name: "infrastructure", refused: &["interface", "application", "http", "hyper", "axum", "tower"] },
];

/// The names of `orbel` that are of HTTP: only `interface` uses them, as it does the crates.
const HTTP: [&str; 19] = [
    "Created",
    "Form",
    "HeaderMap",
    "HeaderName",
    "HeaderValue",
    "Json",
    "Method",
    "NoContent",
    "Path",
    "Precondition",
    "Problem",
    "Query",
    "Resource",
    "Result",
    "Router",
    "State",
    "StatusCode",
    "Target",
    "header",
];

impl Layer {
    pub(crate) fn refuses(&self, name: &str) -> bool {
        self.refused.contains(&name)
    }

    /// The name of HTTP that a path takes from `orbel`, if the layer must not know it. A type of the project may have
    /// the same name.
    pub(crate) fn refused_from_core<'path>(&self, path: &'path [String]) -> Option<&'path str> {
        let name = path.strip_prefix(&[String::from("orbel")])?.first()?.as_str();

        (self.refuses("http") && HTTP.contains(&name)).then_some(name)
    }
}

/// Where a file of a layer sits in its crate.
#[derive(Debug)]
pub(crate) struct Place {
    pub(crate) layer: &'static Layer,
    /// The modules from the crate to the file: `users`, `application`, `seed`.
    modules: Vec<String>,
    /// How many of them lead to the façade of the domain: `users` alone.
    facade: usize,
}

impl Place {
    /// The place of a file of a layer: `src/users/application.rs`, or a file under `src/users/application/`.
    pub(crate) fn of(file: &Path) -> Option<Self> {
        let path = file.with_extension("");
        let names: Vec<String> = path.iter().map(|part| part.to_string_lossy().into_owned()).collect();
        let start = names.iter().position(|name| name == "src").map_or(0, |index| index + 1);
        let modules = names.get(start..)?.to_vec();
        let facade = modules.iter().position(|module| layer(module).is_some())?;

        Some(Self { layer: layer(modules.get(facade)?)?, modules, facade })
    }

    /// What a path takes from the façade of the domain, if it goes through it: nothing when it names the façade itself.
    /// The path starts in a module written `depth` modules below the file.
    pub(crate) fn taken_from_facade(&self, path: &[String], depth: usize) -> Option<Vec<String>> {
        let full = self.full(path, depth)?;
        let facade = self.modules.get(..self.facade).filter(|facade| !facade.is_empty())?;

        full.strip_prefix(facade).map(<[String]>::to_vec)
    }

    /// The path from the crate, or `None` for one that starts elsewhere, such as in a dependency.
    fn full(&self, path: &[String], depth: usize) -> Option<Vec<String>> {
        if let Some(below) = path.strip_prefix(&[String::from("crate")]) {
            return Some(below.to_vec());
        }

        let relative = path.iter().take_while(|name| ["self", "super"].contains(&name.as_str())).count();
        let (moves, below) = path.split_at_checked(relative).filter(|(moves, _)| !moves.is_empty())?;
        let up = moves.iter().filter(|name| *name == "super").count();
        let around = [self.modules.as_slice(), &vec![String::from("mod"); depth]].concat();

        Some([around.get(..around.len().checked_sub(up)?)?, below].concat())
    }
}

/// The layer of this name.
pub(crate) fn layer(name: &str) -> Option<&'static Layer> {
    LAYERS.iter().find(|layer| layer.name == name)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::Place;

    fn place(file: &str) -> Option<&'static str> {
        Place::of(Path::new(file)).map(|place| place.layer.name)
    }

    #[test]
    fn knows_the_layer_of_a_file() {
        assert_eq!(place("src/users/application.rs"), Some("application"));
        assert_eq!(place("src/users/application/seed.rs"), Some("application"));
        assert_eq!(place("app/src/users/infrastructure.rs"), Some("infrastructure"));
        assert_eq!(place("src/users/domain/src.rs"), Some("domain"));
        assert_eq!(place("src/users.rs"), None);
        assert_eq!(place("application/src/users.rs"), None);
    }
}

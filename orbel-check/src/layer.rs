use std::ffi::OsStr;
use std::path::Path;

/// A layer of a domain: the module of that name below its façade.
#[derive(Debug)]
pub(crate) struct Layer {
    pub(crate) name: &'static str,
    /// The names that its files never use: the layers over it, and HTTP except in `interface`.
    refused: &'static [&'static str],
}

static LAYERS: [Layer; 4] = [
    Layer { name: "interface", refused: &["infrastructure"] },
    Layer { name: "application", refused: &["interface", "http", "hyper", "axum", "tower"] },
    Layer {
        name: "domain",
        refused: &["interface", "application", "infrastructure", "http", "hyper", "axum", "tower"],
    },
    Layer { name: "infrastructure", refused: &["interface", "application", "http", "hyper", "axum", "tower"] },
];

impl Layer {
    /// The layer of a file: `application.rs`, or a file under `application/`.
    pub(crate) fn of(file: &Path) -> Option<&'static Self> {
        LAYERS.iter().find(|layer| layer.holds(file))
    }

    fn holds(&self, file: &Path) -> bool {
        file.iter().any(|part| Path::new(part).file_stem() == Some(OsStr::new(self.name)))
    }

    pub(crate) fn refuses(&self, name: &str) -> bool {
        self.refused.contains(&name)
    }
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use super::Layer;

    fn layer(file: &str) -> Option<&'static str> {
        Layer::of(Path::new(file)).map(|layer| layer.name)
    }

    #[test]
    fn knows_the_layer_of_a_file() {
        assert_eq!(layer("src/users/application.rs"), Some("application"));
        assert_eq!(layer("src/users/application/seed.rs"), Some("application"));
        assert_eq!(layer("src/users/infrastructure.rs"), Some("infrastructure"));
        assert_eq!(layer("src/users.rs"), None);
    }
}

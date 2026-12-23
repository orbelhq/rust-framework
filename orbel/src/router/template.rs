use std::fmt;

/// The path that a route declares: `/users/{id}`. That of the root, `/`, is empty: a prefix is then the whole path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Template(String);

/// One part of a path, between two slashes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Segment<'path> {
    /// A word that the request repeats.
    Fixed(&'path str),
    /// A value of the request, by its name.
    Parameter(&'path str),
    /// A text that is neither, such as `{` or `x{id}`.
    Malformed(&'path str),
}

impl Template {
    pub(super) fn new(path: &str) -> Self {
        Self(if path == "/" { String::new() } else { path.to_owned() })
    }

    /// The same path under a prefix.
    pub(super) fn under(&self, prefix: &str) -> Self {
        Self(format!("{prefix}{}", self.0))
    }

    /// The parts of the path, after its first slash.
    pub(crate) fn segments(&self) -> impl Iterator<Item = Segment<'_>> {
        self.0.split('/').skip(1).map(Segment::parse)
    }

    /// The names of its parameters, in their order.
    pub(crate) fn names(&self) -> Vec<&str> {
        self.segments().filter_map(Segment::parameter).collect()
    }

    /// Tells whether a request can reach the path as it is written: a slash before each part, which is a word or a
    /// whole parameter, and no name twice.
    pub(super) fn is_well_formed(&self) -> bool {
        let mut names = self.names();
        names.sort_unstable();

        (self.0.is_empty() || self.0.starts_with('/'))
            && !self.segments().any(|segment| matches!(segment, Segment::Malformed(_)))
            && names.array_windows().all(|[name, next]| name != next)
    }

    /// The parts of the path of a request, still encoded, that are the values of the parameters.
    pub(super) fn values<'asked>(&self, asked: &'asked str) -> impl Iterator<Item = &'asked str> {
        let parts = self.segments().zip(asked.split('/').skip(1));

        parts.filter(|(segment, _)| segment.parameter().is_some()).map(|(_, value)| value)
    }
}

impl fmt::Display for Template {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        formatter.write_str(if self.0.is_empty() { "/" } else { &self.0 })
    }
}

impl<'path> Segment<'path> {
    fn parse(text: &'path str) -> Self {
        let Some(parameter) = text.strip_prefix('{').and_then(|rest| rest.strip_suffix('}')) else {
            return if is_word(text) { Self::Fixed(text) } else { Self::Malformed(text) };
        };

        if is_name(parameter) { Self::Parameter(parameter) } else { Self::Malformed(text) }
    }

    /// The name of a parameter.
    pub(crate) const fn parameter(self) -> Option<&'path str> {
        match self {
            Self::Parameter(name) => Some(name),
            _ => None,
        }
    }
}

impl fmt::Display for Segment<'_> {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Fixed(text) | Self::Malformed(text) => formatter.write_str(text),
            Self::Parameter(name) => write!(formatter, "{{{name}}}"),
        }
    }
}

/// Tells whether the text is a name for a parameter: letters, digits and underscores.
fn is_name(text: &str) -> bool {
    !text.is_empty() && text.bytes().all(|byte| byte.is_ascii_alphanumeric() || byte == b'_')
}

/// Tells whether the text stands for itself in the paths of Axum.
fn is_word(text: &str) -> bool {
    !text.is_empty() && !text.contains(['{', '}']) && !text.starts_with([':', '*'])
}

use std::collections::{BTreeMap, HashMap};
use std::error::Error;
use std::fmt;

use http::Method;

use super::Route;

/// The routes by the segments of their paths. A request walks it once: O(segments), whatever the number of routes,
/// unless a fixed segment and a parameter both lead further, where the fixed one is tried first.
#[derive(Debug, Default)]
pub(crate) struct Tree {
    literals: HashMap<String, Self>,
    parameter: Option<Box<Self>>,
    routes: BTreeMap<String, Route>,
}

/// A route that can never answer as it is written, found when the API is built.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RouteError {
    /// The path does not start with `/`, ends with `/`, has an empty segment, or a parameter that is not `{name}`.
    MalformedPath(String),
    /// The same method already answers the same paths, or another tool of the AI agents has the same name.
    Duplicate(String),
    /// The handler does not take as many [`Path`](crate::Path) as the path has parameters.
    Parameters(String),
}

/// A segment of the path of a route.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Segment {
    Literal(String),
    Parameter,
}

/// The route of a path and the values of its parameters, or the methods that the path takes.
#[derive(Debug)]
pub(crate) enum Match<'tree> {
    Route(&'tree Route, Vec<String>),
    OtherMethods(String),
    Nothing,
}

impl Tree {
    pub(crate) fn new(routes: impl IntoIterator<Item = Route>) -> Result<Self, RouteError> {
        routes.into_iter().try_fold(Self::default(), Self::with)
    }

    fn with(mut self, route: Route) -> Result<Self, RouteError> {
        let segments = segments(&route)?;
        let parameters = segments.iter().filter(|segment| **segment == Segment::Parameter).count();

        if parameters != route.taken {
            return Err(RouteError::Parameters(format!("{route:?}")));
        }

        segments.into_iter().fold(&mut self, Self::child).insert(route)?;
        Ok(self)
    }

    fn child(&mut self, segment: Segment) -> &mut Self {
        match segment {
            Segment::Literal(text) => self.literals.entry(text).or_default(),
            Segment::Parameter => self.parameter.get_or_insert_default(),
        }
    }

    fn insert(&mut self, route: Route) -> Result<(), RouteError> {
        let name = format!("{route:?}");

        match self.routes.insert(route.method.to_string(), route) {
            Some(_) => Err(RouteError::Duplicate(name)),
            None => Ok(()),
        }
    }

    pub(crate) fn find(&self, method: &Method, path: &[String]) -> Match<'_> {
        let mut parameters = Vec::new();

        let Some(leaf) = self.leaf(path, &mut parameters) else {
            return Match::Nothing;
        };

        leaf.route(method).map_or_else(
            || Match::OtherMethods(leaf.allowed()),
            |route| Match::Route(route, parameters.into_iter().cloned().collect()),
        )
    }

    /// The node of the path, when it has routes. `parameters` receives the segments that the parameters matched.
    fn leaf<'path>(&self, path: &'path [String], parameters: &mut Vec<&'path String>) -> Option<&Self> {
        let Some((segment, rest)) = path.split_first() else {
            return (!self.routes.is_empty()).then_some(self);
        };
        let fixed = self.literals.get(segment).and_then(|child| child.leaf(rest, parameters));

        fixed.or_else(|| self.parameter_leaf(segment, rest, parameters))
    }

    fn parameter_leaf<'path>(
        &self,
        segment: &'path String,
        rest: &'path [String],
        parameters: &mut Vec<&'path String>,
    ) -> Option<&Self> {
        let child = self.parameter.as_ref().filter(|_| !segment.is_empty())?;
        let depth = parameters.len();
        parameters.push(segment);
        let leaf = child.leaf(rest, parameters);

        if leaf.is_none() {
            parameters.truncate(depth);
        }

        leaf
    }

    /// The route of the method: a `HEAD` runs that of `GET`.
    fn route(&self, method: &Method) -> Option<&Route> {
        let name = if method == Method::HEAD { Method::GET.as_str() } else { method.as_str() };

        self.routes.get(name)
    }

    /// The methods of the path, for `Allow`.
    fn allowed(&self) -> String {
        let head = self.routes.contains_key(Method::GET.as_str()).then_some("HEAD");
        let methods: Vec<&str> = self.routes.keys().map(String::as_str).chain(head).chain(["OPTIONS"]).collect();

        methods.join(", ")
    }
}

/// The segments of the path of a route. The path `/` has none.
fn segments(route: &Route) -> Result<Vec<Segment>, RouteError> {
    let malformed = || RouteError::MalformedPath(format!("{route:?}"));
    let path = route.path.strip_prefix('/').ok_or_else(malformed)?;

    if path.is_empty() {
        return Ok(Vec::new());
    }

    path.split('/').map(segment).collect::<Option<_>>().ok_or_else(malformed)
}

/// The segment written `text`, `None` when it is malformed.
fn segment(text: &str) -> Option<Segment> {
    let name = text.strip_prefix('{').and_then(|rest| rest.strip_suffix('}'));
    let word = name.unwrap_or(text);
    let malformed = word.is_empty() || word.contains(['{', '}']);

    let segment = name.map_or_else(|| Segment::Literal(text.to_owned()), |_| Segment::Parameter);

    (!malformed).then_some(segment)
}

impl fmt::Display for RouteError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::MalformedPath(route) => write!(formatter, "the path of the route `{route}` is malformed"),
            Self::Duplicate(route) => write!(
                formatter,
                "the route `{route}` answers the same paths, or has the same tool name, as another one"
            ),
            Self::Parameters(route) => {
                write!(formatter, "the handler of `{route}` does not take one `Path` for each parameter of the path")
            }
        }
    }
}

impl Error for RouteError {}

/// A route that can never answer as it is written, found when the API is built.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum RouteError {
    /// The path does not start with `/`, ends with `/`, has an empty part, a parameter that is not written as
    /// `{name}`, or one name twice.
    #[error("the route `{0}` has a malformed path: write it as `/users/{{id}}`")]
    MalformedPath(String),
    /// Another route answers the same requests, or another tool of the AI agents has the same name.
    #[error("the route `{0}` answers the same requests, or has the same tool name, as another one")]
    Duplicate(String),
    /// Another route gives another name to the parameter at the same place, or reads it as another type.
    #[error("the route `{0}` names or types a parameter differently than another route at the same place")]
    Conflict(String),
    /// The handler does not take each parameter of the path in its [`Path`](crate::Path).
    #[error("the route `{0}` has a handler that does not take each parameter of the path in its `Path`")]
    Parameters(String),
    /// The JSON Schema of an input is not valid, for example because of the pattern of a field: the route, then the
    /// reason.
    #[error("the route `{0}` reads an input whose JSON Schema is not valid: {1}")]
    Input(String, String),
    /// It requires an `If-Match` that its handler does not check.
    #[error("the route `{0}` requires If-Match, but its handler takes no `Precondition`")]
    Precondition(String),
    /// It is idempotent but no `POST` nor `PATCH`, as HTTP says so of the others, or it is a tool: an AI agent sends no
    /// `Idempotency-Key`.
    #[error("the route `{0}` cannot be idempotent: it is neither a POST nor a PATCH, or it is a tool")]
    Idempotent(String),
    /// It is kept for a while by its client but is no `GET`, or for less than a second.
    #[error("the route `{0}` cannot be kept by its client: it is no GET, or its time is under a second")]
    Cache(String),
    /// The version has no route, a day is not written as `2026-12-20`, the version stops answering before it is
    /// deprecated, or its page is not written as `https://...`.
    #[error(
        "version {0} has no route to deprecate, a day not written as 2026-12-20, stops before it is deprecated, or \
         links a page not written as https://..."
    )]
    Deprecation(u32),
    /// A line names this version, or it is the first one, and [`App::versions`](crate::App::versions) does not open it
    /// to the domains.
    #[error("version {0} is not open: write `.versions({0})` in the function `configure`")]
    Closed(u32),
}

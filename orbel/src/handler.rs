use axum::handler::Handler;

use crate::openapi::{Describe, Operation};

/// The handler of a route: an async function whose arguments are extractors, and that answers a response.
///
/// Every function that Axum takes as a [`Handler`] and that Orbel [describes](DescribeHandler) is one: there is nothing
/// to implement. The compiler explains the rules of both when a function breaks one, such as this one, whose input
/// derives no `schemars::JsonSchema`:
///
/// ```compile_fail,E0277
/// use orbel::{Json, NoContent, Route, post};
///
/// #[derive(serde::Deserialize)]
/// struct CreateUser {
///     name: String,
/// }
///
/// async fn create(Json(input): Json<CreateUser>) -> NoContent {
///     drop(input.name);
///     NoContent
/// }
///
/// let route: Route = post("/users", create);
/// ```
#[diagnostic::on_unimplemented(
    message = "`{Self}` cannot be the handler of a route",
    label = "not a handler",
    note = "an input, the type inside `Json`, `Form`, `Query` or `Path`, derives `serde::Deserialize` and \
            `schemars::JsonSchema`",
    note = "an answer is a type such as `Resource`, `Created`, `Page` or `NoContent`, alone or in an `orbel::Result`, \
            and the type inside derives `serde::Serialize` and `schemars::JsonSchema`",
    note = "the handler is an `async fn` of up to five arguments, and `Json` or `Form` is the last one",
    note = "it keeps nothing across an `.await` that is not `Send`, such as an `Rc` or the guard of a `Mutex`"
)]
pub trait RouteHandler<T, S, D>: Handler<T, S> + DescribeHandler<D> {}

#[diagnostic::do_not_recommend]
impl<T, S, D, H: Handler<T, S> + DescribeHandler<D>> RouteHandler<T, S, D> for H {}

/// What the `OpenAPI` document says of a handler, an async function of Axum: its arguments, then its answer.
///
/// It exists for the functions of up to five arguments that all implement [`Describe`], and whose answer does.
pub trait DescribeHandler<Arguments> {
    /// Tells whether an argument checks the `If-Match` of the request.
    const CHECKS_VERSION: bool = false;

    /// Describes the arguments and the answer.
    fn describe(operation: &mut Operation<'_>);
}

impl<H, Answer> DescribeHandler<()> for H
where
    H: Fn() -> Answer,
    Answer: Future<Output: Describe>,
{
    fn describe(operation: &mut Operation<'_>) {
        Answer::Output::describe(operation);
    }
}

impl<H, A, Answer> DescribeHandler<(A,)> for H
where
    H: Fn(A) -> Answer,
    A: Describe,
    Answer: Future<Output: Describe>,
{
    const CHECKS_VERSION: bool = A::CHECKS_VERSION;

    fn describe(operation: &mut Operation<'_>) {
        A::describe(operation);
        Answer::Output::describe(operation);
    }
}

impl<H, A, B, Answer> DescribeHandler<(A, B)> for H
where
    H: Fn(A, B) -> Answer,
    A: Describe,
    B: Describe,
    Answer: Future<Output: Describe>,
{
    const CHECKS_VERSION: bool = A::CHECKS_VERSION || B::CHECKS_VERSION;

    fn describe(operation: &mut Operation<'_>) {
        A::describe(operation);
        B::describe(operation);
        Answer::Output::describe(operation);
    }
}

impl<H, A, B, C, Answer> DescribeHandler<(A, B, C)> for H
where
    H: Fn(A, B, C) -> Answer,
    A: Describe,
    B: Describe,
    C: Describe,
    Answer: Future<Output: Describe>,
{
    const CHECKS_VERSION: bool = A::CHECKS_VERSION || B::CHECKS_VERSION || C::CHECKS_VERSION;

    fn describe(operation: &mut Operation<'_>) {
        A::describe(operation);
        B::describe(operation);
        C::describe(operation);
        Answer::Output::describe(operation);
    }
}

impl<H, A, B, C, D, Answer> DescribeHandler<(A, B, C, D)> for H
where
    H: Fn(A, B, C, D) -> Answer,
    A: Describe,
    B: Describe,
    C: Describe,
    D: Describe,
    Answer: Future<Output: Describe>,
{
    const CHECKS_VERSION: bool = A::CHECKS_VERSION || B::CHECKS_VERSION || C::CHECKS_VERSION || D::CHECKS_VERSION;

    fn describe(operation: &mut Operation<'_>) {
        A::describe(operation);
        B::describe(operation);
        C::describe(operation);
        D::describe(operation);
        Answer::Output::describe(operation);
    }
}

impl<H, A, B, C, D, E, Answer> DescribeHandler<(A, B, C, D, E)> for H
where
    H: Fn(A, B, C, D, E) -> Answer,
    A: Describe,
    B: Describe,
    C: Describe,
    D: Describe,
    E: Describe,
    Answer: Future<Output: Describe>,
{
    const CHECKS_VERSION: bool =
        A::CHECKS_VERSION || B::CHECKS_VERSION || C::CHECKS_VERSION || D::CHECKS_VERSION || E::CHECKS_VERSION;

    fn describe(operation: &mut Operation<'_>) {
        A::describe(operation);
        B::describe(operation);
        C::describe(operation);
        D::describe(operation);
        E::describe(operation);
        Answer::Output::describe(operation);
    }
}

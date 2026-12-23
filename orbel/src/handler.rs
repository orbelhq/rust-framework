use crate::openapi::{Describe, Operation};

/// What the `OpenAPI` document says of a handler, an async function of Axum: its arguments, then its answer.
///
/// It exists for the functions of up to three arguments that all implement [`Describe`], and whose answer does. Three
/// is the limit that the rules of Orbel set for a function: a tuple of two extractors is one argument.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is no handler that Orbel can describe",
    note = "it is an async function of up to three extractors, whose arguments and answer implement `Describe`",
    note = "the type inside `Resource`, `Created` or `Page` derives `serde::Serialize` and `schemars::JsonSchema`"
)]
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

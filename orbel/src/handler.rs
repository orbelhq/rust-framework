use crate::openapi::{Describe, Operation};

/// What the `OpenAPI` document says of a handler, an async function of Axum: its arguments, then its answer.
///
/// It exists for the functions of up to four arguments that all implement [`Describe`], and whose answer does. Four is
/// the limit that the rules of Orbel set for a function.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is no handler that Orbel can describe",
    note = "it is an async function of up to four extractors, whose arguments and answer implement `Describe`",
    note = "the type inside `Resource`, `Created` or `Page` derives `serde::Serialize` and `schemars::JsonSchema`"
)]
pub trait DescribeHandler<Arguments> {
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
    fn describe(operation: &mut Operation<'_>) {
        A::describe(operation);
        B::describe(operation);
        C::describe(operation);
        D::describe(operation);
        Answer::Output::describe(operation);
    }
}

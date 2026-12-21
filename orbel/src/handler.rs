use std::pin::Pin;

use crate::extract::FromRequest;
use crate::reply::{Reply, Response, Result};
use crate::request::Request;

/// A future on the heap, as the router keeps handlers of every type.
pub(crate) type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

/// An async function that answers a request: it takes the state of its [`Router`](crate::Router), then up to three
/// extractors, and returns a [`Result`] of any [`Reply`].
///
/// ```
/// use orbel::{Path, Resource, Result};
///
/// async fn show(greeting: &'static str, Path(name): Path<String>) -> Result<Resource<String>> {
///     Ok(Resource(format!("{greeting} {name}")))
/// }
///
/// let router = orbel::Router::new("Hello").get("/greetings/{name}", show);
/// ```
pub trait Handler<S, Arguments>: Send + Sync + 'static {
    /// The parameters of the path that the extractors take.
    const PARAMETERS: usize;

    /// Reads the arguments from the request, then answers it.
    fn call(&self, state: S, request: Request) -> Pin<Box<dyn Future<Output = Result<Response>> + Send>>;
}

impl<F, S, Answer, R> Handler<S, ()> for F
where
    F: Fn(S) -> Answer + Send + Sync + 'static,
    Answer: Future<Output = Result<R>> + Send + 'static,
    R: Reply,
{
    const PARAMETERS: usize = 0;

    fn call(&self, state: S, _: Request) -> BoxFuture<'static, Result<Response>> {
        let answer = self(state);

        Box::pin(async move { answer.await?.reply() })
    }
}

impl<F, S, A, Answer, R> Handler<S, (A,)> for F
where
    F: Fn(S, A) -> Answer + Clone + Send + Sync + 'static,
    S: Send + 'static,
    A: FromRequest + Send,
    Answer: Future<Output = Result<R>> + Send,
    R: Reply,
{
    const PARAMETERS: usize = A::PARAMETERS;

    fn call(&self, state: S, mut request: Request) -> BoxFuture<'static, Result<Response>> {
        let handler = self.clone();

        Box::pin(async move { handler(state, A::from_request(&mut request).await?).await?.reply() })
    }
}

impl<F, S, A, B, Answer, R> Handler<S, (A, B)> for F
where
    F: Fn(S, A, B) -> Answer + Clone + Send + Sync + 'static,
    S: Send + 'static,
    A: FromRequest + Send,
    B: FromRequest + Send,
    Answer: Future<Output = Result<R>> + Send,
    R: Reply,
{
    const PARAMETERS: usize = A::PARAMETERS + B::PARAMETERS;

    fn call(&self, state: S, mut request: Request) -> BoxFuture<'static, Result<Response>> {
        let handler = self.clone();

        Box::pin(async move {
            let first = A::from_request(&mut request).await?;
            let second = B::from_request(&mut request).await?;

            handler(state, first, second).await?.reply()
        })
    }
}

impl<F, S, A, B, C, Answer, R> Handler<S, (A, B, C)> for F
where
    F: Fn(S, A, B, C) -> Answer + Clone + Send + Sync + 'static,
    S: Send + 'static,
    A: FromRequest + Send,
    B: FromRequest + Send,
    C: FromRequest + Send,
    Answer: Future<Output = Result<R>> + Send,
    R: Reply,
{
    const PARAMETERS: usize = A::PARAMETERS + B::PARAMETERS + C::PARAMETERS;

    fn call(&self, state: S, mut request: Request) -> BoxFuture<'static, Result<Response>> {
        let handler = self.clone();

        Box::pin(async move {
            let first = A::from_request(&mut request).await?;
            let second = B::from_request(&mut request).await?;
            let third = C::from_request(&mut request).await?;

            handler(state, first, second, third).await?.reply()
        })
    }
}

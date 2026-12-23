use axum::handler::Handler;
use axum::middleware::from_fn;
use axum::routing;
use http::Method;

use super::Route;
use crate::conditional;
use crate::handler::DescribeHandler;
use crate::reply::located;

/// Answers `GET path`, and `HEAD path` without the body. A `200` gets an `ETag`, unless it has one.
///
/// The handler reads the parameters of the path, `{id}`, with [`Path`](crate::Path), whose type says what they are: an
/// integer from 0 for `Path<i64>`, a UUID, or a text. Another value answers `404`.
#[must_use]
pub fn get<S, T, D, H>(path: &str, handler: H) -> Route<S>
where
    S: Clone + Send + Sync + 'static,
    T: 'static,
    H: Handler<T, S> + DescribeHandler<D>,
{
    Route::new::<D, H>((Method::GET, path), routing::get(handler).route_layer(from_fn(conditional::answer)))
}

/// Answers `POST path`. The [`Created`](crate::Created) that it answers is under this path.
#[must_use]
pub fn post<S, T, D, H>(path: &str, handler: H) -> Route<S>
where
    S: Clone + Send + Sync + 'static,
    T: 'static,
    H: Handler<T, S> + DescribeHandler<D>,
{
    Route::new::<D, H>((Method::POST, path), routing::post(handler).route_layer(from_fn(located)))
}

/// Answers `PUT path`.
#[must_use]
pub fn put<S, T, D, H>(path: &str, handler: H) -> Route<S>
where
    S: Clone + Send + Sync + 'static,
    T: 'static,
    H: Handler<T, S> + DescribeHandler<D>,
{
    Route::new::<D, H>((Method::PUT, path), routing::put(handler))
}

/// Answers `PATCH path`.
#[must_use]
pub fn patch<S, T, D, H>(path: &str, handler: H) -> Route<S>
where
    S: Clone + Send + Sync + 'static,
    T: 'static,
    H: Handler<T, S> + DescribeHandler<D>,
{
    Route::new::<D, H>((Method::PATCH, path), routing::patch(handler))
}

/// Answers `DELETE path`.
#[must_use]
pub fn delete<S, T, D, H>(path: &str, handler: H) -> Route<S>
where
    S: Clone + Send + Sync + 'static,
    T: 'static,
    H: Handler<T, S> + DescribeHandler<D>,
{
    Route::new::<D, H>((Method::DELETE, path), routing::delete(handler))
}

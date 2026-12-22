use axum::routing::MethodRouter;
use http::header::{HeaderName, HeaderValue};
use time::format_description::StaticFormatDescription;
use time::macros::format_description;
use time::{Date, UtcDateTime};
use tower_http::set_header::SetResponseHeaderLayer;

use crate::router::{RouteError, Router};

/// The date of HTTP (RFC 9110 §5.6.7).
const HTTP_DATE: StaticFormatDescription =
    format_description!("[weekday repr:short], [day] [month repr:short] [year] [hour]:[minute]:[second] GMT");

/// A version that a client should leave.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Deprecation {
    pub(crate) version: u32,
    pub(crate) since: Date,
    pub(crate) sunset: Option<Date>,
}

impl Deprecation {
    /// Adds the headers of the deprecation to the answers of the version.
    pub(crate) fn announce(&self, router: Router) -> Result<Router, RouteError> {
        let prefix = format!("/v{}/", self.version);
        let declared = router.routes().iter().any(|route| route.path().starts_with(&prefix));

        if !declared || self.sunset.is_some_and(|sunset| sunset < self.since) {
            return Err(RouteError::Deprecation(self.version));
        }

        let since = HeaderValue::try_from(format!("@{}", midnight(self.since).unix_timestamp())).ok();
        let sunset = self.sunset.and_then(http_date);

        Ok(router.layer_under(&prefix, &|route: MethodRouter| {
            route.route_layer(header("deprecation", since.clone())).route_layer(header("sunset", sunset.clone()))
        }))
    }
}

fn header(name: &'static str, value: Option<HeaderValue>) -> SetResponseHeaderLayer<Option<HeaderValue>> {
    SetResponseHeaderLayer::overriding(HeaderName::from_static(name), value)
}

const fn midnight(day: Date) -> UtcDateTime {
    day.midnight().as_utc()
}

fn http_date(day: Date) -> Option<HeaderValue> {
    HeaderValue::try_from(midnight(day).format(HTTP_DATE).ok()?).ok()
}

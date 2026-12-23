use http::header::{HeaderName, HeaderValue};
use time::format_description::StaticFormatDescription;
use time::macros::format_description;
use time::{Date, UtcDateTime};
use tower_http::set_header::SetResponseHeaderLayer;

use crate::router::{Route, RouteError, Segment};

/// The date of HTTP (RFC 9110 §5.6.7).
const HTTP_DATE: StaticFormatDescription =
    format_description!("[weekday repr:short], [day] [month repr:short] [year] [hour]:[minute]:[second] GMT");

/// A version that a client should leave.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Deprecation {
    pub(crate) version: u32,
    pub(crate) since: &'static str,
    pub(crate) sunset: Option<&'static str>,
}

impl Deprecation {
    /// The routes, where the answers of the version carry the headers of its deprecation.
    pub(crate) fn announce(&self, routes: Vec<Route>) -> Result<Vec<Route>, RouteError> {
        let (since, sunset) = self.days(&routes).ok_or(RouteError::Deprecation(self.version))?;
        let since = HeaderValue::try_from(format!("@{}", midnight(since).unix_timestamp())).ok();
        let headers = (header("deprecation", since), header("sunset", sunset.and_then(http_date)));
        let announced = |route| if self.concerns(&route) { route.inside(headers.clone()) } else { route };

        Ok(routes.into_iter().map(announced).collect())
    }

    /// The day of the deprecation and that of the end, when both make sense for the routes.
    fn days(&self, routes: &[Route]) -> Option<(Date, Option<Date>)> {
        let since = day(self.since)?;
        let sunset = self.sunset.map(day);
        let ends_later = sunset.is_none_or(|sunset| sunset.is_some_and(|sunset| sunset >= since));
        let is_declared = routes.iter().any(|route| self.concerns(route));

        (is_declared && ends_later).then_some((since, sunset.flatten()))
    }

    /// Tells whether the route is one of the version.
    fn concerns(&self, route: &Route) -> bool {
        route.path().segments().next() == Some(Segment::Fixed(&format!("v{}", self.version)))
    }
}

/// The day of a text such as `2026-12-20`.
fn day(text: &str) -> Option<Date> {
    Date::parse(text, format_description!("[year]-[month]-[day]")).ok()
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

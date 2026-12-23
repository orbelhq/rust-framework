//! The problems that a domain names, for a client that tells them apart.

use std::error::Error;

use orbel::testing::Client;
use orbel::{App, Config, NoContent, Problem, Result, Routes, StatusCode, post};
use serde_json::{Value, json};

type Test = std::result::Result<(), Box<dyn Error>>;

/// The errors of a domain, which knows nothing of HTTP.
#[derive(Debug, thiserror::Error)]
enum OrderError {
    #[error("The order {0} is closed.")]
    Closed(i64),
}

impl From<OrderError> for Problem {
    fn from(error: OrderError) -> Self {
        let OrderError::Closed(order) = error;

        Self::new(StatusCode::CONFLICT, error.to_string())
            .with_type("https://example.com/problems/order-closed", "Order closed")
            .with_extension("order", order)
            .with_extension("type", "never replaced")
    }
}

async fn pay() -> Result<NoContent> {
    Err(OrderError::Closed(7).into())
}

#[tokio::test]
async fn names_the_problem_of_a_domain() -> Test {
    let api = App::new(Config::default()).routes(|_| Routes::new([post("/payments", pay)])).build()?;
    let refused = Client::of(api).post("/payments", &json!({})).await?;
    let problem = json!({
        "type": "https://example.com/problems/order-closed", "title": "Order closed", "status": 409,
        "detail": "The order 7 is closed.", "order": 7
    });

    assert_eq!(
        (refused.status(), refused.header("content-type")),
        (StatusCode::CONFLICT, Some("application/problem+json"))
    );
    assert_eq!(refused.json::<Value>()?, problem);
    Ok(())
}

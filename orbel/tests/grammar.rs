//! How a client writes the numbers and the addresses of an input.

use std::error::Error;

use orbel::testing::Client;
use orbel::{App, Config, Query, Resource, Routes, StatusCode, get};
use schemars::JsonSchema;
use serde::Deserialize;

type Test = Result<(), Box<dyn Error + Send + Sync>>;

#[derive(Debug, Deserialize, JsonSchema)]
struct Search {
    #[schemars(email)]
    email: Option<String>,
    rating: Option<f64>,
}

async fn search(Query(Search { email, rating }): Query<Search>) -> Resource<String> {
    Resource(email.or_else(|| rating.map(|rating| rating.to_string())).unwrap_or_default())
}

/// The status of each query string.
async fn answers(queries: &[&str], status: StatusCode) -> Test {
    let api = App::new(Config::default()).routes(|_| Routes::new([get("/search", search)])).build().map(Client::of)?;

    for query in queries {
        assert_eq!(api.get(&format!("/search?{query}")).await?.status(), status, "{query}");
    }

    Ok(())
}

#[tokio::test]
async fn reads_a_number_as_json_writes_it() -> Test {
    answers(&["rating=1e3", "rating=-0.5", "rating=x&rating=2"], StatusCode::OK).await?;
    answers(&["rating=01", "rating=.5", "rating=%2B1", "rating=+1", "rating=1%20"], StatusCode::UNPROCESSABLE_ENTITY)
        .await
}

#[tokio::test]
async fn takes_an_email_of_a_domain_with_a_dot() -> Test {
    answers(&["email=a.b%2Bc@mail.example.com", "email=o'neil@xn--bcher-kva.eu"], StatusCode::OK).await?;
    answers(&["email=a@localhost", "email=a@127.0.0.1", "email=a@b@c.dev"], StatusCode::UNPROCESSABLE_ENTITY).await?;
    answers(&["email=a@-b.dev", "email=a@b-.dev", "email=a@.dev"], StatusCode::UNPROCESSABLE_ENTITY).await?;
    answers(&["email=a..b@c.dev", "email=Ada%3Ca@b.dev%3E"], StatusCode::UNPROCESSABLE_ENTITY).await
}

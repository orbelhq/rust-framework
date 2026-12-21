//! The tokens that clients send, as a handler checks them.

use std::error::Error;

use orbel::testing::{Answer, Client};
use orbel::{App, Bearer, Config, Resource, Result, Router, StatusCode, Token};

/// The challenge that every Orbel framework answers to such a token (RFC 6750).
const CHALLENGE: &str = "Bearer error=\"invalid_token\", error_description=\"The token is invalid or expired.\"";

type Test = std::result::Result<(), Box<dyn Error>>;

/// Knows the hash of one token.
async fn whoami(known: String, Bearer(token): Bearer) -> Result<Resource<&'static str>> {
    if token.hash() == known { Ok(Resource("Ada")) } else { Err(Bearer::refused()) }
}

/// Sends `authorization` to an API that knows `token`.
async fn answer(token: &Token, authorization: &str) -> std::result::Result<Answer, Box<dyn Error>> {
    let api = App::new(Config::default()).routes(Router::new(token.hash()).get("/me", whoami)).build()?;

    Client::new(api).with_header("authorization".parse()?, authorization.parse()?).get("/me").await
}

#[tokio::test]
async fn accepts_the_token_whatever_the_case_of_its_scheme() -> Test {
    let token = Token::random()?;

    assert_eq!(answer(&token, &format!("Bearer {}", token.expose())).await?.at("/data")?, "Ada");
    assert_eq!(answer(&token, &format!("bearer  {}", token.expose())).await?.at("/data")?, "Ada");
    Ok(())
}

#[tokio::test]
async fn asks_for_a_token() -> Test {
    let token = Token::random()?;

    for header in ["Bearer", "Bearer ", "Basic YTpi", ""] {
        let refused = answer(&token, header).await?;

        assert_eq!((refused.status(), refused.header("www-authenticate")), (StatusCode::UNAUTHORIZED, Some("Bearer")));
        assert_eq!(refused.at("/detail")?, "A bearer token is required.");
    }

    Ok(())
}

#[tokio::test]
async fn refuses_a_token_that_it_does_not_know() -> Test {
    let refused = answer(&Token::random()?, &format!("Bearer {}", Token::random()?.expose())).await?;

    assert_eq!(refused.status(), StatusCode::UNAUTHORIZED);
    assert_eq!(refused.header("www-authenticate"), Some(CHALLENGE));
    assert_eq!(refused.header("cache-control"), Some("no-store"));
    Ok(())
}

#[test]
fn never_gives_the_same_token_twice() -> Test {
    let (first, second) = (Token::random()?, Token::random()?);

    assert_ne!(first.expose(), second.expose());
    assert_ne!(first.hash(), first.expose());
    assert_ne!(first.hash(), second.hash());
    Ok(())
}

#[test]
fn hides_a_token_in_a_log() -> Test {
    assert_eq!(format!("{:?}", Bearer(Token::random()?)), "Bearer(Token(hidden))");
    Ok(())
}

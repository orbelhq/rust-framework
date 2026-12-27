//! The page of the documentation.

use std::error::Error;

use orbel::testing::Client;
use orbel::{App, Config, RouteError, StatusCode};

type Test = Result<(), Box<dyn Error + Send + Sync>>;

fn client(debug: bool) -> Result<Client, RouteError> {
    Ok(Client::of(App::new(Config { debug, ..Config::default() }).build()?))
}

#[tokio::test]
async fn shows_the_page_and_its_files_in_debug() -> Test {
    let files = [
        ("/docs", "text/html; charset=utf-8", r#"<script src="/docs/docs.js">"#),
        ("/docs/docs.css", "text/css; charset=utf-8", ":root"),
        ("/docs/docs.js", "text/javascript; charset=utf-8", "/openapi.json"),
    ];

    for (path, media_type, holds) in files {
        let file = client(true)?.get(path).await?;

        assert_eq!((file.status(), file.header("content-type")), (StatusCode::OK, Some(media_type)));
        assert!(file.header("content-security-policy").unwrap_or_default().contains("script-src 'self'"));
        assert!(String::from_utf8_lossy(file.body()).contains(holds), "{path}");
    }

    Ok(())
}

#[tokio::test]
async fn hides_the_page_out_of_debug() -> Test {
    assert_eq!(client(false)?.get("/docs").await?.status(), StatusCode::NOT_FOUND);
    Ok(())
}

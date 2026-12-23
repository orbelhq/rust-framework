//! The pages of a list: `?page=` and `?per_page=`.

use std::error::Error;

use orbel::testing::Client;
use orbel::{App, Config, Page, Paging, Result, RouteError, Routes, StatusCode, get};
use serde_json::{Value, json};

type Test = std::result::Result<(), Box<dyn Error + Send + Sync>>;

async fn paged(paging: Paging) -> Result<Page<i64>> {
    Ok(Page::new(vec![paging.offset(), paging.limit()], paging.meta(41)))
}

fn client() -> std::result::Result<Client, RouteError> {
    App::new(Config::default()).routes(|_| Routes::new([get("/pages", paged)])).build().map(Client::of)
}

#[tokio::test]
async fn reads_the_page_of_a_list() -> Test {
    let first = json!({ "data": [0, 20], "meta": { "page": 1, "per_page": 20, "total": 41, "last_page": 3 } });
    let second = json!({ "data": [5, 5], "meta": { "page": 2, "per_page": 5, "total": 41, "last_page": 9 } });

    assert_eq!(client()?.get("/pages").await?.json::<Value>()?, first);
    assert_eq!(client()?.get("/pages?page=2&per_page=5").await?.json::<Value>()?, second);
    Ok(())
}

/// A form sends the field that nobody filled as an empty text.
#[tokio::test]
async fn reads_an_empty_number_as_none() -> Test {
    let empty = client()?.get("/pages?page=&per_page=").await?;

    assert_eq!(empty.body(), client()?.get("/pages").await?.body());
    Ok(())
}

#[test]
fn cuts_a_page_out_of_a_list() -> Test {
    let second = Paging::new(2, 2).ok_or("out of range")?;
    let page = Page::cut(vec!["a", "b", "c"], second);
    let expected = json!({ "data": ["c"], "meta": { "page": 2, "per_page": 2, "total": 3, "last_page": 2 } });

    assert_eq!(serde_json::to_value(page)?, expected);
    Ok(())
}

#[test]
fn reads_the_records_of_a_page() {
    let page = Page::cut(vec!["a", "b"], Paging::default());

    assert_eq!((page.records(), page.meta().total), (["a", "b"].as_slice(), 2));
    assert_eq!(page.into_records(), ["a", "b"]);
}

#[tokio::test]
async fn takes_the_last_page_of_a_repeated_key() -> Test {
    let position = client()?.get("/pages?page=x&page=2").await?.at("/meta/page")?;

    assert_eq!(position, 2);
    Ok(())
}

#[tokio::test]
async fn refuses_a_page_out_of_range() -> Test {
    for query in
        ["page=0", "page=-1", "page=x", "page=01", "page=%2B1", "page=1000000001", "per_page=0", "per_page=101"]
    {
        let answer = client()?.get(&format!("/pages?{query}")).await?;
        assert_eq!(answer.status(), StatusCode::BAD_REQUEST, "{query}");
    }

    Ok(())
}

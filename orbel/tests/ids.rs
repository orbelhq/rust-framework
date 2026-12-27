//! The ids that a model gives to its rows, on each database.

use std::error::Error;

use orbel::{Check, Config, Model, Pool, Storage, StoreError, Table, Values};
use sqlx::raw_sql;

type Test = Result<(), Box<dyn Error + Send + Sync>>;

#[derive(Debug, Clone, PartialEq, sqlx::FromRow)]
struct Country {
    id: String,
    name: String,
}

impl Model for Country {
    type Id = String;

    const TABLE: &'static str = "countries";

    fn resource() -> String {
        String::from("country of the list")
    }

    fn id(&self) -> &String {
        &self.id
    }

    fn values(&self) -> Values {
        vec![("name", self.name.clone().into())]
    }
}

fn country(id: &str, name: &str) -> Country {
    Country { id: id.into(), name: name.into() }
}

async fn use_texts(storage: &Storage) -> Test {
    let countries = Table::new(storage);
    let created = countries.create(country("RE", "Réunion")).await?;
    let renamed = countries.change("RE", |country| {
        country.name = String::from("Reunion");
        Ok::<(), StoreError>(())
    });

    assert_eq!((created, renamed.await?), (country("RE", "Réunion"), country("RE", "Reunion")));
    assert_eq!(countries.find("RE").await?, country("RE", "Reunion"));
    assert!(countries.create(country("RE", "Again")).await.is_err());
    delete_a_text(&countries).await
}

async fn delete_a_text(countries: &Table<Country>) -> Test {
    countries.create(country("FR", "France")).await?;
    assert_eq!(countries.find_many(["FR", "XX"]).await?.into_keys().collect::<Vec<_>>(), ["FR"]);
    countries.delete("FR", Check::default()).await?;
    let missing = countries.find("FR").await.err().map(|error| error.to_string());
    assert_eq!(missing.as_deref(), Some("No country of the list has the id FR."));
    Ok(())
}

/// The storage of a database with an empty table.
async fn database(url: &str) -> Result<Storage, Box<dyn Error + Send + Sync>> {
    let storage = Storage::new(&Config { database_url: url.parse()?, ..Config::default() });
    let create = raw_sql(
        "DROP TABLE IF EXISTS countries; CREATE TABLE countries (id VARCHAR(2) PRIMARY KEY, name VARCHAR(80) NOT NULL)",
    );

    match storage.pool()? {
        Pool::Sqlite(pool) => create.execute(pool).await.map(drop),
        Pool::Postgres(pool) => create.execute(pool).await.map(drop),
        Pool::MySql(pool) => create.execute(pool).await.map(drop),
    }?;
    Ok(storage)
}

#[tokio::test]
async fn keeps_the_texts_in_sqlite() -> Test {
    use_texts(&database("sqlite::memory:").await?).await
}

/// `TEST_DATABASES` names each server, as in `databases.rs`. Without it, this test checks nothing.
#[tokio::test]
async fn keeps_the_texts_in_a_server() -> Test {
    for server in std::env::var("TEST_DATABASES").unwrap_or_default().split_whitespace() {
        let (_, url) = server.split_once('=').ok_or("no address")?;
        use_texts(&database(url).await?).await?;
    }

    Ok(())
}

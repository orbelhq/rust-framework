//! What a key gives, the same on every database.

use futures_util::future::join_all;
use orbel::StatusCode;
use orbel::testing::{Answer, Client};

use crate::api::{Bank, Outcome, routes, run, with_key};
use crate::transactions::{join_the_transactions, parts};

async fn answers_twice_what_ran_once(bank: &Bank) -> Outcome<()> {
    let first = bank.pay("a", 500).await?;
    let second = bank.pay("a", 500).await?;

    assert_eq!((first.status(), first.header("location")), (StatusCode::CREATED, Some("/payments/1")));
    assert_eq!((second.status(), second.header("location")), (StatusCode::CREATED, Some("/payments/1")));
    assert_eq!([&first, &second].map(|answer| answer.header("idempotent-replayed")), [None, Some("true")]);
    assert_eq!((second.header("content-type"), second.body()), (first.header("content-type"), first.body()));
    assert_eq!((bank.payments.runs(), bank.payments.total().await?), (1, 1));
    Ok(())
}

async fn refuses_a_key_of_another_request(bank: &Bank) -> Outcome<()> {
    let refused = bank.pay("a", 600).await?;

    assert_eq!(refused.status(), StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(refused.at("/detail")?, "This Idempotency-Key came with another request: send a new one.");
    assert_eq!(bank.payments.runs(), 1);
    Ok(())
}

/// A refusal, an error and a panic write nothing, and leave the key to the next attempt.
async fn gives_the_key_back_after_an_error(bank: &Bank) -> Outcome<()> {
    let ends =
        [(0, StatusCode::CONFLICT), (-1, StatusCode::INTERNAL_SERVER_ERROR), (-2, StatusCode::INTERNAL_SERVER_ERROR)];

    for (cents, status) in ends {
        let runs = bank.payments.runs();

        assert_eq!(bank.pay("b", cents).await?.status(), status, "{cents}");
        assert_eq!((bank.payments.runs(), bank.payments.total().await?), (runs + 1, 1), "{cents}");
        released(bank).await?;
    }

    assert_eq!(bank.pay("b", 700).await?.status(), StatusCode::CREATED);
    Ok(())
}

/// Waits until no key is taken: after a panic, a task of its own gives it back.
async fn released(bank: &Bank) -> Outcome<()> {
    for _ in 0..100 {
        if bank.pay("b", -1).await?.status() != StatusCode::UNPROCESSABLE_ENTITY {
            return Ok(());
        }

        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    Err("the key stays taken".into())
}

/// The status of one of the payments of a key. An error is a text, which goes from a thread to another.
async fn status(bank: &Bank) -> Result<StatusCode, String> {
    bank.pay("c", 5).await.map(|answer| answer.status()).map_err(|error| error.to_string())
}

async fn runs_once_what_comes_at_once(bank: &Bank) -> Outcome<()> {
    let (runs, total) = (bank.payments.runs(), bank.payments.total().await?);
    let statuses = join_all((0..12).map(|_| status(bank))).await.into_iter().collect::<Result<Vec<_>, _>>()?;

    assert!(statuses.contains(&StatusCode::CREATED), "{statuses:?}");
    assert!(statuses.iter().all(|one| [StatusCode::CREATED, StatusCode::CONFLICT].contains(one)), "{statuses:?}");
    assert_eq!((bank.payments.runs(), bank.payments.total().await?), (runs + 1, total + 1));
    Ok(())
}

async fn slow(client: &Client) -> Result<Answer, String> {
    client.post("/slow", &()).await.map_err(|error| error.to_string())
}

/// The answer to a request whose key another one has, which then ends.
async fn refused(bank: &Bank, client: &Client) -> Result<Answer, String> {
    bank.payments.started.notified().await;
    let refused = slow(client).await;
    bank.payments.go_on.notify_one();

    refused
}

/// `Retry-After` is what is left of the lease of the route, a minute.
async fn answers_409_while_the_first_one_runs(bank: &Bank) -> Outcome<()> {
    let client = with_key(&bank.client, "d")?;
    let (first, refused) = tokio::try_join!(slow(&client), refused(bank, &client))?;
    let detail = "The first request with this Idempotency-Key still runs. Try again in a moment.";

    let left: u64 = refused.header("retry-after").ok_or("no pause")?.parse()?;

    assert_eq!((refused.status(), (1..=60).contains(&left)), (StatusCode::CONFLICT, true), "{left}");
    assert_eq!(refused.at("/detail")?, detail);
    assert_eq!([first.status(), slow(&client).await?.status()], [StatusCode::OK; 2]);
    Ok(())
}

/// The key of a client that left serves again, and its row is not written.
async fn gives_the_key_back_when_the_client_leaves(bank: &Bank) -> Outcome<()> {
    let client = with_key(&bank.client, "e")?;
    let total = bank.payments.total().await?;

    tokio::select! {
        _ = client.post("/slow", &()) => return Err("answered".into()),
        () = bank.payments.started.notified() => {}
    }

    // The stored permit lets the next one end at once.
    bank.payments.go_on.notify_one();

    while client.post("/slow", &()).await?.status() == StatusCode::CONFLICT {
        tokio::time::sleep(std::time::Duration::from_millis(20)).await;
    }

    assert_eq!(bank.payments.total().await?, total + 1);
    Ok(())
}

async fn forgets_the_expired_answers(bank: &Bank) -> Outcome<()> {
    let runs = bank.payments.runs();
    run(&bank.payments.storage, "UPDATE idempotency_keys SET expires_at = 1").await?;
    assert_eq!(bank.pay("a", 600).await?.status(), StatusCode::CREATED);
    assert_eq!(bank.payments.runs(), runs + 1);

    bank.client.api().prune().await?;
    assert_eq!(bank.pay("a", 600).await?.status(), StatusCode::CREATED);
    assert_eq!(bank.payments.runs(), runs + 1);
    // Every other row was deleted: this one has the only owner and the only answer that are left.
    run(&bank.payments.storage, "INSERT INTO payments (cents) SELECT 1 FROM idempotency_keys").await?;
    Ok(())
}

async fn keep_the_promises(bank: &Bank) -> Outcome<()> {
    answers_twice_what_ran_once(bank).await?;
    refuses_a_key_of_another_request(bank).await?;
    gives_the_key_back_after_an_error(bank).await?;
    runs_once_what_comes_at_once(bank).await?;
    answers_409_while_the_first_one_runs(bank).await?;
    gives_the_key_back_when_the_client_leaves(bank).await?;
    let total = bank.payments.total().await?;
    forgets_the_expired_answers(bank).await?;

    // The payment that ran again, then a row for each key that is left.
    assert_eq!(bank.payments.total().await?, total + 2);
    Ok(())
}

#[tokio::test]
async fn keeps_the_promises_in_sqlite() -> Outcome<()> {
    keep_the_promises(&Bank::open().await?).await
}

/// `TEST_DATABASES` names each server, as in `databases.rs`. Without it, this test checks nothing.
#[tokio::test]
async fn keeps_the_promises_in_a_server() -> Outcome<()> {
    for server in std::env::var("TEST_DATABASES").unwrap_or_default().split_whitespace() {
        let (_, url) = server.split_once('=').ok_or("no address")?;
        keep_the_promises(&Bank::at(url, routes).await?).await?;
        join_the_transactions(&Bank::at(url, parts).await?).await?;
    }

    Ok(())
}

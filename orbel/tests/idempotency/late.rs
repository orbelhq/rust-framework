//! A handler that `WRITE_TIMEOUT` stops: nothing is written, and the key serves again.

use std::time::Duration;

use orbel::{StatusCode, Timeouts};

use crate::api::{Bank, Outcome, once_given_back, routes, with_key};

#[tokio::test]
async fn gives_the_key_back_when_the_handler_takes_too_long() -> Outcome<()> {
    let timeouts = Timeouts { write: Duration::from_secs(1), ..Timeouts::default() };
    let bank = Bank::within(timeouts, |_, payments| routes(payments)).await?;
    let client = with_key(&bank.client, "a")?;

    assert_eq!(client.post("/slow", &()).await?.status(), StatusCode::SERVICE_UNAVAILABLE);
    assert_eq!(bank.payments.total().await?, 0);
    bank.payments.go_on.notify_one();
    assert_eq!(once_given_back(&client).await?, StatusCode::OK);
    assert_eq!(bank.payments.total().await?, 1);
    Ok(())
}

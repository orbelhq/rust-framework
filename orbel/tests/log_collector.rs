//! An API whose log has no reader left: it still answers, and still stops. It runs in a process of its own, this
//! program again with the argument `serve`, whose two outputs end in the same pipe.

use std::env::{args, current_exe};
use std::error::Error;
use std::io::{self, BufRead, BufReader, Read, Write, pipe};
use std::net::TcpStream;
use std::process::{Child, Command, ExitStatus};
use std::thread::sleep;
use std::time::Duration;

use orbel::{App, Config, NoContent, Problem, Routes, get};

type Test<T = ()> = Result<T, Box<dyn Error + Send + Sync>>;

/// Fails, which the API logs.
async fn fail() -> orbel::Result<NoContent> {
    Err(Problem::internal(io::Error::other("broken")))
}

#[tokio::main]
async fn serve() -> Test {
    let config =
        Config { address: "127.0.0.1:0".parse()?, database_url: "sqlite::memory:".parse()?, ..Config::default() };

    App::new(config).routes(|_| Routes::new([get("/fail", fail)])).run().await
}

/// Starts the API, and gives its address once its log tells it. Then nobody reads the log any more.
fn start() -> Test<(Child, String)> {
    let (log, output) = pipe()?;
    let api = Command::new(current_exe()?).arg("serve").stdout(output.try_clone()?).stderr(output).spawn()?;
    let mut line = String::new();
    BufReader::new(log).read_line(&mut line)?;

    Ok((api, line.trim_end().rsplit('=').next().unwrap_or_default().to_owned()))
}

fn ask(address: &str) -> Test<String> {
    let mut stream = TcpStream::connect(address)?;
    let mut answer = String::new();
    stream.write_all(b"GET /fail HTTP/1.1\r\nHost: a\r\nConnection: close\r\n\r\n")?;
    stream.read_to_string(&mut answer)?;

    Ok(answer)
}

/// Asks the API to stop, and ends it by force after 5 seconds.
fn stop(mut api: Child) -> Test<ExitStatus> {
    Command::new("kill").args(["-TERM", &api.id().to_string()]).status()?;

    for _ in 0..50 {
        if let Some(status) = api.try_wait()? {
            return Ok(status);
        }

        sleep(Duration::from_millis(100));
    }

    api.kill()?;
    Ok(api.wait()?)
}

fn main() -> Test {
    if args().nth(1).as_deref() == Some("serve") {
        return serve();
    }

    let (api, address) = start()?;
    let answer = ask(&address);
    let status = stop(api)?;

    assert!(answer?.starts_with("HTTP/1.1 500"), "the API answers");
    assert!(status.success(), "the API stops by itself");
    Ok(())
}

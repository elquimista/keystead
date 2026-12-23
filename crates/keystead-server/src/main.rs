//! Starts the Keystead server.
//!
//! Configuration comes from environment variables:
//! - `KEYSTEAD_LISTEN`: address to listen on (default `127.0.0.1:8080`)
//! - `KEYSTEAD_DATA`: folder for the database (default `./keystead-data`)
//! - `KEYSTEAD_READERS`: reader connection pool size (default `24`, range `2..=128`)
//! - `KEYSTEAD_SQLITE_SYNC`: `full` (default) or `normal`
//! - `KEYSTEAD_OWNER_CHANGE_WAIT`: seconds the owner's change of their Recovery Kit waits
//!   (default 72 hours); for checks on a throwaway server, never a real one
//!
//! Subcommands:
//! - `keystead-server healthcheck`: asks a running server for `/v1/health` and exits
//!   non-zero if it doesn't answer. Container images without `curl` use it as their health
//!   check.
//! - `keystead-server backup <destination>`: writes an online transactionally consistent
//!   SQLite snapshot via `VACUUM INTO` without stopping the server or dropping sessions.

use std::io::{Read, Write};
use std::net::{Ipv4Addr, Ipv6Addr, SocketAddr, TcpStream};
use std::path::PathBuf;
use std::time::Duration;

use axum::serve::ListenerExt;
use keystead_server::AppState;

const DEFAULT_LISTEN: &str = "127.0.0.1:8080";
const DEFAULT_DATA: &str = "keystead-data";

#[tokio::main]
async fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut args = std::env::args().skip(1);
    let subcommand = args.next();
    if subcommand.as_deref() == Some("healthcheck") {
        let listen: SocketAddr = std::env::var("KEYSTEAD_LISTEN")
            .unwrap_or_else(|_| DEFAULT_LISTEN.to_owned())
            .parse()?;
        return healthcheck(listen);
    }

    let data =
        PathBuf::from(std::env::var("KEYSTEAD_DATA").unwrap_or_else(|_| DEFAULT_DATA.to_owned()));
    let db_path = data.join("keystead.sqlite");

    if subcommand.as_deref() == Some("backup") {
        let destination = PathBuf::from(
            args.next()
                .ok_or("usage: keystead-server backup <destination>")?,
        );
        AppState::backup_database(&db_path, &destination).await?;
        return Ok(());
    }

    let listen: SocketAddr = std::env::var("KEYSTEAD_LISTEN")
        .unwrap_or_else(|_| DEFAULT_LISTEN.to_owned())
        .parse()?;
    std::fs::create_dir_all(&data)?;

    let mut state = AppState::open(&db_path).await?;
    if let Some(seconds) = std::env::var("KEYSTEAD_OWNER_CHANGE_WAIT")
        .ok()
        .filter(|value| !value.trim().is_empty())
    {
        let seconds: i64 = seconds.trim().parse()?;
        println!("The owner's change of their Recovery Kit waits {seconds} seconds.");
        state = state.with_owner_change_wait(seconds);
    }
    if let Some(code) = state.pending_setup_code().await? {
        println!("This server isn't set up yet. Setup code: {code}");
        println!("Use it once to become the owner, for example: keystead setup <server> {code}");
        if let Some(until) = state.setup_code_works_until().await? {
            println!("It works until {until}. After that, restart the server for a new one.");
        }
    }

    // Housekeeping (forgetting what deleted logins kept past 30 days and passive WAL
    // checkpointing), delayed 60 seconds after startup so reconnect bursts don't contend
    // with `tidy` on the writer, then every hour.
    let tidying = state.clone();
    tokio::spawn(async move {
        tokio::time::sleep(Duration::from_secs(60)).await;
        let mut hourly = tokio::time::interval(Duration::from_secs(60 * 60));
        loop {
            hourly.tick().await;
            if let Err(error) = tidying.tidy().await {
                eprintln!("couldn't tidy the database: {error}");
            }
        }
    });

    let listener = tokio::net::TcpListener::bind(listen)
        .await?
        .tap_io(|tcp_stream| {
            let _ = tcp_stream.set_nodelay(true);
        });
    println!(
        "keystead-server {} listening on {listen}, data in {}",
        keystead_core::VERSION,
        data.display()
    );
    let stopping = state.clone();
    axum::serve(listener, keystead_server::router(state))
        .with_graceful_shutdown(async move {
            shutdown_signal().await;
            // Requests waiting for changes would hold the server up to a minute.
            stopping.stop_waiting();
        })
        .await?;
    println!("keystead-server stopped");
    Ok(())
}

/// Resolves on Ctrl-C or SIGTERM, which is how `docker stop` asks a container to end. As
/// a container's first process, the server would otherwise ignore SIGTERM.
async fn shutdown_signal() {
    let ctrl_c = async {
        let _ = tokio::signal::ctrl_c().await;
    };
    #[cfg(unix)]
    let terminate = async {
        match tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate()) {
            Ok(mut signal) => {
                signal.recv().await;
            }
            Err(_) => std::future::pending().await,
        }
    };
    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();
    tokio::select! {
        () = ctrl_c => {}
        () = terminate => {}
    }
}

fn healthcheck(listen: SocketAddr) -> Result<(), Box<dyn std::error::Error>> {
    let target = match listen {
        SocketAddr::V4(addr) if addr.ip().is_unspecified() => {
            SocketAddr::new(Ipv4Addr::LOCALHOST.into(), addr.port())
        }
        SocketAddr::V6(addr) if addr.ip().is_unspecified() => {
            SocketAddr::new(Ipv6Addr::LOCALHOST.into(), addr.port())
        }
        other => other,
    };
    let mut stream = TcpStream::connect_timeout(&target, Duration::from_secs(3))?;
    stream.set_read_timeout(Some(Duration::from_secs(3)))?;
    stream.write_all(b"GET /v1/health HTTP/1.0\r\nHost: localhost\r\n\r\n")?;
    let mut response = String::new();
    stream.read_to_string(&mut response)?;
    let status_line = response.lines().next().unwrap_or_default();
    if status_line.split_whitespace().nth(1) == Some("200") {
        Ok(())
    } else {
        Err(format!("unhealthy: {status_line}").into())
    }
}

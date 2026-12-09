// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The standalone sync store: `sync-store --data <folder> [--listen <address>]`.
//!
//! The store's secret comes from `SYNC_STORE_SECRET` (64 hex digits) or, without it, from
//! `<folder>/secret`, which is made on the first start. Limits come from `SYNC_STORE_*`
//! variables (`limits.rs`). Put it behind a reverse proxy that terminates HTTPS; when the proxy
//! names each request's client in a header, `SYNC_STORE_ADDRESS_HEADER` says which.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;
use sync_store::fs::FsStorage;
use sync_store::ids::{hex, random};
use sync_store::limits::Limits;
use sync_store::server::Timeouts;
use sync_store::service::{Clock, Service, SystemClock};
use sync_store::signed::Secret;

const USAGE: &str = "usage: sync-store --data <folder> [--listen <address:port>]";

#[derive(Debug)]
struct Args {
    data: PathBuf,
    listen: String,
}

fn parse_args(mut args: impl Iterator<Item = String>) -> Result<Args, String> {
    let mut data = None;
    let mut listen = "127.0.0.1:8080".to_owned();
    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--data" => data = Some(PathBuf::from(args.next().ok_or(USAGE)?)),
            "--listen" => listen = args.next().ok_or(USAGE)?,
            "--help" | "-h" => return Err(USAGE.into()),
            other => return Err(format!("unknown argument {other}\n{USAGE}")),
        }
    }
    Ok(Args {
        data: data.ok_or(USAGE)?,
        listen,
    })
}

/// The secret from the environment, else the data folder's, made if there is none.
fn load_secret(data: &std::path::Path, env: Option<String>) -> Result<Secret, String> {
    if let Some(text) = env {
        return Secret::from_hex(&text).ok_or("SYNC_STORE_SECRET: not 64 hex digits".into());
    }
    let path = data.join("secret");
    match std::fs::read_to_string(&path) {
        Ok(text) => Secret::from_hex(&text).ok_or(format!("{}: not 64 hex digits", path.display())),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            let text = hex(&random::<32>());
            write_private(&path, &text).map_err(|e| format!("{}: {e}", path.display()))?;
            Ok(Secret::from_hex(&text).expect("64 hex digits"))
        }
        Err(e) => Err(format!("{}: {e}", path.display())),
    }
}

#[cfg(unix)]
fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    use std::io::Write;
    use std::os::unix::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(path)?
        .write_all(text.as_bytes())
}

#[cfg(not(unix))]
fn write_private(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, text)
}

/// The header a proxy in front names the client in (`SYNC_STORE_ADDRESS_HEADER`), if any.
fn address_header(env: Option<String>) -> Result<Option<http::HeaderName>, String> {
    match env.as_deref().map(str::trim) {
        None | Some("") => Ok(None),
        Some(name) => http::HeaderName::try_from(name)
            .map(Some)
            .map_err(|_| format!("SYNC_STORE_ADDRESS_HEADER: {name} isn't a header name")),
    }
}

/// Ctrl-C, or SIGTERM (what systemd and Docker send to stop a service).
async fn stop_signal() {
    #[cfg(unix)]
    {
        use tokio::signal::unix::{SignalKind, signal};
        match signal(SignalKind::terminate()) {
            Ok(mut term) => {
                tokio::select! {
                    _ = tokio::signal::ctrl_c() => {}
                    _ = term.recv() => {}
                }
            }
            Err(_) => {
                let _ = tokio::signal::ctrl_c().await;
            }
        }
    }
    #[cfg(not(unix))]
    {
        let _ = tokio::signal::ctrl_c().await;
    }
}

#[tokio::main]
async fn main() {
    if let Err(message) = run().await {
        eprintln!("sync-store: {message}");
        std::process::exit(2);
    }
}

async fn run() -> Result<(), String> {
    let args = parse_args(std::env::args().skip(1))?;
    std::fs::create_dir_all(&args.data).map_err(|e| format!("{}: {e}", args.data.display()))?;
    let secret = load_secret(&args.data, std::env::var("SYNC_STORE_SECRET").ok())?;
    let limits = Limits::from_env(|name| std::env::var(name).ok())?;
    let address_header = address_header(std::env::var("SYNC_STORE_ADDRESS_HEADER").ok())?;
    let storage = FsStorage::open(&args.data)
        .await
        .map_err(|e| format!("{}: {e}", args.data.display()))?;
    let service = Arc::new(Service::new(storage, limits, secret, Arc::new(SystemClock)));
    let listener = tokio::net::TcpListener::bind(&args.listen)
        .await
        .map_err(|e| format!("{}: {e}", args.listen))?;
    eprintln!("sync-store: listening on {}", args.listen);

    let sweeper = service.clone();
    tokio::spawn(async move {
        let mut hourly = tokio::time::interval(Duration::from_secs(3600));
        loop {
            hourly.tick().await;
            if let Err(err) = sweeper.storage().sweep(SystemClock.now()).await {
                eprintln!("sync-store: sweep: {err}");
            }
        }
    });

    sync_store::server::serve(
        listener,
        service,
        Timeouts::default(),
        address_header,
        stop_signal(),
    )
    .await;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Result<Args, String> {
        parse_args(list.iter().map(|s| s.to_string()))
    }

    #[test]
    fn arguments() {
        let parsed = args(&["--data", "/srv/sync"]).unwrap();
        assert_eq!(parsed.data, PathBuf::from("/srv/sync"));
        assert_eq!(parsed.listen, "127.0.0.1:8080");
        let parsed = args(&["--listen", "[::]:9000", "--data", "d"]).unwrap();
        assert_eq!(parsed.listen, "[::]:9000");
        assert!(args(&[]).is_err());
        assert!(args(&["--data"]).is_err());
        assert!(args(&["--data", "d", "--listen"]).is_err());
        assert!(args(&["--help"]).unwrap_err().starts_with("usage"));
        assert!(args(&["--port", "1"]).unwrap_err().contains("--port"));
    }

    #[test]
    fn the_address_header() {
        assert_eq!(address_header(None), Ok(None));
        assert_eq!(address_header(Some(" ".into())), Ok(None));
        assert_eq!(
            address_header(Some("X-Real-IP".into())),
            Ok(Some(http::HeaderName::from_static("x-real-ip")))
        );
        assert!(address_header(Some("not a header".into())).is_err());
    }

    #[test]
    fn the_secret_is_made_once_and_kept() {
        let dir = tempfile::tempdir().unwrap();
        load_secret(dir.path(), None).unwrap();
        let first = std::fs::read_to_string(dir.path().join("secret")).unwrap();
        assert_eq!(first.len(), 64);
        load_secret(dir.path(), None).unwrap();
        assert_eq!(
            std::fs::read_to_string(dir.path().join("secret")).unwrap(),
            first
        );
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(dir.path().join("secret"))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
    }

    #[test]
    fn a_bad_secret_is_an_error() {
        let dir = tempfile::tempdir().unwrap();
        assert!(load_secret(dir.path(), Some("short".into())).is_err());
        assert!(load_secret(dir.path(), Some("ab".repeat(32))).is_ok());
        std::fs::write(dir.path().join("secret"), "nope").unwrap();
        assert!(load_secret(dir.path(), None).is_err());
        // A folder where the file should be.
        let other = tempfile::tempdir().unwrap();
        std::fs::create_dir(other.path().join("secret")).unwrap();
        assert!(load_secret(other.path(), None).is_err());
    }
}

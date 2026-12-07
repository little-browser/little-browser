// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The standalone store's HTTP front end: plain HTTP/1.1 and HTTP/2 without TLS, meant to sit
//! behind a reverse proxy that terminates HTTPS. It logs nothing about requests.

use crate::service::Service;
use crate::storage::Storage;
use bytes::Bytes;
use http::{HeaderValue, Request, Response, StatusCode, header};
use http_body_util::{BodyExt, Full, LengthLimitError, Limited};
use hyper::body::Incoming;
use hyper::service::service_fn;
use hyper_util::rt::{TokioExecutor, TokioIo, TokioTimer};
use hyper_util::server::conn::auto;
use hyper_util::server::graceful::GracefulShutdown;
use std::convert::Infallible;
use std::future::Future;
use std::sync::Arc;
use std::time::Duration;
use tokio::net::TcpListener;

/// Room above the largest file for nothing in particular: the largest body is a whole file.
const BODY_SLACK: u64 = 64 * 1024;

/// How long clients get: slow ones don't hold a connection and its memory for ever.
#[derive(Clone, Copy, Debug)]
pub struct Timeouts {
    /// To send a request's headers.
    pub headers: Duration,
    /// To send a request's body: a whole file, up to the group's size, on a slow line.
    pub body: Duration,
    /// For requests in progress to finish once the server is told to stop.
    pub drain: Duration,
}

impl Default for Timeouts {
    fn default() -> Self {
        Self {
            headers: Duration::from_secs(30),
            body: Duration::from_secs(600),
            drain: Duration::from_secs(30),
        }
    }
}

/// HTTP/2 streams per connection: each may hold a whole body in memory.
const MAX_STREAMS: u32 = 8;

fn refusal(status: StatusCode, body: &'static [u8]) -> Response<Full<Bytes>> {
    let mut response = Response::new(Full::new(Bytes::from_static(body)));
    *response.status_mut() = status;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    response
}

async fn respond<S: Storage>(
    service: Arc<Service<S>>,
    timeouts: Timeouts,
    request: Request<Incoming>,
) -> Result<Response<Full<Bytes>>, Infallible> {
    let max = service.limits().group_bytes.saturating_add(BODY_SLACK);
    let (parts, body) = request.into_parts();
    let limited = Limited::new(body, usize::try_from(max).unwrap_or(usize::MAX)).collect();
    let body = match tokio::time::timeout(timeouts.body, limited).await {
        Ok(Ok(collected)) => collected.to_bytes(),
        // Over the limit, or the body broke off.
        Ok(Err(err)) if err.downcast_ref::<LengthLimitError>().is_some() => {
            return Ok(refusal(
                StatusCode::PAYLOAD_TOO_LARGE,
                br#"{"error":"too_large"}"#,
            ));
        }
        Ok(Err(_)) => {
            return Ok(refusal(
                StatusCode::BAD_REQUEST,
                br#"{"error":"bad_request"}"#,
            ));
        }
        Err(_) => {
            return Ok(refusal(
                StatusCode::REQUEST_TIMEOUT,
                br#"{"error":"timeout"}"#,
            ));
        }
    };
    let handled = service.handle(Request::from_parts(parts, body)).await;
    Ok(handled.response.map(Full::new))
}

/// Serves until `shutdown` completes. Then it takes no new connections, and those open get
/// `timeouts.drain` to finish the requests they are in the middle of.
pub async fn serve<S: Storage>(
    listener: TcpListener,
    service: Arc<Service<S>>,
    timeouts: Timeouts,
    shutdown: impl Future<Output = ()>,
) {
    let mut builder = auto::Builder::new(TokioExecutor::new());
    builder
        .http1()
        .timer(TokioTimer::new())
        .header_read_timeout(timeouts.headers);
    builder
        .http2()
        .timer(TokioTimer::new())
        .max_concurrent_streams(MAX_STREAMS)
        .keep_alive_interval(Some(Duration::from_secs(60)))
        .keep_alive_timeout(Duration::from_secs(20));
    let graceful = GracefulShutdown::new();
    tokio::pin!(shutdown);
    loop {
        let stream = tokio::select! {
            accepted = listener.accept() => match accepted {
                Ok((stream, _address)) => stream,
                // Out of file descriptors and the like: wait a moment rather than spin.
                Err(_) => {
                    tokio::time::sleep(Duration::from_millis(100)).await;
                    continue;
                }
            },
            () = &mut shutdown => break,
        };
        let service = service.clone();
        let handler = service_fn(move |request| respond(service.clone(), timeouts, request));
        let connection = builder
            .serve_connection(TokioIo::new(stream), handler)
            .into_owned();
        let connection = graceful.watch(connection);
        // A client that goes away mid-request is no error of ours.
        tokio::spawn(async move {
            let _ = connection.await;
        });
    }
    drop(listener);
    let _ = tokio::time::timeout(timeouts.drain, graceful.shutdown()).await;
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::fs::FsStorage;
    use crate::limits::Limits;
    use crate::service::SystemClock;
    use crate::signed::Secret;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    use tokio::net::TcpStream;
    use tokio::sync::oneshot;

    struct Running {
        address: std::net::SocketAddr,
        stop: Option<oneshot::Sender<()>>,
        done: tokio::task::JoinHandle<()>,
        _dir: tempfile::TempDir,
    }

    async fn start(timeouts: Timeouts) -> Running {
        let dir = tempfile::tempdir().unwrap();
        let storage = FsStorage::open(dir.path()).await.unwrap();
        let service = Arc::new(Service::new(
            storage,
            Limits::default(),
            Secret::new(&[3; 32]),
            Arc::new(SystemClock),
        ));
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let (stop, stopped) = oneshot::channel();
        let done = tokio::spawn(serve(listener, service, timeouts, async {
            let _ = stopped.await;
        }));
        Running {
            address,
            stop: Some(stop),
            done,
            _dir: dir,
        }
    }

    fn quick() -> Timeouts {
        Timeouts {
            headers: Duration::from_millis(300),
            body: Duration::from_millis(300),
            drain: Duration::from_secs(5),
        }
    }

    /// Everything the server sends until it closes the connection.
    async fn answer(stream: &mut TcpStream) -> String {
        let mut text = Vec::new();
        tokio::time::timeout(Duration::from_secs(5), stream.read_to_end(&mut text))
            .await
            .expect("the server should close the connection")
            .unwrap();
        String::from_utf8_lossy(&text).into_owned()
    }

    const PARTIAL: &[u8] =
        b"PUT /v1/pairing/x HTTP/1.1\r\nhost: s\r\nconnection: close\r\ncontent-length: 4\r\n\r\nab";

    #[tokio::test]
    async fn a_client_too_slow_with_its_headers_is_dropped() {
        let server = start(quick()).await;
        let mut stream = TcpStream::connect(server.address).await.unwrap();
        stream.write_all(b"GET /v1/chall").await.unwrap();
        answer(&mut stream).await;
    }

    #[tokio::test]
    async fn a_client_too_slow_with_its_body_gets_a_timeout() {
        let server = start(quick()).await;
        let mut stream = TcpStream::connect(server.address).await.unwrap();
        stream.write_all(PARTIAL).await.unwrap();
        let text = answer(&mut stream).await;
        assert!(text.starts_with("HTTP/1.1 408"), "{text}");
        assert!(text.contains("cache-control: no-store"), "{text}");
        assert!(text.ends_with(r#"{"error":"timeout"}"#), "{text}");
    }

    #[tokio::test]
    async fn stopping_lets_a_request_in_progress_finish() {
        let mut server = start(Timeouts {
            body: Duration::from_secs(5),
            ..quick()
        })
        .await;
        let mut stream = TcpStream::connect(server.address).await.unwrap();
        stream.write_all(PARTIAL).await.unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        server.stop.take().unwrap().send(()).unwrap();
        tokio::time::sleep(Duration::from_millis(100)).await;
        // The request in progress still gets its answer.
        stream.write_all(b"cd").await.unwrap();
        let text = answer(&mut stream).await;
        assert!(text.starts_with("HTTP/1.1 400"), "{text}");
        assert!(text.ends_with(r#"{"error":"bad_slot"}"#), "{text}");
        tokio::time::timeout(Duration::from_secs(5), server.done)
            .await
            .unwrap()
            .unwrap();
    }
}

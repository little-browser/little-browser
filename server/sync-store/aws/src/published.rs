// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The releases Little Browser published, read from its `releases.json` as the store function
//! runs: what a check's client counts as ([`Releases::counted_as`]).

use std::future::Future;
use std::sync::RwLock;
use std::time::{Duration, Instant};
use sync_store::releases::Releases;
use sync_store::service::Client;

/// How often the list is read again: a new release counts as itself within minutes of being
/// published.
pub const EVERY: Duration = Duration::from_secs(5 * 60);

/// How long reading it may take: an answer waits for it now and then ([`Published::beside`]).
const TIMEOUT: Duration = Duration::from_secs(2);

/// The published releases, and when they were last asked for.
#[derive(Debug, Default)]
pub struct Published {
    url: Option<String>,
    every: Duration,
    releases: RwLock<(Releases, Option<Instant>)>,
}

impl Published {
    /// The list at `url`, read again once `every` has passed since it was last asked for. None
    /// yet, and none at all without a `url`: then no version counts as a release.
    pub fn new(url: Option<String>, every: Duration) -> Self {
        Published {
            url: url.filter(|u| !u.is_empty()),
            every,
            ..Default::default()
        }
    }

    /// Reads the list again if it is due; a failure keeps the one it had until the next time.
    pub async fn refresh(&self) {
        let Some(url) = &self.url else {
            return;
        };
        {
            let mut releases = self.releases.write().unwrap_or_else(|e| e.into_inner());
            if releases.1.is_some_and(|at| at.elapsed() < self.every) {
                return;
            }
            releases.1 = Some(Instant::now());
        }
        let fetched = async {
            let client = reqwest::Client::builder().timeout(TIMEOUT).build().ok()?;
            let response = client.get(url).send().await.ok()?.error_for_status().ok()?;
            Releases::from_json(&response.bytes().await.ok()?)
        };
        match fetched.await {
            Some(fetched) => {
                self.releases.write().unwrap_or_else(|e| e.into_inner()).0 = fetched;
            }
            None => eprintln!("releases: not read"),
        }
    }

    /// Does `work` (a request), and reads the list again beside it if it is due. Not after it:
    /// Lambda freezes the function once it has answered, so what is still running then waits
    /// for the next request, and may never be done.
    pub async fn beside<T>(&self, work: impl Future<Output = T>) -> T {
        tokio::join!(work, self.refresh()).0
    }

    pub fn counted_as(&self, client: &Client) -> (String, String) {
        let releases = self.releases.read().unwrap_or_else(|e| e.into_inner());
        releases.0.counted_as(client)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Read, Write};
    use std::net::TcpListener;
    use std::thread;

    /// A server answering one request with each of `answers` (status and body), then gone.
    fn serve(answers: Vec<(&'static str, String)>) -> String {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let url = format!("http://{}/releases.json", listener.local_addr().unwrap());
        thread::spawn(move || {
            for (status, body) in answers {
                let (mut stream, _) = listener.accept().unwrap();
                let mut request = Vec::new();
                let mut buffer = [0; 1024];
                while !request.ends_with(b"\r\n\r\n") {
                    match stream.read(&mut buffer) {
                        Ok(0) | Err(_) => break,
                        Ok(n) => request.extend_from_slice(&buffer[..n]),
                    }
                }
                let _ = write!(
                    stream,
                    "HTTP/1.1 {status}\r\ncontent-length: {}\r\nconnection: close\r\n\r\n{body}",
                    body.len()
                );
            }
        });
        url
    }

    fn list(version: &str) -> (&'static str, String) {
        let body = format!(
            r#"{{"releases": [{{"version": "{version}", "files": [{{"platform": "macos"}}]}}]}}"#
        );
        ("200 OK", body)
    }

    fn counted(published: &Published, version: &str) -> String {
        let client = Client::Named {
            platform: "macos".into(),
            version: version.into(),
        };
        published.counted_as(&client).1
    }

    const FIRST: &str = "159.0.8154.112-1";
    const SECOND: &str = "159.0.8154.112-2";

    #[tokio::test]
    async fn a_new_release_is_read_by_the_time_a_request_is_answered() {
        let published =
            Published::new(Some(serve(vec![list(FIRST), list(SECOND)])), Duration::ZERO);
        published.refresh().await;
        assert_eq!(counted(&published, FIRST), FIRST);
        assert_eq!(counted(&published, SECOND), "other");
        // Nothing runs once the answer is out, so the list was read before.
        assert_eq!(published.beside(async { "answer" }).await, "answer");
        assert_eq!(counted(&published, SECOND), SECOND);
        assert_eq!(counted(&published, FIRST), "other");
    }

    #[tokio::test]
    async fn a_list_that_cant_be_read_keeps_the_last_one() {
        let answers = vec![
            list(FIRST),
            ("500 Internal Server Error", String::new()),
            ("200 OK", "<html>".to_string()),
        ];
        let published = Published::new(Some(serve(answers)), Duration::ZERO);
        // The last time, there is no server any more.
        for _ in 0..4 {
            published.beside(async {}).await;
            assert_eq!(counted(&published, FIRST), FIRST);
        }
    }

    #[tokio::test]
    async fn the_list_is_asked_for_only_when_due_and_only_with_a_url() {
        let published = Published::new(Some(serve(vec![list(FIRST), list(SECOND)])), EVERY);
        for _ in 0..3 {
            published.beside(async {}).await;
            assert_eq!(counted(&published, FIRST), FIRST);
        }
        for url in [None, Some(String::new())] {
            let published = Published::new(url, Duration::ZERO);
            published.beside(async {}).await;
            assert_eq!(counted(&published, FIRST), "other");
        }
    }
}

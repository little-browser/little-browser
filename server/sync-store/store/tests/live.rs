// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A whole sync and pairing round over HTTP, as a client does it: against the standalone
//! server started here, or against a running store when `SYNC_STORE_URL` is set (CI checks
//! the dev store this way after each deploy):
//!
//! ```bash
//! SYNC_STORE_URL=https://sync-dev.littlebrowser.app cargo test --release --test live
//! ```
//!
//! It leaves nothing behind: the group and the pairing slot it makes are deleted at the end.

use reqwest::{Client, Method, StatusCode, redirect};
use serde_json::{Value, json};
use std::sync::Arc;
use sync_store::fs::FsStorage;
use sync_store::ids::{GroupId, SlotId, Token};
use sync_store::limits::Limits;
use sync_store::server::Timeouts;
use sync_store::service::{Service, SystemClock, body_hash};
use sync_store::signed::{Secret, solve};

/// Larger than any store's inline limit (4 MB), so it goes through an upload address.
const LARGE: usize = 4 * 1024 * 1024 + 512 * 1024;

struct Store {
    base: String,
    client: Client,
    // Keeps the local server's folder until the test ends.
    _dir: Option<tempfile::TempDir>,
}

impl Store {
    async fn start() -> Self {
        // No redirects followed by the client: a download address gets no token header.
        let client = Client::builder()
            .redirect(redirect::Policy::none())
            .build()
            .unwrap();
        if let Ok(base) = std::env::var("SYNC_STORE_URL") {
            let base = format!("{}/", base.trim_end_matches('/'));
            return Self {
                base,
                client,
                _dir: None,
            };
        }
        let dir = tempfile::tempdir().unwrap();
        let storage = FsStorage::open(dir.path()).await.unwrap();
        let limits = Limits {
            group_pow_bits: 8,
            pairing_pow_bits: 4,
            ..Limits::default()
        };
        let service = Arc::new(Service::new(
            storage,
            limits,
            Secret::new(&sync_store::ids::random()),
            Arc::new(SystemClock),
        ));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let base = format!("http://{}/", listener.local_addr().unwrap());
        tokio::spawn(sync_store::server::serve(
            listener,
            service,
            Timeouts::default(),
            None,
            std::future::pending(),
        ));
        Self {
            base,
            client,
            _dir: Some(dir),
        }
    }

    fn url(&self, path: &str) -> String {
        reqwest::Url::parse(&self.base)
            .unwrap()
            .join(path)
            .unwrap()
            .to_string()
    }

    /// A request with its body's hash, as every client sends it, and to the store, the client
    /// it comes from (a version alone, which Little Browser's store counts as a `dev` build).
    async fn send(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, String)],
        body: Vec<u8>,
    ) -> reqwest::Response {
        let mut request = self.client.request(method, self.url(path));
        if path.starts_with("v1/") {
            request = request.header("x-sync-client", "linux/0.0.0.0");
        }
        for (name, value) in headers {
            request = request.header(*name, value);
        }
        if !body.is_empty() {
            request = request.header("x-amz-content-sha256", body_hash(&body));
        }
        request.body(body).send().await.unwrap()
    }

    async fn json(
        &self,
        method: Method,
        path: &str,
        token: &str,
        body: Value,
    ) -> (StatusCode, Value) {
        let body = if body.is_null() {
            vec![]
        } else {
            body.to_string().into_bytes()
        };
        let response = self
            .send(method, path, &[("x-sync-token", token.to_owned())], body)
            .await;
        let status = response.status();
        let text = response.bytes().await.unwrap();
        (status, serde_json::from_slice(&text).unwrap_or(Value::Null))
    }

    async fn solved(&self, purpose: &str) -> (String, u64) {
        let response = self
            .send(
                Method::GET,
                &format!("v1/challenge?for={purpose}"),
                &[],
                vec![],
            )
            .await;
        assert_eq!(response.status(), StatusCode::OK);
        let value: Value = serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
        let challenge = value["challenge"].as_str().unwrap().to_owned();
        let nonce = solve(&challenge).unwrap();
        (challenge, nonce)
    }

    async fn download(&self, group: &str, token: &str, name: &str) -> Vec<u8> {
        let response = self
            .send(
                Method::GET,
                &format!("v1/groups/{group}/files/{name}"),
                &[("x-sync-token", token.to_owned())],
                vec![],
            )
            .await;
        match response.status() {
            StatusCode::OK => response.bytes().await.unwrap().to_vec(),
            StatusCode::TEMPORARY_REDIRECT => {
                let location = response.headers()["location"].to_str().unwrap().to_owned();
                let fetched = self.client.get(self.url(&location)).send().await.unwrap();
                assert_eq!(fetched.status(), StatusCode::OK);
                fetched.bytes().await.unwrap().to_vec()
            }
            other => panic!("download: {other}"),
        }
    }
}

fn random_body(len: usize) -> Vec<u8> {
    let mut body = vec![0u8; len];
    for chunk in body.chunks_mut(32) {
        let random: [u8; 32] = sync_store::ids::random();
        chunk.copy_from_slice(&random[..chunk.len()]);
    }
    body
}

#[tokio::test]
async fn a_group_syncs_and_pairs() {
    let store = Store::start().await;
    let group = GroupId::random().to_string();
    let token = Token::random().to_string();
    let g = |rest: &str| format!("v1/groups/{group}{rest}");

    // Create, with another device's token, as a device that makes a lost group again does.
    let other = Token::random().to_string();
    let other_hash = sync_store::ids::b64(&Token::parse(&other).unwrap().hash());
    let (challenge, nonce) = store.solved("group").await;
    let (status, made) = store
        .json(
            Method::POST,
            "v1/groups",
            "",
            json!({ "group": group, "token": token, "tokens": [other_hash],
                    "challenge": challenge, "nonce": nonce }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let incarnation = made["incarnation"].as_str().unwrap();
    assert_eq!(sync_store::ids::unb64::<16>(incarnation).unwrap().len(), 16);

    let (status, head) = store
        .json(Method::GET, &g("/head"), &token, Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    assert_eq!(head["cursor"], 0);
    assert_eq!(head["incarnation"], incarnation);
    let (status, _) = store
        .json(Method::GET, &g("/head"), &other, Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);

    // A small file, sent in the request.
    let small = random_body(10_000);
    let response = store
        .send(
            Method::PUT,
            &g("/files/change-1"),
            &[("x-sync-token", token.clone())],
            small.clone(),
        )
        .await;
    assert_eq!(response.status(), StatusCode::CREATED);

    // Sent again, as after a lost answer: the same file is where it was listed, and one
    // of another size under its name is told so.
    let headers = [("x-sync-token", token.clone())];
    let path = g("/files/change-1");
    let again = |body| store.send(Method::PUT, &path, &headers, body);
    let response = again(small.clone()).await;
    assert!(response.status().is_success(), "{}", response.status());
    let response = again(random_body(9_000)).await;
    assert_eq!(response.status(), StatusCode::CONFLICT);
    let exists: Value = serde_json::from_slice(&response.bytes().await.unwrap()).unwrap();
    assert_eq!(exists, json!({ "error": "file_exists", "cursor": 1 }));

    // A large one, through an upload address.
    let large = random_body(LARGE);
    let (status, address) = store
        .json(
            Method::POST,
            &g("/files/snapshot-1/upload"),
            &token,
            json!({ "size": LARGE }),
        )
        .await;
    assert_eq!(status, StatusCode::OK, "{address}");
    let mut upload = store
        .client
        .put(store.url(address["url"].as_str().unwrap()))
        .body(large.clone());
    for (name, value) in address["headers"].as_object().unwrap() {
        upload = upload.header(name, value.as_str().unwrap());
    }
    let uploaded = upload.send().await.unwrap();
    assert!(uploaded.status().is_success(), "{}", uploaded.status());
    let (status, committed) = store
        .json(
            Method::POST,
            &g("/files/snapshot-1/commit"),
            &token,
            json!({ "upload": address["upload"] }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED, "{committed}");
    assert_eq!(committed["cursor"], 2);
    // Asked for again, as after a lost answer: the store says where the file is.
    let (status, exists) = store
        .json(
            Method::POST,
            &g("/files/snapshot-1/upload"),
            &token,
            json!({ "size": LARGE }),
        )
        .await;
    assert_eq!(status, StatusCode::CONFLICT);
    assert_eq!(exists, json!({ "error": "file_exists", "cursor": 2 }));

    // Another device catches up.
    let (_, head) = store
        .json(Method::GET, &g("/head"), &token, Value::Null)
        .await;
    assert_eq!(head["cursor"], 2);
    assert_eq!(head["bytes"], (small.len() + LARGE) as u64);
    let (_, list) = store
        .json(Method::GET, &g("/files?after=0"), &token, Value::Null)
        .await;
    let names: Vec<_> = list["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f["name"].as_str().unwrap().to_owned())
        .collect();
    assert_eq!(names, ["change-1", "snapshot-1"]);
    assert_eq!(store.download(&group, &token, "change-1").await, small);
    assert_eq!(store.download(&group, &token, "snapshot-1").await, large);

    // A second device gets its own token, then removes the first one.
    let new_token = Token::random().to_string();
    let (status, _) = store
        .json(
            Method::POST,
            &g("/tokens"),
            &token,
            json!({ "token": new_token }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let first = sync_store::ids::b64(&Token::parse(&token).unwrap().hash());
    let second = sync_store::ids::b64(&Token::parse(&new_token).unwrap().hash());
    // The second device lets in a third, then keeps only its own token: the first goes, the
    // third (just let in by one that stays) stays for now.
    let third = Token::random().to_string();
    let (status, _) = store
        .json(
            Method::POST,
            &g("/tokens"),
            &new_token,
            json!({ "token": third }),
        )
        .await;
    assert_eq!(status, StatusCode::CREATED);
    let (status, kept) = store
        .json(
            Method::POST,
            &g("/tokens/keep"),
            &token,
            json!({ "tokens": [second] }),
        )
        .await;
    // The token the group was made with goes: nobody named it, and no kept token let it in.
    assert_eq!((status, &kept["removed"]), (StatusCode::OK, &json!(1)));
    let (status, _) = store
        .json(Method::GET, &g("/head"), &other, Value::Null)
        .await;
    assert_eq!(status, StatusCode::FORBIDDEN);
    assert!(kept["again_after"].as_u64().is_some());
    let (status, kept) = store
        .json(
            Method::POST,
            &g("/tokens/keep"),
            &new_token,
            json!({ "tokens": [] }),
        )
        .await;
    assert_eq!((status, &kept["removed"]), (StatusCode::OK, &json!(1)));
    let (status, _) = store
        .json(Method::GET, &g("/head"), &third, Value::Null)
        .await;
    assert_eq!(status, StatusCode::OK);
    // Removing the first by its hash: gone already, which changes nothing.
    let (status, _) = store
        .json(
            Method::DELETE,
            &g(&format!("/tokens/{first}")),
            &new_token,
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, refused) = store
        .json(Method::GET, &g("/head"), &token, Value::Null)
        .await;
    assert_eq!(
        (status, refused["error"].as_str()),
        (StatusCode::FORBIDDEN, Some("wrong_token"))
    );

    let (status, _) = store
        .json(
            Method::DELETE,
            &g("/files/change-1"),
            &new_token,
            Value::Null,
        )
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);

    // Pairing: the new device writes, the existing one answers, the new one clears the slot.
    let slot = SlotId::random().to_string();
    let path = format!("v1/pairing/{slot}");
    let (challenge, nonce) = store.solved("pairing").await;
    let created = store
        .send(
            Method::PUT,
            &path,
            &[
                ("x-sync-challenge", challenge),
                ("x-sync-nonce", nonce.to_string()),
            ],
            b"hello from the new device".to_vec(),
        )
        .await;
    assert_eq!(created.status(), StatusCode::CREATED);
    let read = store.send(Method::GET, &path, &[], vec![]).await;
    assert_eq!(
        read.bytes().await.unwrap().as_ref(),
        b"hello from the new device"
    );
    let answered = store
        .send(Method::PUT, &path, &[], b"sealed keys".to_vec())
        .await;
    assert_eq!(answered.status(), StatusCode::NO_CONTENT);
    let read = store.send(Method::GET, &path, &[], vec![]).await;
    assert_eq!(read.bytes().await.unwrap().as_ref(), b"sealed keys");
    let cleared = store.send(Method::DELETE, &path, &[], vec![]).await;
    assert_eq!(cleared.status(), StatusCode::NO_CONTENT);
    let gone = store.send(Method::GET, &path, &[], vec![]).await;
    assert_eq!(gone.status(), StatusCode::NOT_FOUND);

    // Turning sync off on the last device.
    let (status, _) = store
        .json(Method::DELETE, &g(""), &new_token, Value::Null)
        .await;
    assert_eq!(status, StatusCode::NO_CONTENT);
    let (status, gone) = store
        .json(Method::GET, &g("/head"), &new_token, Value::Null)
        .await;
    assert_eq!(
        (status, gone["error"].as_str()),
        (StatusCode::NOT_FOUND, Some("no_group"))
    );
}

#[tokio::test]
async fn a_body_over_the_limit_is_refused() {
    // Only the local server: a deployed store is protected by the firewall and the function
    // URL's own payload limit as well, which answer differently.
    if std::env::var("SYNC_STORE_URL").is_ok() {
        return;
    }
    let store = Store::start().await;
    let response = store
        .client
        .put(store.url("v1/pairing/x"))
        .body(vec![
            0u8;
            Limits::default().group_bytes as usize + 65 * 1024
        ])
        .send()
        .await
        .unwrap();
    assert_eq!(response.status(), StatusCode::PAYLOAD_TOO_LARGE);
    assert_eq!(response.headers()["cache-control"], "no-store");
}

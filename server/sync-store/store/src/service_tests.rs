// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The protocol, request by request, over the folder storage wrapped in `Wrap`, which can fail,
//! redirect or race on demand.

use crate::fs::FsStorage;
use crate::ids::{BlobKey, FileName, GroupId, SlotId, Token};
use crate::limits::Limits;
use crate::rate::ClientAddress;
use crate::service::{Client, Clock, Limit, Metric, Report, Service, body_hash};
use crate::signed::{self, Secret, solve};
use crate::storage::{
    Address, Commit, CommitOutcome, FileEntry, Group, Result, Slot, Storage, StorageError,
};
use bytes::Bytes;
use http::{HeaderMap, Method, Request, StatusCode};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};

const START: u64 = 1_800_000_000; // a Unix hour and day boundary is not special here

struct TestClock(AtomicU64);

impl Clock for TestClock {
    fn now(&self) -> u64 {
        self.0.load(Ordering::SeqCst)
    }
}

/// The folder storage, plus: `fail` makes every call an error; `inline` and `addresses` act
/// like S3 (presigned addresses, a response size limit); `races` makes that many commits
/// report another device's commit first.
struct Wrap {
    inner: FsStorage,
    fail: AtomicBool,
    /// When not negative: that many more calls succeed, then every call fails.
    fail_in: AtomicI64,
    /// On a forced race, the other device commits a file of this size first (0: none).
    race_fill: AtomicU64,
    /// On a forced race, the other device deletes the group.
    race_delete: AtomicBool,
    /// The other device creates the pairing slot just before this one does.
    slot_race: AtomicBool,
    inline: AtomicU64,
    addresses: AtomicBool,
    races: AtomicU32,
    /// That many token replacements find another token let in first.
    token_races: AtomicU32,
    bad_address: AtomicBool,
    /// The next commit lands, but its answer is lost: 1, as an error; 2, as a write retried
    /// after it landed, which then finds its own file there.
    landed: AtomicU32,
    /// Counts pairing slots per address itself, as a storage shared by several processes does
    /// (`address_counts`: each key's count and the end of its window).
    shared_counts: AtomicBool,
    address_counts: std::sync::Mutex<std::collections::HashMap<[u8; 16], (u32, u64)>>,
}

impl Wrap {
    fn check(&self) -> Result<()> {
        let left = self.fail_in.load(Ordering::SeqCst);
        if left > 0 {
            self.fail_in.store(left - 1, Ordering::SeqCst);
        } else if left == 0 {
            self.fail.store(true, Ordering::SeqCst);
        }
        if self.fail.load(Ordering::SeqCst) {
            Err(StorageError("broken".into()))
        } else {
            Ok(())
        }
    }
}

impl Storage for Wrap {
    async fn group(&self, id: &GroupId, now: u64) -> Result<Option<Group>> {
        self.check()?;
        self.inner.group(id, now).await
    }
    async fn create_group(&self, group: &Group, now: u64) -> Result<bool> {
        self.check()?;
        self.inner.create_group(group, now).await
    }
    async fn touch_group(&self, id: &GroupId, seen_day: u64, expires: u64, now: u64) -> Result<()> {
        self.check()?;
        self.inner.touch_group(id, seen_day, expires, now).await
    }
    async fn add_token(
        &self,
        id: &GroupId,
        token_sha256: &[u8; 32],
        by: &[u8; 32],
        max: usize,
        now: u64,
    ) -> Result<bool> {
        self.check()?;
        self.inner.add_token(id, token_sha256, by, max, now).await
    }
    async fn remove_token(
        &self,
        id: &GroupId,
        token_sha256: &[u8; 32],
        now: u64,
    ) -> Result<Option<usize>> {
        self.check()?;
        self.inner.remove_token(id, token_sha256, now).await
    }
    async fn replace_tokens(
        &self,
        id: &GroupId,
        expected: &[[u8; 32]],
        tokens: &[[u8; 32]],
        now: u64,
    ) -> Result<Option<bool>> {
        self.check()?;
        let races = self.token_races.load(Ordering::SeqCst);
        if races > 0 {
            // A token the request doesn't name lets another in first.
            self.token_races.store(races - 1, Ordering::SeqCst);
            let by = [0xee; 32];
            self.inner
                .add_token(id, &[races as u8; 32], &by, 16, now)
                .await?;
        }
        self.inner.replace_tokens(id, expected, tokens, now).await
    }
    async fn delete_group(&self, id: &GroupId) -> Result<()> {
        self.check()?;
        self.inner.delete_group(id).await
    }
    async fn list_files(&self, id: &GroupId, after: u64, limit: usize) -> Result<Vec<FileEntry>> {
        self.check()?;
        self.inner.list_files(id, after, limit).await
    }
    async fn file(&self, id: &GroupId, name: &FileName) -> Result<Option<FileEntry>> {
        self.check()?;
        self.inner.file(id, name).await
    }
    async fn put_blob(&self, id: &GroupId, key: &BlobKey, body: Bytes) -> Result<()> {
        self.check()?;
        self.inner.put_blob(id, key, body).await
    }
    async fn read_blob(&self, id: &GroupId, key: &BlobKey) -> Result<Option<Bytes>> {
        self.check()?;
        self.inner.read_blob(id, key).await
    }
    async fn delete_blob(&self, id: &GroupId, key: &BlobKey) -> Result<()> {
        self.check()?;
        self.inner.delete_blob(id, key).await
    }
    async fn commit_file(&self, id: &GroupId, commit: &Commit) -> Result<CommitOutcome> {
        self.check()?;
        let races = self.races.load(Ordering::SeqCst);
        if races > 0 {
            self.races.store(races - 1, Ordering::SeqCst);
            let fill = self.race_fill.load(Ordering::SeqCst);
            if fill > 0 {
                let group = self.inner.group(id, commit.now).await?.unwrap();
                let other = Commit {
                    name: FileName::parse("other").unwrap(),
                    key: BlobKey::random(),
                    size: fill,
                    after_cursor: group.cursor,
                    ..commit.clone()
                };
                let outcome = self.inner.commit_file(id, &other).await?;
                assert_eq!(outcome, CommitOutcome::Committed);
            }
            if self.race_delete.load(Ordering::SeqCst) {
                self.inner.delete_group(id).await?;
            }
            return Ok(CommitOutcome::MetaChanged);
        }
        match self.landed.swap(0, Ordering::SeqCst) {
            0 => self.inner.commit_file(id, commit).await,
            how => {
                assert_eq!(
                    self.inner.commit_file(id, commit).await?,
                    CommitOutcome::Committed
                );
                if how == 1 {
                    Err(StorageError("timed out".into()))
                } else {
                    Ok(CommitOutcome::MetaChanged)
                }
            }
        }
    }
    async fn remove_file(&self, id: &GroupId, file: &FileEntry, now: u64) -> Result<bool> {
        self.check()?;
        self.inner.remove_file(id, file, now).await
    }
    async fn charge_download(
        &self,
        id: &GroupId,
        day: u64,
        size: u64,
        max: u64,
        now: u64,
    ) -> Result<bool> {
        self.check()?;
        self.inner.charge_download(id, day, size, max, now).await
    }
    async fn upload_address(
        &self,
        id: &GroupId,
        key: &BlobKey,
        size: u64,
        seconds: u64,
    ) -> Result<Option<Address>> {
        self.check()?;
        if self.addresses.load(Ordering::SeqCst) {
            return Ok(Some(Address {
                url: format!("https://blobs.example/{key}?expires={seconds}"),
                headers: vec![("content-length".into(), size.to_string())],
            }));
        }
        self.inner.upload_address(id, key, size, seconds).await
    }
    async fn put_pending(&self, id: &GroupId, key: &BlobKey, body: Bytes) -> Result<()> {
        self.check()?;
        self.inner.put_pending(id, key, body).await
    }
    async fn promote_pending(&self, id: &GroupId, key: &BlobKey) -> Result<Option<u64>> {
        self.check()?;
        self.inner.promote_pending(id, key).await
    }
    fn inline_download_bytes(&self) -> u64 {
        self.inline.load(Ordering::SeqCst)
    }
    async fn download_address(&self, _id: &GroupId, key: &BlobKey, seconds: u64) -> Result<String> {
        self.check()?;
        if self.bad_address.load(Ordering::SeqCst) {
            return Ok("bad\naddress".into());
        }
        Ok(format!("https://blobs.example/{key}?expires={seconds}"))
    }
    async fn slot(&self, id: &SlotId, now: u64) -> Result<Option<Slot>> {
        self.check()?;
        self.inner.slot(id, now).await
    }
    async fn create_slot(&self, slot: &Slot, now: u64) -> Result<bool> {
        self.check()?;
        if self.slot_race.load(Ordering::SeqCst) {
            let theirs = Slot {
                body: Bytes::from_static(b"theirs"),
                ..slot.clone()
            };
            assert!(self.inner.create_slot(&theirs, now).await?);
        }
        self.inner.create_slot(slot, now).await
    }
    async fn update_slot(&self, id: &SlotId, body: Bytes, now: u64) -> Result<bool> {
        self.check()?;
        self.inner.update_slot(id, body, now).await
    }
    async fn delete_slot(&self, id: &SlotId) -> Result<()> {
        self.check()?;
        self.inner.delete_slot(id).await
    }
    async fn spend_challenge(&self, id: &[u8; 16], expires: u64, now: u64) -> Result<bool> {
        self.check()?;
        self.inner.spend_challenge(id, expires, now).await
    }
    async fn count_pairing_address(
        &self,
        key: &[u8; 16],
        max: u32,
        ends: u64,
        now: u64,
    ) -> Result<Option<bool>> {
        self.check()?;
        if !self.shared_counts.load(Ordering::SeqCst) {
            return self.inner.count_pairing_address(key, max, ends, now).await;
        }
        let mut counts = self.address_counts.lock().unwrap();
        let (count, until) = counts.entry(*key).or_insert((0, ends));
        assert_eq!(*until, ends, "a key belongs to one window");
        assert!(now < ends);
        if *count >= max {
            return Ok(Some(false));
        }
        *count += 1;
        Ok(Some(true))
    }
}

struct Reply {
    status: StatusCode,
    headers: HeaderMap,
    body: Bytes,
    metrics: Vec<(Metric, u64)>,
    checked_by: Option<Client>,
}

impl Reply {
    fn json(&self) -> Value {
        serde_json::from_slice(&self.body).unwrap_or(Value::Null)
    }

    fn error(&self) -> String {
        self.json()["error"].as_str().unwrap_or("").to_owned()
    }

    fn counted(&self, metric: Metric) -> u64 {
        self.metrics
            .iter()
            .filter(|(m, _)| *m == metric)
            .map(|(_, n)| n)
            .sum()
    }
}

struct Test {
    service: Service<Wrap>,
    clock: Arc<TestClock>,
    _dir: tempfile::TempDir,
}

fn test_limits() -> Limits {
    Limits {
        group_bytes: 1_000,
        inline_upload_bytes: 100,
        uploads_per_hour: 5,
        download_bytes_per_day: 2_000,
        retention_days: 10,
        group_pow_bits: 4,
        pairing_pow_bits: 2,
        pairing_bytes: 50,
        list_files: 3,
        ..Limits::default()
    }
}

/// A group made through the protocol.
struct Made {
    id: String,
    token: String,
}

impl Test {
    async fn new() -> Self {
        Self::with(test_limits()).await
    }

    async fn with(limits: Limits) -> Self {
        let dir = tempfile::tempdir().unwrap();
        let storage = Wrap {
            inner: FsStorage::open(dir.path()).await.unwrap(),
            fail: AtomicBool::new(false),
            fail_in: AtomicI64::new(-1),
            race_fill: AtomicU64::new(0),
            race_delete: AtomicBool::new(false),
            slot_race: AtomicBool::new(false),
            inline: AtomicU64::new(u64::MAX),
            addresses: AtomicBool::new(false),
            races: AtomicU32::new(0),
            token_races: AtomicU32::new(0),
            bad_address: AtomicBool::new(false),
            landed: AtomicU32::new(0),
            shared_counts: AtomicBool::new(false),
            address_counts: Default::default(),
        };
        let clock = Arc::new(TestClock(AtomicU64::new(START)));
        let service = Service::new(storage, limits, Secret::new(&[5; 32]), clock.clone());
        Self {
            service,
            clock,
            _dir: dir,
        }
    }

    fn advance(&self, seconds: u64) {
        self.clock.0.fetch_add(seconds, Ordering::SeqCst);
    }

    fn now(&self) -> u64 {
        self.clock.now()
    }

    fn storage(&self) -> &Wrap {
        self.service.storage()
    }

    async fn call(
        &self,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Reply {
        self.call_from(None, method, path, headers, body).await
    }

    /// A request the front end says came from `client`.
    async fn call_from(
        &self,
        client: Option<&str>,
        method: Method,
        path: &str,
        headers: &[(&str, &str)],
        body: &[u8],
    ) -> Reply {
        let mut request = Request::builder().method(method).uri(path);
        if let Some(client) = client {
            request = request.extension(ClientAddress(client.parse().unwrap()));
        }
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let handled = self
            .service
            .handle(request.body(Bytes::copy_from_slice(body)).unwrap())
            .await;
        let (parts, body) = handled.response.into_parts();
        Reply {
            status: parts.status,
            headers: parts.headers,
            body,
            metrics: handled.metrics,
            checked_by: handled.checked_by,
        }
    }

    async fn group_call(&self, made: &Made, method: Method, rest: &str, body: &[u8]) -> Reply {
        let path = format!("/v1/groups/{}{rest}", made.id);
        self.call(method, &path, &[("x-sync-token", &made.token)], body)
            .await
    }

    async fn solved(&self, purpose: &str) -> (String, u64) {
        let reply = self
            .call(
                Method::GET,
                &format!("/v1/challenge?for={purpose}"),
                &[],
                b"",
            )
            .await;
        let challenge = reply.json()["challenge"].as_str().unwrap().to_owned();
        let nonce = solve(&challenge).unwrap();
        (challenge, nonce)
    }

    async fn create(&self) -> Made {
        let made = Made {
            id: GroupId::random().to_string(),
            token: Token::random().to_string(),
        };
        let (challenge, nonce) = self.solved("group").await;
        let body = json!({ "group": made.id, "token": made.token, "challenge": challenge, "nonce": nonce });
        let reply = self
            .call(Method::POST, "/v1/groups", &[], body.to_string().as_bytes())
            .await;
        assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.error());
        assert_eq!(reply.counted(Metric::GroupsCreated), 1);
        made
    }

    async fn put(&self, made: &Made, name: &str, body: &[u8]) -> Reply {
        self.group_call(made, Method::PUT, &format!("/files/{name}"), body)
            .await
    }

    async fn group(&self, made: &Made) -> Option<Group> {
        self.storage()
            .group(&GroupId::parse(&made.id).unwrap(), self.now())
            .await
            .unwrap()
    }
}

#[tokio::test]
async fn challenges() {
    let t = Test::new().await;
    let reply = t.call(Method::GET, "/v1/challenge", &[], b"").await;
    assert_eq!(reply.status, StatusCode::OK);
    let value = reply.json();
    assert_eq!(value["difficulty"], 4);
    assert_eq!(value["expires"], START + 600);
    assert!(
        signed::verify_challenge(
            &Secret::new(&[5; 32]),
            value["challenge"].as_str().unwrap(),
            solve(value["challenge"].as_str().unwrap()).unwrap(),
            signed::Purpose::Group,
            START
        )
        .is_ok()
    );
    let pairing = t
        .call(Method::GET, "/v1/challenge?for=pairing", &[], b"")
        .await;
    assert_eq!(pairing.json()["difficulty"], 2);
    let bad = t.call(Method::GET, "/v1/challenge?for=fun", &[], b"").await;
    assert_eq!(
        (bad.status, bad.error().as_str()),
        (StatusCode::BAD_REQUEST, "bad_request")
    );
    let post = t.call(Method::POST, "/v1/challenge", &[], b"").await;
    assert_eq!(post.status, StatusCode::METHOD_NOT_ALLOWED);
    assert_eq!(post.headers["cache-control"], "no-store");
}

#[tokio::test]
async fn creating_groups() {
    let t = Test::new().await;
    let made = t.create().await;
    let group = t.group(&made).await.unwrap();
    assert_eq!(group.tokens, [Token::parse(&made.token).unwrap().hash()]);
    assert_eq!(group.expires, START + 10 * 86_400);

    let tr = &t;
    let post = move |body: Value| async move {
        tr.call(Method::POST, "/v1/groups", &[], body.to_string().as_bytes())
            .await
    };
    // The same group again, with a fresh challenge.
    let (challenge, nonce) = t.solved("group").await;
    let again =
        json!({ "group": made.id, "token": made.token, "challenge": challenge, "nonce": nonce });
    let reply = post(again.clone()).await;
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (StatusCode::CONFLICT, "group_exists")
    );
    // A spent challenge, even for another group.
    let other = json!({ "group": GroupId::random().to_string(), "token": made.token, "challenge": challenge, "nonce": nonce });
    let reply = post(other).await;
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (StatusCode::CONFLICT, "challenge_spent")
    );
    assert_eq!(reply.counted(Metric::PowFailures), 1);

    let (challenge, nonce) = t.solved("group").await;
    let wrong_nonce = (0..)
        .find(|&n| signed::work(&crate::ids::unb64::<43>(&challenge).unwrap(), n) < 4)
        .unwrap();
    let group = GroupId::random().to_string();
    for (body, status, code) in [
        (
            json!({ "group": "x", "token": made.token, "challenge": challenge, "nonce": nonce }),
            StatusCode::BAD_REQUEST,
            "bad_group",
        ),
        (
            json!({ "group": group, "token": "x", "challenge": challenge, "nonce": nonce }),
            StatusCode::BAD_REQUEST,
            "bad_token",
        ),
        (
            json!({ "group": group, "token": made.token }),
            StatusCode::BAD_REQUEST,
            "bad_request",
        ),
        (
            json!({ "group": group, "token": made.token, "challenge": "x", "nonce": nonce }),
            StatusCode::FORBIDDEN,
            "challenge_invalid",
        ),
        (
            json!({ "group": group, "token": made.token, "challenge": challenge, "nonce": wrong_nonce }),
            StatusCode::FORBIDDEN,
            "challenge_unsolved",
        ),
    ] {
        let reply = post(body).await;
        assert_eq!((reply.status, reply.error().as_str()), (status, code));
    }
    // A pairing challenge doesn't pay for a group.
    let (pairing, pairing_nonce) = t.solved("pairing").await;
    let reply = post(json!({ "group": group, "token": made.token, "challenge": pairing, "nonce": pairing_nonce })).await;
    assert_eq!(reply.error(), "challenge_invalid");
    // Too late.
    t.advance(600);
    let reply = post(
        json!({ "group": group, "token": made.token, "challenge": challenge, "nonce": nonce }),
    )
    .await;
    assert_eq!(reply.error(), "challenge_expired");
    assert_eq!(reply.counted(Metric::PowFailures), 1);
    let get = t.call(Method::GET, "/v1/groups", &[], b"").await;
    assert_eq!(get.status, StatusCode::METHOD_NOT_ALLOWED);
}

/// SHA-256 of a token, base64url: how a client names it.
fn hash_of(token: &str) -> String {
    let token = Token::parse(token).unwrap();
    crate::ids::b64(&token.hash())
}

#[tokio::test]
async fn a_group_made_again_lets_its_devices_in_and_is_another_incarnation() {
    let t = Test::new().await;
    let made = t.create().await;
    let head = t.group_call(&made, Method::GET, "/head", b"").await;
    let first = head.json()["incarnation"].as_str().unwrap().to_owned();
    assert_eq!(crate::ids::unb64::<16>(&first).map(|_| ()), Some(()));
    // The store loses it; a device makes it again with the other devices' token hashes.
    t.group_call(&made, Method::DELETE, "", b"").await;
    let (phone, recovery) = (Token::random().to_string(), Token::random().to_string());
    let (challenge, nonce) = t.solved("group").await;
    let body = json!({
        "group": made.id, "token": made.token, "challenge": challenge, "nonce": nonce,
        "tokens": [hash_of(&phone), hash_of(&recovery), hash_of(&made.token)],
    });
    let reply = t
        .call(Method::POST, "/v1/groups", &[], body.to_string().as_bytes())
        .await;
    assert_eq!(reply.status, StatusCode::CREATED, "{}", reply.error());
    let again = reply.json()["incarnation"].as_str().unwrap().to_owned();
    assert_ne!(again, first);
    for token in [&made.token, &phone, &recovery] {
        let device = Made {
            id: made.id.clone(),
            token: token.clone(),
        };
        let head = t.group_call(&device, Method::GET, "/head", b"").await;
        assert_eq!(head.status, StatusCode::OK);
        assert_eq!(head.json()["incarnation"], json!(again));
    }
    let group = t.group(&made).await.unwrap();
    assert_eq!(group.tokens.len(), 3);
    // Let in with the group, not by its maker: removing the maker leaves them.
    assert!(group.minted.is_empty());
}

#[tokio::test]
async fn a_group_is_made_with_at_most_its_limit_of_tokens() {
    let t = Test::new().await;
    let post = |tokens: Value| {
        let t = &t;
        async move {
            let (challenge, nonce) = t.solved("group").await;
            let body = json!({
                "group": GroupId::random().to_string(), "token": Token::random().to_string(),
                "challenge": challenge, "nonce": nonce, "tokens": tokens,
            });
            t.call(Method::POST, "/v1/groups", &[], body.to_string().as_bytes())
                .await
        }
    };
    let max = test_limits().group_tokens;
    let hashes = |n: usize| {
        json!(
            (0..n)
                .map(|_| hash_of(&Token::random().to_string()))
                .collect::<Vec<_>>()
        )
    };
    assert_eq!(post(hashes(max - 1)).await.status, StatusCode::CREATED);
    let too_many = post(hashes(max)).await;
    assert_eq!(
        (too_many.status, too_many.error().as_str()),
        (StatusCode::CONFLICT, "too_many_tokens")
    );
    let bad = post(json!(["not a hash"])).await;
    assert_eq!(
        (bad.status, bad.error().as_str()),
        (StatusCode::BAD_REQUEST, "bad_token")
    );
}

#[tokio::test]
async fn authentication() {
    let t = Test::new().await;
    let made = t.create().await;
    let head = format!("/v1/groups/{}/head", made.id);
    let reply = t.call(Method::GET, &head, &[], b"").await;
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (StatusCode::UNAUTHORIZED, "token_required")
    );
    let reply = t
        .call(Method::GET, &head, &[("x-sync-token", "short")], b"")
        .await;
    assert_eq!(reply.status, StatusCode::UNAUTHORIZED);
    let other = Token::random().to_string();
    let reply = t
        .call(Method::GET, &head, &[("x-sync-token", &other)], b"")
        .await;
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (StatusCode::FORBIDDEN, "wrong_token")
    );
    let nobody = format!("/v1/groups/{}/head", GroupId::random());
    let reply = t
        .call(Method::GET, &nobody, &[("x-sync-token", &made.token)], b"")
        .await;
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (StatusCode::NOT_FOUND, "no_group")
    );
    let reply = t.call(Method::GET, "/v1/groups/nope/head", &[], b"").await;
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (StatusCode::BAD_REQUEST, "bad_group")
    );
    // Unknown paths and methods are refused before the token is needed.
    let reply = t
        .call(
            Method::GET,
            &format!("/v1/groups/{}/what", made.id),
            &[],
            b"",
        )
        .await;
    assert_eq!(reply.status, StatusCode::NOT_FOUND);
    for (method, rest) in [
        (Method::POST, "/head"),
        (Method::GET, ""),
        (Method::POST, "/files"),
        (Method::GET, "/tokens"),
        (Method::PUT, "/tokens/a"),
        (Method::GET, "/tokens/keep"),
        (Method::POST, "/files/a"),
        (Method::GET, "/files/a/commit"),
    ] {
        let path = format!("/v1/groups/{}{rest}", made.id);
        let reply = t.call(method, &path, &[], b"").await;
        assert_eq!(reply.status, StatusCode::METHOD_NOT_ALLOWED, "{path}");
    }
    let reply = t.group_call(&made, Method::GET, "/files/a.b", b"").await;
    assert_eq!(reply.error(), "bad_file");
    for path in ["/", "/v2/challenge", "/v1/nothing", "/v1/pairing/a/b"] {
        let reply = t.call(Method::GET, path, &[], b"").await;
        assert_eq!(reply.status, StatusCode::NOT_FOUND, "{path}");
    }
}

#[tokio::test]
async fn head_and_keeping_a_group_alive() {
    let t = Test::new().await;
    let made = t.create().await;
    let reply = t.group_call(&made, Method::GET, "/head", b"").await;
    assert_eq!(reply.status, StatusCode::OK);
    let incarnation = t.group(&made).await.unwrap().incarnation.unwrap();
    assert_eq!(
        reply.json(),
        json!({ "cursor": 0, "bytes": 0, "max_bytes": 1_000,
                "incarnation": crate::ids::b64(&incarnation) })
    );
    assert_eq!(reply.counted(Metric::Checks), 1);
    // A device connecting moves the deletion date.
    t.advance(9 * 86_400);
    t.group_call(&made, Method::GET, "/head", b"").await;
    assert_eq!(t.group(&made).await.unwrap().expires, START + 19 * 86_400);
    // Nobody for the retention period: gone.
    t.advance(10 * 86_400);
    let reply = t.group_call(&made, Method::GET, "/head", b"").await;
    assert_eq!(reply.error(), "no_group");
}

#[tokio::test]
async fn files() {
    let t = Test::new().await;
    let made = t.create().await;
    let reply = t.put(&made, "one", b"first body").await;
    assert_eq!(reply.status, StatusCode::CREATED);
    assert_eq!(reply.json(), json!({ "cursor": 1 }));
    assert_eq!(reply.counted(Metric::Uploads), 1);
    assert_eq!(reply.counted(Metric::UploadBytes), 10);
    t.put(&made, "two", b"second").await;
    t.put(&made, "three", b"third").await;
    t.put(&made, "four", b"4").await;

    let head = t.group_call(&made, Method::GET, "/head", b"").await;
    assert_eq!(head.json()["cursor"], 4);
    assert_eq!(head.json()["bytes"], 22);

    let list = t.group_call(&made, Method::GET, "/files", b"").await;
    assert_eq!(list.counted(Metric::FileLists), 1);
    assert_eq!(list.json()["more"], true);
    let names: Vec<_> = list.json()["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            (
                f["name"].as_str().unwrap().to_owned(),
                f["cursor"].as_u64().unwrap(),
                f["size"].as_u64().unwrap(),
            )
        })
        .collect();
    assert_eq!(
        names,
        [
            ("one".into(), 1, 10),
            ("two".into(), 2, 6),
            ("three".into(), 3, 5)
        ]
    );
    let rest = t
        .group_call(&made, Method::GET, "/files?after=3", b"")
        .await;
    assert_eq!(rest.json()["files"].as_array().unwrap().len(), 1);
    assert_eq!(rest.json()["more"], false);
    let limited = t
        .group_call(&made, Method::GET, "/files?limit=1&after=1", b"")
        .await;
    assert_eq!(limited.json()["files"][0]["name"], "two");
    assert_eq!(limited.json()["more"], true);
    // A limit beyond the store's is the store's, and 0 is 1.
    let big = t
        .group_call(&made, Method::GET, "/files?limit=50", b"")
        .await;
    assert_eq!(big.json()["files"].as_array().unwrap().len(), 3);
    let zero = t
        .group_call(&made, Method::GET, "/files?limit=0", b"")
        .await;
    assert_eq!(zero.json()["files"].as_array().unwrap().len(), 1);
    for query in ["?after=x", "?after", "?limit=-1"] {
        let bad = t
            .group_call(&made, Method::GET, &format!("/files{query}"), b"")
            .await;
        assert_eq!(bad.status, StatusCode::BAD_REQUEST, "{query}");
    }

    let get = t.group_call(&made, Method::GET, "/files/two", b"").await;
    assert_eq!(get.status, StatusCode::OK);
    assert_eq!(get.body, Bytes::from_static(b"second"));
    assert_eq!(get.headers["content-type"], "application/octet-stream");
    assert_eq!(get.counted(Metric::Downloads), 1);
    assert_eq!(get.counted(Metric::DownloadBytes), 6);
    let missing = t.group_call(&made, Method::GET, "/files/nine", b"").await;
    assert_eq!(
        (missing.status, missing.error().as_str()),
        (StatusCode::NOT_FOUND, "no_file")
    );

    let delete = t.group_call(&made, Method::DELETE, "/files/two", b"").await;
    assert_eq!(delete.status, StatusCode::NO_CONTENT);
    assert_eq!(delete.counted(Metric::FilesDeleted), 1);
    let again = t.group_call(&made, Method::DELETE, "/files/two", b"").await;
    assert_eq!(again.status, StatusCode::NO_CONTENT);
    assert_eq!(again.counted(Metric::FilesDeleted), 0);
    assert_eq!(
        t.group_call(&made, Method::GET, "/files/two", b"")
            .await
            .status,
        StatusCode::NOT_FOUND
    );
    let head = t.group_call(&made, Method::GET, "/head", b"").await;
    assert_eq!(
        (
            head.json()["cursor"].as_u64(),
            head.json()["bytes"].as_u64()
        ),
        (Some(4), Some(16))
    );
}

#[tokio::test]
async fn retried_and_clashing_uploads() {
    let t = Test::new().await;
    let made = t.create().await;
    t.put(&made, "one", b"body").await;
    // The same upload again (its response was lost): the same answer, nothing added.
    let retry = t.put(&made, "one", b"body").await;
    assert_eq!(
        (retry.status, retry.json()),
        (StatusCode::OK, json!({ "cursor": 1 }))
    );
    assert_eq!(retry.counted(Metric::Uploads), 0);
    let clash = t.put(&made, "one", b"other body").await;
    assert_eq!(
        (clash.status, clash.error().as_str()),
        (StatusCode::CONFLICT, "file_exists")
    );
    // The name's file and where it is: an earlier send of this same file, names being random.
    assert_eq!(clash.json()["cursor"], 1);
    assert_eq!(t.group(&made).await.unwrap().bytes, 4);
}

#[tokio::test]
async fn upload_limits() {
    let t = Test::new().await;
    let made = t.create().await;
    let too_big = t.put(&made, "big", &[0; 101]).await;
    assert_eq!(
        (too_big.status, too_big.error().as_str()),
        (StatusCode::PAYLOAD_TOO_LARGE, "too_large")
    );
    assert_eq!(too_big.counted(Metric::Refused(Limit::TooLarge)), 1);

    for i in 0..5 {
        assert_eq!(
            t.put(&made, &format!("f{i}"), &[1; 10]).await.status,
            StatusCode::CREATED
        );
    }
    let sixth = t.put(&made, "f5", b"x").await;
    assert_eq!(
        (sixth.status, sixth.error().as_str()),
        (StatusCode::TOO_MANY_REQUESTS, "too_many_uploads")
    );
    let wait: u64 = sixth.headers["retry-after"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(wait, (START / 3600 + 1) * 3600 - START);
    assert_eq!(sixth.counted(Metric::Refused(Limit::TooManyUploads)), 1);
    t.advance(wait);
    assert_eq!(t.put(&made, "f5", b"x").await.status, StatusCode::CREATED);
    assert_eq!(t.group(&made).await.unwrap().uploads_hour, 1);

    // 51 bytes stored; fill up to 1,000.
    t.advance(3600);
    for i in 0..4 {
        t.put(&made, &format!("g{i}"), &[2; 100]).await;
    }
    t.advance(3600);
    for i in 0..5 {
        t.put(&made, &format!("h{i}"), &[3; 100]).await;
    }
    assert_eq!(t.group(&made).await.unwrap().bytes, 951);
    t.advance(3600);
    let full = t.put(&made, "last", &[4; 50]).await;
    assert_eq!(
        (full.status, full.error().as_str()),
        (StatusCode::INSUFFICIENT_STORAGE, "group_full")
    );
    assert_eq!(full.counted(Metric::Refused(Limit::GroupFull)), 1);
    assert_eq!(
        t.put(&made, "last", &[4; 49]).await.status,
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn download_limit() {
    let t = Test::new().await;
    let made = t.create().await;
    t.put(&made, "f", &[0; 100]).await;
    for _ in 0..20 {
        assert_eq!(
            t.group_call(&made, Method::GET, "/files/f", b"")
                .await
                .status,
            StatusCode::OK
        );
    }
    let over = t.group_call(&made, Method::GET, "/files/f", b"").await;
    assert_eq!(
        (over.status, over.error().as_str()),
        (StatusCode::TOO_MANY_REQUESTS, "download_limit")
    );
    assert_eq!(over.counted(Metric::Refused(Limit::DownloadLimit)), 1);
    let wait: u64 = over.headers["retry-after"]
        .to_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(wait, (START / 86_400 + 1) * 86_400 - START);
    t.advance(wait);
    assert_eq!(
        t.group_call(&made, Method::GET, "/files/f", b"")
            .await
            .status,
        StatusCode::OK
    );
}

#[tokio::test]
async fn large_uploads_through_the_stores_own_address() {
    let t = Test::new().await;
    let made = t.create().await;
    let body = vec![9u8; 500];
    let reply = t
        .group_call(
            &made,
            Method::POST,
            "/files/big/upload",
            json!({ "size": 500 }).to_string().as_bytes(),
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    let value = reply.json();
    let url = value["url"].as_str().unwrap();
    assert!(url.starts_with("v1/uploads/"), "{url}");
    assert_eq!(value["headers"], json!({}));
    assert_eq!(value["expires"], START + 300);
    let upload = value["upload"].as_str().unwrap().to_owned();

    // Nothing to commit yet.
    let commit = json!({ "upload": upload }).to_string();
    let early = t
        .group_call(&made, Method::POST, "/files/big/commit", commit.as_bytes())
        .await;
    assert_eq!(
        (early.status, early.error().as_str()),
        (StatusCode::NOT_FOUND, "no_upload")
    );

    let path = format!("/{url}");
    let wrong = t.call(Method::PUT, &path, &[], &body[..499]).await;
    assert_eq!(
        (wrong.status, wrong.error().as_str()),
        (StatusCode::BAD_REQUEST, "wrong_size")
    );
    let sent = t.call(Method::PUT, &path, &[], &body).await;
    assert_eq!(sent.status, StatusCode::NO_CONTENT);
    assert_eq!(
        t.call(Method::GET, &path, &[], b"").await.status,
        StatusCode::METHOD_NOT_ALLOWED
    );

    let done = t
        .group_call(&made, Method::POST, "/files/big/commit", commit.as_bytes())
        .await;
    assert_eq!(
        (done.status, done.json()),
        (StatusCode::CREATED, json!({ "cursor": 1 }))
    );
    assert_eq!(done.counted(Metric::UploadBytes), 500);
    // A retried commit answers the same.
    let retry = t
        .group_call(&made, Method::POST, "/files/big/commit", commit.as_bytes())
        .await;
    assert_eq!(
        (retry.status, retry.json()),
        (StatusCode::OK, json!({ "cursor": 1 }))
    );
    let other = json!({ "upload": BlobKey::random().to_string() }).to_string();
    let clash = t
        .group_call(&made, Method::POST, "/files/big/commit", other.as_bytes())
        .await;
    assert_eq!(clash.error(), "file_exists");
    assert_eq!(clash.json()["cursor"], 1);
    let get = t.group_call(&made, Method::GET, "/files/big", b"").await;
    assert_eq!(get.body.len(), 500);

    let exists = t
        .group_call(
            &made,
            Method::POST,
            "/files/big/upload",
            json!({ "size": 5 }).to_string().as_bytes(),
        )
        .await;
    assert_eq!(exists.error(), "file_exists");
    assert_eq!(exists.json()["cursor"], 1);
    let huge = t
        .group_call(
            &made,
            Method::POST,
            "/files/huge/upload",
            json!({ "size": 1_001 }).to_string().as_bytes(),
        )
        .await;
    assert_eq!(huge.error(), "too_large");
    let full = t
        .group_call(
            &made,
            Method::POST,
            "/files/full/upload",
            json!({ "size": 501 }).to_string().as_bytes(),
        )
        .await;
    assert_eq!(full.error(), "group_full");
    let bad = t
        .group_call(&made, Method::POST, "/files/x/upload", b"{}")
        .await;
    assert_eq!(bad.error(), "bad_request");
    let bad = t
        .group_call(&made, Method::POST, "/files/x/commit", br#"{"upload":"x"}"#)
        .await;
    assert_eq!(bad.error(), "bad_upload");

    // Addresses expire, and only this store's signature counts.
    let reply = t
        .group_call(
            &made,
            Method::POST,
            "/files/late/upload",
            json!({ "size": 3 }).to_string().as_bytes(),
        )
        .await;
    let late = format!("/{}", reply.json()["url"].as_str().unwrap());
    t.advance(300);
    let expired = t.call(Method::PUT, &late, &[], b"abc").await;
    assert_eq!(
        (expired.status, expired.error().as_str()),
        (StatusCode::FORBIDDEN, "bad_upload_address")
    );
    assert_eq!(
        t.call(Method::PUT, "/v1/uploads/forged", &[], b"abc")
            .await
            .status,
        StatusCode::FORBIDDEN
    );
}

#[tokio::test]
async fn a_large_upload_that_no_longer_fits_is_dropped() {
    let t = Test::new().await;
    let made = t.create().await;
    let address = |size: u64| {
        let made = &made;
        let t = &t;
        async move {
            let reply = t
                .group_call(
                    made,
                    Method::POST,
                    "/files/a/upload",
                    json!({ "size": size }).to_string().as_bytes(),
                )
                .await;
            reply.json()
        }
    };
    let first = address(600).await;
    t.call(
        Method::PUT,
        &format!("/{}", first["url"].as_str().unwrap()),
        &[],
        &[0; 600],
    )
    .await;
    // Meanwhile another device filled the group.
    for i in 0..5 {
        t.put(&made, &format!("f{i}"), &[1; 100]).await;
    }
    t.advance(3600);
    let commit = json!({ "upload": first["upload"] }).to_string();
    let reply = t
        .group_call(&made, Method::POST, "/files/a/commit", commit.as_bytes())
        .await;
    assert_eq!(reply.error(), "group_full");
    // The body is gone.
    let key = BlobKey::parse(first["upload"].as_str().unwrap()).unwrap();
    let id = GroupId::parse(&made.id).unwrap();
    assert_eq!(t.storage().read_blob(&id, &key).await.unwrap(), None);
    assert_eq!(t.storage().promote_pending(&id, &key).await.unwrap(), None);
}

#[tokio::test]
async fn presigned_addresses() {
    let t = Test::new().await;
    t.storage().addresses.store(true, Ordering::SeqCst);
    t.storage().inline.store(10, Ordering::SeqCst);
    let made = t.create().await;
    let reply = t
        .group_call(
            &made,
            Method::POST,
            "/files/big/upload",
            json!({ "size": 50 }).to_string().as_bytes(),
        )
        .await;
    let value = reply.json();
    assert!(
        value["url"]
            .as_str()
            .unwrap()
            .starts_with("https://blobs.example/")
    );
    assert_eq!(value["headers"], json!({ "content-length": "50" }));

    t.put(&made, "small", b"0123456789").await;
    t.put(&made, "large", b"0123456789!").await;
    let small = t.group_call(&made, Method::GET, "/files/small", b"").await;
    assert_eq!((small.status, small.body.len()), (StatusCode::OK, 10));
    let large = t.group_call(&made, Method::GET, "/files/large", b"").await;
    assert_eq!(large.status, StatusCode::TEMPORARY_REDIRECT);
    let location = large.headers["location"].to_str().unwrap();
    assert!(location.starts_with("https://blobs.example/"), "{location}");
    assert!(location.ends_with("?expires=300"), "{location}");
    assert_eq!(large.counted(Metric::DownloadBytes), 11);

    t.storage().bad_address.store(true, Ordering::SeqCst);
    let broken = t.group_call(&made, Method::GET, "/files/large", b"").await;
    assert_eq!(broken.status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn racing_commits_are_retried() {
    let t = Test::new().await;
    let made = t.create().await;
    t.storage().races.store(2, Ordering::SeqCst);
    let reply = t.put(&made, "a", b"body").await;
    assert_eq!(
        (reply.status, reply.json()),
        (StatusCode::CREATED, json!({ "cursor": 1 }))
    );
    // Always beaten: the store gives up, and drops the body.
    t.storage().races.store(100, Ordering::SeqCst);
    let reply = t.put(&made, "b", b"body").await;
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, "busy")
    );
    assert_eq!(
        t.storage()
            .list_files(&GroupId::parse(&made.id).unwrap(), 0, 10)
            .await
            .unwrap()
            .len(),
        1
    );
    // Beaten by a device that deleted the group.
    t.storage().races.store(1, Ordering::SeqCst);
    t.storage().race_delete.store(true, Ordering::SeqCst);
    let reply = t.put(&made, "c", b"body").await;
    assert_eq!(reply.error(), "no_group");
}

#[tokio::test]
async fn race_then_full() {
    let t = Test::new().await;
    let made = t.create().await;
    // Another device's upload lands between our check and our commit and fills the group:
    // the store reads the group again and refuses.
    t.storage().races.store(1, Ordering::SeqCst);
    t.storage().race_fill.store(950, Ordering::SeqCst);
    let reply = t.put(&made, "mine", &[1; 60]).await;
    assert_eq!(reply.error(), "group_full");
    let id = GroupId::parse(&made.id).unwrap();
    let files = t.storage().list_files(&id, 0, 10).await.unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(files[0].name.as_str(), "other");
}

/// The hash of a token as `DELETE …/tokens/{hash}` takes it.
fn token_hash(token: &str) -> String {
    crate::ids::b64(&Token::parse(token).unwrap().hash())
}

#[tokio::test]
async fn each_device_has_its_own_token() {
    let t = Test::new().await;
    let laptop = t.create().await;
    let phone = Made {
        id: laptop.id.clone(),
        token: Token::random().to_string(),
    };
    let body = json!({ "token": phone.token }).to_string();
    let added = t
        .group_call(&laptop, Method::POST, "/tokens", body.as_bytes())
        .await;
    assert_eq!(added.status, StatusCode::CREATED);
    let again = t
        .group_call(&phone, Method::POST, "/tokens", body.as_bytes())
        .await;
    assert_eq!(again.status, StatusCode::OK);
    for device in [&laptop, &phone] {
        let head = t.group_call(device, Method::GET, "/head", b"").await;
        assert_eq!(head.status, StatusCode::OK);
    }

    // The laptop removes the phone: only the phone is refused.
    let path = format!("/tokens/{}", token_hash(&phone.token));
    let removed = t.group_call(&laptop, Method::DELETE, &path, b"").await;
    assert_eq!(removed.status, StatusCode::NO_CONTENT);
    let refused = t.group_call(&phone, Method::GET, "/head", b"").await;
    assert_eq!(refused.error(), "wrong_token");
    let head = t.group_call(&laptop, Method::GET, "/head", b"").await;
    assert_eq!(head.status, StatusCode::OK);
    // Removing it again changes nothing.
    let again = t.group_call(&laptop, Method::DELETE, &path, b"").await;
    assert_eq!(again.status, StatusCode::NO_CONTENT);

    let bad = t
        .group_call(&laptop, Method::POST, "/tokens", br#"{"token":"x"}"#)
        .await;
    assert_eq!(bad.error(), "bad_token");
    let bad = t
        .group_call(&laptop, Method::POST, "/tokens", b"not json")
        .await;
    assert_eq!(bad.error(), "bad_request");
    let bad = t
        .group_call(&laptop, Method::DELETE, "/tokens/short", b"")
        .await;
    assert_eq!(bad.error(), "bad_token");
}

impl Test {
    /// `by` lets in a new device's token.
    async fn let_in(&self, by: &Made) -> Made {
        let made = Made {
            id: by.id.clone(),
            token: Token::random().to_string(),
        };
        let body = json!({ "token": made.token }).to_string();
        let reply = self
            .group_call(by, Method::POST, "/tokens", body.as_bytes())
            .await;
        assert_eq!(reply.status, StatusCode::CREATED);
        made
    }

    /// `by` keeps only its own token and `tokens`.
    async fn keep(&self, by: &Made, tokens: &[&Made]) -> Reply {
        let hashes: Vec<String> = tokens.iter().map(|m| token_hash(&m.token)).collect();
        let body = json!({ "tokens": hashes }).to_string();
        self.group_call(by, Method::POST, "/tokens/keep", body.as_bytes())
            .await
    }

    async fn reaches(&self, device: &Made) -> bool {
        let head = self.group_call(device, Method::GET, "/head", b"").await;
        head.status == StatusCode::OK
    }
}

#[tokio::test]
async fn keeping_tokens_takes_off_a_removed_devices_and_every_one_it_let_in() {
    let t = Test::new().await;
    let grace = Limits::default().token_grace_seconds;
    let laptop = t.create().await;
    let phone = t.let_in(&laptop).await;
    let stolen = t.let_in(&laptop).await;
    t.advance(2 * 86_400);
    // The stolen device lets in tokens no device record names, and they let in more.
    let hidden = t.let_in(&stolen).await;
    let deeper = t.let_in(&hidden).await;
    // Meanwhile the laptop lets in a device whose record isn't on the route yet.
    t.advance(60);
    let joining = t.let_in(&laptop).await;

    // The laptop removed the stolen device: it keeps itself and the phone.
    let reply = t.keep(&laptop, &[&phone]).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.json(), json!({ "removed": 3, "again_after": grace }));
    for (device, reaches) in [
        (&laptop, true),
        (&phone, true),
        (&joining, true),
        (&stolen, false),
        (&hidden, false),
        (&deeper, false),
    ] {
        assert_eq!(t.reaches(device).await, reaches);
    }

    // Kept for being new only for a while: unnamed after it, the joining device's token goes.
    t.advance(grace - 1);
    let reply = t.keep(&laptop, &[&phone]).await;
    assert_eq!(reply.json(), json!({ "removed": 0, "again_after": 1 }));
    t.advance(1);
    let reply = t.keep(&laptop, &[&phone]).await;
    assert_eq!(reply.json(), json!({ "removed": 1 }));
    assert!(!t.reaches(&joining).await);
    // Named, a token stays however old; the caller's own always does.
    let reply = t.keep(&phone, &[]).await;
    assert_eq!(reply.json(), json!({ "removed": 1 }));
    assert!(t.reaches(&phone).await);
    assert!(!t.reaches(&laptop).await);
}

#[tokio::test]
async fn a_token_let_in_before_the_store_knew_by_which_stays_only_named() {
    let t = Test::new().await;
    let laptop = t.create().await;
    let old = Made {
        id: laptop.id.clone(),
        token: Token::random().to_string(),
    };
    let id = GroupId::parse(&laptop.id).unwrap();
    let hash = Token::parse(&old.token).unwrap().hash();
    let group = t.group(&laptop).await.unwrap();
    let mut tokens = group.tokens.clone();
    tokens.push(hash);
    tokens.sort();
    // As a store from before `Minted` added it: no record of which let it in.
    t.storage()
        .replace_tokens(&id, &group.tokens, &tokens, t.now())
        .await
        .unwrap();
    assert!(t.reaches(&old).await);
    let reply = t.keep(&laptop, &[&old]).await;
    assert_eq!(reply.json(), json!({ "removed": 0 }));
    let reply = t.keep(&laptop, &[]).await;
    assert_eq!(reply.json(), json!({ "removed": 1 }));
    assert!(!t.reaches(&old).await);
}

#[tokio::test]
async fn keeping_tokens_decides_again_when_another_token_came_meanwhile() {
    let t = Test::new().await;
    let laptop = t.create().await;
    let stolen = t.let_in(&laptop).await;
    t.advance(2 * 86_400);
    t.storage().token_races.store(1, Ordering::SeqCst);
    let reply = t.keep(&laptop, &[]).await;
    assert_eq!(reply.status, StatusCode::OK);
    assert!(!t.reaches(&stolen).await);
    assert!(t.reaches(&laptop).await);
    // Another token every time: the store gives up for now.
    let other = t.let_in(&laptop).await;
    t.advance(2 * 86_400);
    t.storage().token_races.store(9, Ordering::SeqCst);
    let reply = t.keep(&laptop, &[]).await;
    assert_eq!(reply.error(), "busy");
    assert!(t.reaches(&other).await);
}

#[tokio::test]
async fn keeping_tokens_refuses_what_isnt_a_list_of_hashes() {
    let t = Test::new().await;
    let laptop = t.create().await;
    for (body, error) in [
        (json!({ "tokens": ["short"] }).to_string(), "bad_token"),
        (json!({ "tokens": "x" }).to_string(), "bad_request"),
        ("not json".to_string(), "bad_request"),
        (
            json!({ "tokens": vec![token_hash(&laptop.token); 65] }).to_string(),
            "bad_request",
        ),
    ] {
        let reply = t
            .group_call(&laptop, Method::POST, "/tokens/keep", body.as_bytes())
            .await;
        assert_eq!(reply.error(), error, "{body}");
    }
    assert!(t.reaches(&laptop).await);
}

#[tokio::test]
async fn a_group_has_a_limited_number_of_tokens() {
    let t = Test::new().await;
    let made = t.create().await;
    for _ in 1..Limits::default().group_tokens {
        let body = json!({ "token": Token::random().to_string() }).to_string();
        let reply = t
            .group_call(&made, Method::POST, "/tokens", body.as_bytes())
            .await;
        assert_eq!(reply.status, StatusCode::CREATED);
    }
    let body = json!({ "token": Token::random().to_string() }).to_string();
    let full = t
        .group_call(&made, Method::POST, "/tokens", body.as_bytes())
        .await;
    assert_eq!(
        (full.status, full.error().as_str()),
        (StatusCode::CONFLICT, "too_many_tokens")
    );
}

#[tokio::test]
async fn removing_the_last_token_deletes_the_group() {
    let t = Test::new().await;
    let made = t.create().await;
    t.put(&made, "f", b"body").await;
    let path = format!("/tokens/{}", token_hash(&made.token));
    let reply = t.group_call(&made, Method::DELETE, &path, b"").await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert!(t.group(&made).await.is_none());
    let gone = t.group_call(&made, Method::GET, "/head", b"").await;
    assert_eq!(gone.error(), "no_group");
}

#[tokio::test]
async fn deleting_a_group() {
    let t = Test::new().await;
    let made = t.create().await;
    t.put(&made, "f", b"body").await;
    let reply = t.group_call(&made, Method::DELETE, "", b"").await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert_eq!(reply.counted(Metric::GroupsDeleted), 1);
    assert_eq!(
        t.group_call(&made, Method::GET, "/head", b"").await.error(),
        "no_group"
    );
}

#[tokio::test]
async fn pairing_slots() {
    let t = Test::new().await;
    let slot = SlotId::random();
    let path = format!("/v1/pairing/{slot}");
    let none = t.call(Method::GET, &path, &[], b"").await;
    assert_eq!(
        (none.status, none.error().as_str()),
        (StatusCode::NOT_FOUND, "no_slot")
    );
    let unpaid = t.call(Method::PUT, &path, &[], b"hello").await;
    assert_eq!(
        (unpaid.status, unpaid.error().as_str()),
        (StatusCode::FORBIDDEN, "challenge_required")
    );
    let (challenge, nonce) = t.solved("pairing").await;
    let nonce = nonce.to_string();
    let headers = [
        ("x-sync-challenge", challenge.as_str()),
        ("x-sync-nonce", nonce.as_str()),
    ];
    let created = t.call(Method::PUT, &path, &headers, b"hello").await;
    assert_eq!(created.status, StatusCode::CREATED);
    assert_eq!(created.counted(Metric::PairingSlots), 1);
    let read = t.call(Method::GET, &path, &[], b"").await;
    assert_eq!(
        (read.status, read.body.clone()),
        (StatusCode::OK, Bytes::from_static(b"hello"))
    );
    // The other device answers in the same slot, with no puzzle.
    let reply = t.call(Method::PUT, &path, &[], b"keys").await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    assert_eq!(
        t.call(Method::GET, &path, &[], b"").await.body,
        Bytes::from_static(b"keys")
    );
    // A device paying for a new slot never replaces a live one's message: another pairing's
    // digits are in it, and that device picks others.
    let (taken, taken_nonce) = t.solved("pairing").await;
    let taken_nonce = taken_nonce.to_string();
    let reply = t
        .call(
            Method::PUT,
            &path,
            &[("x-sync-challenge", &taken), ("x-sync-nonce", &taken_nonce)],
            b"mine",
        )
        .await;
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (StatusCode::CONFLICT, "slot_taken")
    );
    assert_eq!(reply.counted(Metric::PairingSlots), 0);
    assert_eq!(
        t.call(Method::GET, &path, &[], b"").await.body,
        Bytes::from_static(b"keys")
    );
    let big = t.call(Method::PUT, &path, &[], &[0; 51]).await;
    assert_eq!(big.error(), "too_large");
    assert_eq!(big.counted(Metric::Refused(Limit::TooLarge)), 1);
    assert_eq!(
        t.call(Method::DELETE, &path, &[], b"").await.status,
        StatusCode::NO_CONTENT
    );
    assert_eq!(
        t.call(Method::GET, &path, &[], b"").await.status,
        StatusCode::NOT_FOUND
    );

    // A spent challenge doesn't pay twice.
    let other = format!("/v1/pairing/{}", SlotId::random());
    let reply = t.call(Method::PUT, &other, &headers, b"x").await;
    assert_eq!(reply.error(), "challenge_spent");
    // A group challenge doesn't pay for a slot.
    let (group_challenge, group_nonce) = t.solved("group").await;
    let group_nonce = group_nonce.to_string();
    let reply = t
        .call(
            Method::PUT,
            &other,
            &[
                ("x-sync-challenge", &group_challenge),
                ("x-sync-nonce", &group_nonce),
            ],
            b"x",
        )
        .await;
    assert_eq!(reply.error(), "challenge_invalid");
    let reply = t
        .call(
            Method::PUT,
            &other,
            &[
                ("x-sync-challenge", &group_challenge),
                ("x-sync-nonce", "x"),
            ],
            b"x",
        )
        .await;
    assert_eq!(reply.error(), "challenge_required");

    // Slots stop working 10 minutes after they were made.
    let (challenge, nonce) = t.solved("pairing").await;
    let nonce = nonce.to_string();
    t.call(
        Method::PUT,
        &other,
        &[("x-sync-challenge", &challenge), ("x-sync-nonce", &nonce)],
        b"x",
    )
    .await;
    t.advance(599);
    assert_eq!(
        t.call(Method::GET, &other, &[], b"").await.status,
        StatusCode::OK
    );
    t.advance(1);
    assert_eq!(
        t.call(Method::GET, &other, &[], b"").await.status,
        StatusCode::NOT_FOUND
    );
    let reply = t.call(Method::PUT, &other, &[], b"late").await;
    assert_eq!(reply.error(), "challenge_required");

    assert_eq!(
        t.call(Method::GET, "/v1/pairing/short", &[], b"")
            .await
            .error(),
        "bad_slot"
    );
    assert_eq!(
        t.call(Method::POST, &path, &[], b"").await.status,
        StatusCode::METHOD_NOT_ALLOWED
    );
}

/// Makes a new pairing slot with a solved challenge, as `client` if given.
async fn make_slot(t: &Test, client: Option<&str>, path: &str) -> Reply {
    let (challenge, nonce) = t.solved("pairing").await;
    let nonce = nonce.to_string();
    let headers = [
        ("x-sync-challenge", challenge.as_str()),
        ("x-sync-nonce", nonce.as_str()),
    ];
    t.call_from(client, Method::PUT, path, &headers, b"hello")
        .await
}

#[tokio::test]
async fn replacing_a_slots_message_doesnt_make_it_last_longer() {
    let t = Test::new().await;
    let path = format!("/v1/pairing/{}", SlotId::random());
    assert_eq!(make_slot(&t, None, &path).await.status, StatusCode::CREATED);
    // Replaced, free, just before it runs out: it still runs out 10 minutes after it was made.
    t.advance(599);
    let reply = t.call(Method::PUT, &path, &[], b"again").await;
    assert_eq!(reply.status, StatusCode::NO_CONTENT);
    t.advance(1);
    assert_eq!(
        t.call(Method::GET, &path, &[], b"").await.error(),
        "no_slot"
    );
    // Keeping its digits needs a new slot, paid for again.
    let reply = t.call(Method::PUT, &path, &[], b"again").await;
    assert_eq!(reply.error(), "challenge_required");
    assert_eq!(make_slot(&t, None, &path).await.status, StatusCode::CREATED);
}

#[tokio::test]
async fn pairing_slots_per_client_address() {
    let t = Test::with(Limits {
        pairing_slots_per_address: 2,
        pairing_address_seconds: 300,
        ..test_limits()
    })
    .await;
    let a = Some("203.0.113.7");
    let slot = || format!("/v1/pairing/{}", SlotId::random());
    let first = slot();
    assert_eq!(make_slot(&t, a, &first).await.status, StatusCode::CREATED);
    // Answering in a slot makes none: not counted.
    for _ in 0..3 {
        let reply = t.call_from(a, Method::PUT, &first, &[], b"keys").await;
        assert_eq!(reply.status, StatusCode::NO_CONTENT);
    }
    t.advance(100);
    assert_eq!(make_slot(&t, a, &slot()).await.status, StatusCode::CREATED);
    let refused_slot = slot();
    let refused = make_slot(&t, a, &refused_slot).await;
    assert_eq!(
        (refused.status, refused.error().as_str()),
        (StatusCode::TOO_MANY_REQUESTS, "rate_limited")
    );
    assert_eq!(refused.headers["retry-after"], "200");
    assert_eq!(refused.counted(Metric::PairingSlots), 0);
    assert_eq!(
        t.call(Method::GET, &refused_slot, &[], b"").await.error(),
        "no_slot"
    );
    // Other addresses, and requests that carry none (from a front end that names no client),
    // are not held back.
    assert_eq!(
        make_slot(&t, Some("203.0.113.8"), &slot()).await.status,
        StatusCode::CREATED
    );
    assert_eq!(
        make_slot(&t, None, &slot()).await.status,
        StatusCode::CREATED
    );
    // Once the window has passed, the address makes slots again.
    t.advance(200);
    assert_eq!(
        make_slot(&t, a, &refused_slot).await.status,
        StatusCode::CREATED
    );
}

#[tokio::test]
async fn pairing_slots_counted_by_a_shared_storage() {
    let t = Test::with(Limits {
        pairing_slots_per_address: 2,
        pairing_address_seconds: 300,
        ..test_limits()
    })
    .await;
    t.storage().shared_counts.store(true, Ordering::SeqCst);
    let a = Some("203.0.113.7");
    let slot = || format!("/v1/pairing/{}", SlotId::random());
    // Windows are fixed (START is a window's start), so they're the same in every process:
    // the address's window ends at START + 300, not 300 after its first slot.
    t.advance(250);
    assert_eq!(make_slot(&t, a, &slot()).await.status, StatusCode::CREATED);
    t.advance(10);
    assert_eq!(make_slot(&t, a, &slot()).await.status, StatusCode::CREATED);
    t.advance(10);
    let refused = make_slot(&t, a, &slot()).await;
    assert_eq!(
        (refused.status, refused.error().as_str()),
        (StatusCode::TOO_MANY_REQUESTS, "rate_limited")
    );
    assert_eq!(refused.headers["retry-after"], "30");
    // The same /64, and the address seen over IPv6, count as one.
    let b = Some("2001:db8:0:1::1");
    assert_eq!(make_slot(&t, b, &slot()).await.status, StatusCode::CREATED);
    assert_eq!(
        make_slot(&t, Some("2001:db8:0:1::2"), &slot()).await.status,
        StatusCode::CREATED
    );
    assert_eq!(
        make_slot(&t, Some("2001:db8:0:1:ffff::3"), &slot())
            .await
            .error(),
        "rate_limited"
    );
    assert_eq!(
        make_slot(&t, Some("::ffff:203.0.113.7"), &slot())
            .await
            .error(),
        "rate_limited"
    );
    // Addresses of the store's own network aren't counted at all.
    for _ in 0..3 {
        assert_eq!(
            make_slot(&t, Some("10.0.0.1"), &slot()).await.status,
            StatusCode::CREATED
        );
    }
    // Two addresses, one window: two keys, neither of which is the address itself.
    let keys: Vec<[u8; 16]> = t
        .storage()
        .address_counts
        .lock()
        .unwrap()
        .keys()
        .copied()
        .collect();
    assert_eq!(keys.len(), 2);
    let v4 = "203.0.113.7".parse::<std::net::Ipv4Addr>().unwrap();
    assert!(!keys.contains(&v4.to_ipv6_mapped().octets()));
    // The next window: the same address counts again, under a key of its own.
    t.advance(30);
    assert_eq!(make_slot(&t, a, &slot()).await.status, StatusCode::CREATED);
    assert_eq!(t.storage().address_counts.lock().unwrap().len(), 3);
}

#[tokio::test]
async fn a_shared_count_that_fails_makes_no_slot() {
    let t = Test::with(Limits {
        pairing_slots_per_address: 2,
        ..test_limits()
    })
    .await;
    t.storage().shared_counts.store(true, Ordering::SeqCst);
    let (challenge, nonce) = t.solved("pairing").await;
    let nonce = nonce.to_string();
    let path = format!("/v1/pairing/{}", SlotId::random());
    // The update, the challenge, then the count: the count fails.
    t.storage().fail_in.store(2, Ordering::SeqCst);
    let reply = t
        .call_from(
            Some("203.0.113.7"),
            Method::PUT,
            &path,
            &[
                ("x-sync-challenge", challenge.as_str()),
                ("x-sync-nonce", nonce.as_str()),
            ],
            b"hello",
        )
        .await;
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    t.storage().fail.store(false, Ordering::SeqCst);
    t.storage().fail_in.store(-1, Ordering::SeqCst);
    assert_eq!(
        t.call(Method::GET, &path, &[], b"").await.error(),
        "no_slot"
    );
}

#[tokio::test]
async fn a_slot_created_by_another_pairing_meanwhile() {
    let t = Test::new().await;
    let path = format!("/v1/pairing/{}", SlotId::random());
    // Two pairings pay for the same digits; the other one's slot appears just before this one's.
    t.storage().slot_race.store(true, Ordering::SeqCst);
    let (challenge, nonce) = t.solved("pairing").await;
    let nonce = nonce.to_string();
    let headers = [
        ("x-sync-challenge", challenge.as_str()),
        ("x-sync-nonce", nonce.as_str()),
    ];
    let reply = t.call(Method::PUT, &path, &headers, b"mine").await;
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (StatusCode::CONFLICT, "slot_taken")
    );
    assert_eq!(reply.counted(Metric::PairingSlots), 0);
    let read = t.call(Method::GET, &path, &[], b"").await;
    assert_eq!(read.body, Bytes::from_static(b"theirs"));
}

#[tokio::test]
async fn body_hashes() {
    let t = Test::new().await;
    let made = t.create().await;
    let path = format!("/v1/groups/{}/files/a", made.id);
    let hash = body_hash(b"body");
    let upper = hash.to_uppercase();
    for (value, ok) in [
        (hash.as_str(), true),
        (upper.as_str(), true),
        ("UNSIGNED-PAYLOAD", true),
        ("00", false),
    ] {
        let name = format!("/v1/groups/{}/files/f{}", made.id, value.len());
        let path = if ok { name } else { path.clone() };
        let reply = t
            .call(
                Method::PUT,
                &path,
                &[
                    ("x-sync-token", &made.token),
                    ("x-amz-content-sha256", value),
                ],
                b"body",
            )
            .await;
        if ok {
            assert!(reply.status.is_success(), "{value}: {}", reply.error());
        } else {
            assert_eq!(reply.error(), "body_hash");
        }
    }
}

#[tokio::test]
async fn storage_failures_are_503() {
    let t = Test::new().await;
    let made = t.create().await;
    t.storage().fail.store(true, Ordering::SeqCst);
    let reply = t.group_call(&made, Method::GET, "/head", b"").await;
    assert_eq!(
        (reply.status, reply.error().as_str()),
        (StatusCode::SERVICE_UNAVAILABLE, "storage_unavailable")
    );
    assert_eq!(reply.counted(Metric::StorageErrors), 1);
    let slot = format!("/v1/pairing/{}", SlotId::random());
    assert_eq!(
        t.call(Method::DELETE, &slot, &[], b"").await.status,
        StatusCode::SERVICE_UNAVAILABLE
    );
}

#[tokio::test]
async fn storage_failing_mid_request() {
    // Each request's storage calls after the first `n` fail: every one answers 503, never
    // panics or claims success.
    let token = br#"{"token":"AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA"}"#;
    let upload = br#"{"upload":"AAAAAAAAAAAAAAAAAAAAAA"}"#;
    let cases: [(Method, &str, &[u8], i64); 11] = [
        (Method::GET, "/files", b"", 1),
        (Method::DELETE, "", b"", 1),
        (Method::POST, "/tokens", token, 1),
        (
            Method::DELETE,
            "/tokens/AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA",
            b"",
            1,
        ),
        (Method::PUT, "/files/n", b"body", 1),
        (Method::PUT, "/files/n", b"body", 2),
        (Method::GET, "/files/f", b"", 2),
        (Method::GET, "/files/f", b"", 3),
        (Method::DELETE, "/files/f", b"", 2),
        (Method::POST, "/files/n/upload", br#"{"size":5}"#, 2),
        (Method::POST, "/files/n/commit", upload, 2),
    ];
    for (method, rest, body, n) in cases {
        let t = Test::new().await;
        let made = t.create().await;
        t.put(&made, "f", b"stored").await;
        t.storage().fail_in.store(n, Ordering::SeqCst);
        let reply = t.group_call(&made, method.clone(), rest, body).await;
        assert_eq!(
            reply.status,
            StatusCode::SERVICE_UNAVAILABLE,
            "{method} {rest} after {n}"
        );
    }
    // The last token removed, then deleting the group fails.
    let t = Test::new().await;
    let made = t.create().await;
    t.storage().fail_in.store(2, Ordering::SeqCst);
    let path = format!("/tokens/{}", token_hash(&made.token));
    let reply = t.group_call(&made, Method::DELETE, &path, b"").await;
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    // Before any group: creating one, and slots.
    let t = Test::new().await;
    let (challenge, nonce) = t.solved("group").await;
    t.storage().fail.store(true, Ordering::SeqCst);
    let body = json!({
        "group": GroupId::random().to_string(),
        "token": Token::random().to_string(),
        "challenge": challenge,
        "nonce": nonce,
    });
    let reply = t
        .call(Method::POST, "/v1/groups", &[], body.to_string().as_bytes())
        .await;
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    for method in [Method::GET, Method::PUT, Method::DELETE] {
        let slot = format!("/v1/pairing/{}", SlotId::random());
        let reply = t.call(method, &slot, &[], b"").await;
        assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
    }
    // The store's own upload address.
    let t = Test::new().await;
    let made = t.create().await;
    let reply = t
        .group_call(&made, Method::POST, "/files/big/upload", br#"{"size":3}"#)
        .await;
    let url = format!("/{}", reply.json()["url"].as_str().unwrap());
    t.storage().fail.store(true, Ordering::SeqCst);
    let reply = t.call(Method::PUT, &url, &[], b"abc").await;
    assert_eq!(reply.status, StatusCode::SERVICE_UNAVAILABLE);
}

#[tokio::test]
async fn checks_are_counted_by_the_client_they_name() {
    let t = Test::new().await;
    let made = t.create().await;
    let path = format!("/v1/groups/{}/head", made.id);
    let check = |client: Option<&'static str>| {
        let mut headers = vec![("x-sync-token", made.token.as_str())];
        headers.extend(client.map(|c| ("x-sync-client", c)));
        let path = path.clone();
        let t = &t;
        async move { t.call(Method::GET, &path, &headers, b"").await.checked_by }
    };
    let named = |platform: &str, version: &str| {
        Some(Client::Named {
            platform: platform.into(),
            version: version.into(),
        })
    };
    // As it names them: whether they are a release is for whoever counts them to say.
    assert_eq!(
        check(Some("macos/159.0.8154.112-1")).await,
        named("macos", "159.0.8154.112-1")
    );
    assert_eq!(check(Some("beos/1.0.0.1")).await, named("beos", "1.0.0.1"));
    assert_eq!(check(None).await, Some(Client::Legacy));
    for client in [
        "macos",
        "/159.0.8154.112-1",
        "macos/",
        "macOS/159.0.8154.112-1",
        "macos/159.0 beta",
        "macos/159.0.8154.112/1",
    ] {
        assert_eq!(check(Some(client)).await, Some(Client::Other), "{client}");
    }
    let long = format!("macos/{}", "1".repeat(33));
    let headers = vec![
        ("x-sync-token", made.token.as_str()),
        ("x-sync-client", long.as_str()),
    ];
    let reply = t.call(Method::GET, &path, &headers, b"").await;
    assert_eq!(reply.checked_by, Some(Client::Other));
    let headers = vec![
        ("x-sync-token", made.token.as_str()),
        ("x-sync-client", "macos/159.0.8154.112-1\u{e9}"),
    ];
    let reply = t.call(Method::GET, &path, &headers, b"").await;
    assert_eq!(reply.checked_by, Some(Client::Other));
    // Only checks are counted by it.
    let reply = t
        .call(
            Method::GET,
            &format!("/v1/groups/{}/files", made.id),
            &[
                ("x-sync-token", &made.token),
                ("x-sync-client", "macos/159.0.8154.112-1"),
            ],
            b"",
        )
        .await;
    assert_eq!(reply.status, StatusCode::OK);
    assert_eq!(reply.checked_by, None);
    // A check the store refused counts nothing.
    let refused = t
        .call(
            Method::GET,
            &path,
            &[
                ("x-sync-token", "x"),
                ("x-sync-client", "macos/159.0.8154.112-1"),
            ],
            b"",
        )
        .await;
    assert_eq!(refused.checked_by, None);
}

#[test]
fn metric_names_are_distinct() {
    use std::collections::HashSet;
    let all = [
        Metric::Checks,
        Metric::FileLists,
        Metric::Uploads,
        Metric::UploadBytes,
        Metric::Downloads,
        Metric::DownloadBytes,
        Metric::FilesDeleted,
        Metric::GroupsCreated,
        Metric::GroupsDeleted,
        Metric::PairingSlots,
        Metric::PowFailures,
        Metric::StorageErrors,
        Metric::Refused(Limit::GroupFull),
        Metric::Refused(Limit::TooLarge),
        Metric::Refused(Limit::TooManyUploads),
        Metric::Refused(Limit::DownloadLimit),
        Metric::Report(Report::Groups),
        Metric::Report(Report::Tokens),
        Metric::Report(Report::ActiveGroupsDay),
        Metric::Report(Report::ActiveGroupsWeek),
        Metric::Report(Report::ActiveGroupsMonth),
        Metric::Report(Report::HalfFullGroups),
        Metric::Report(Report::FullGroups),
        Metric::Report(Report::StoredBytes),
    ];
    let names: HashSet<_> = all.iter().map(|m| m.name()).collect();
    assert_eq!(names.len(), all.len());
    let bytes: Vec<_> = all.iter().filter(|m| m.is_bytes()).collect();
    assert_eq!(
        bytes,
        [
            &Metric::UploadBytes,
            &Metric::DownloadBytes,
            &Metric::Report(Report::StoredBytes),
        ]
    );
}

#[test]
fn system_clock_is_now() {
    let now = crate::service::SystemClock.now();
    assert!(now > 1_700_000_000);
}

#[tokio::test]
async fn a_commit_whose_answer_was_lost_keeps_its_body() {
    let t = Test::new().await;
    let made = t.create().await;
    // The write landed but the storage answered with an error: the body stays, and the
    // client's retry finds the file.
    t.storage().landed.store(1, Ordering::SeqCst);
    let lost = t.put(&made, "one", b"body").await;
    assert_eq!(lost.status, StatusCode::SERVICE_UNAVAILABLE);
    let retry = t.put(&made, "one", b"body").await;
    assert_eq!(
        (retry.status, retry.json()),
        (StatusCode::OK, json!({ "cursor": 1 }))
    );
    let get = t.group_call(&made, Method::GET, "/files/one", b"").await;
    assert_eq!((get.status, &get.body[..]), (StatusCode::OK, &b"body"[..]));
    // A write retried after it landed finds its own file: committed, not a clash.
    t.storage().landed.store(2, Ordering::SeqCst);
    let again = t.put(&made, "two", b"more").await;
    assert_eq!(
        (again.status, again.json()),
        (StatusCode::CREATED, json!({ "cursor": 2 }))
    );
    let get = t.group_call(&made, Method::GET, "/files/two", b"").await;
    assert_eq!((get.status, &get.body[..]), (StatusCode::OK, &b"more"[..]));
}

#[tokio::test]
async fn an_upload_address_used_again_never_replaces_a_committed_body() {
    let t = Test::new().await;
    let made = t.create().await;
    let reply = t
        .group_call(&made, Method::POST, "/files/a/upload", br#"{"size":3}"#)
        .await;
    let value = reply.json();
    let path = format!("/{}", value["url"].as_str().unwrap());
    let commit = json!({ "upload": value["upload"] }).to_string();
    assert_eq!(
        t.call(Method::PUT, &path, &[], b"abc").await.status,
        StatusCode::NO_CONTENT
    );
    let done = t
        .group_call(&made, Method::POST, "/files/a/commit", commit.as_bytes())
        .await;
    assert_eq!(done.status, StatusCode::CREATED);
    // The same address again, then the same upload under another name.
    assert_eq!(
        t.call(Method::PUT, &path, &[], b"xyz").await.status,
        StatusCode::NO_CONTENT
    );
    let other = t
        .group_call(&made, Method::POST, "/files/b/commit", commit.as_bytes())
        .await;
    assert_eq!(
        (other.status, other.error().as_str()),
        (StatusCode::NOT_FOUND, "no_upload")
    );
    let get = t.group_call(&made, Method::GET, "/files/a", b"").await;
    assert_eq!(&get.body[..], b"abc");
    assert_eq!(t.group(&made).await.unwrap().bytes, 3);
}

#[tokio::test]
async fn an_upload_for_a_deleted_group_is_refused() {
    let t = Test::new().await;
    let made = t.create().await;
    let reply = t
        .group_call(&made, Method::POST, "/files/a/upload", br#"{"size":3}"#)
        .await;
    let path = format!("/{}", reply.json()["url"].as_str().unwrap());
    t.group_call(&made, Method::DELETE, "", b"").await;
    let late = t.call(Method::PUT, &path, &[], b"abc").await;
    assert_eq!(
        (late.status, late.error().as_str()),
        (StatusCode::NOT_FOUND, "no_group")
    );
    let id = GroupId::parse(&made.id).unwrap();
    assert!(!t._dir.path().join("groups").join(id.to_string()).exists());
}

#[tokio::test]
async fn a_list_carries_small_files_bodies_when_asked() {
    let t = Test::new().await;
    let made = t.create().await;
    t.put(&made, "one", b"first body").await;
    t.put(&made, "two", b"second").await;
    t.put(&made, "three", b"third").await;

    let plain = t.group_call(&made, Method::GET, "/files", b"").await;
    assert!(plain.json()["files"][0].get("body").is_none());
    assert_eq!(plain.counted(Metric::Downloads), 0);

    let list = t
        .group_call(&made, Method::GET, "/files?bodies=1", b"")
        .await;
    let bodies: Vec<_> = list.json()["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| {
            f["body"].as_str().map(|b| {
                use base64::Engine;
                base64::engine::general_purpose::URL_SAFE_NO_PAD
                    .decode(b)
                    .unwrap()
            })
        })
        .collect();
    assert_eq!(
        bodies,
        [
            Some(b"first body".to_vec()),
            Some(b"second".to_vec()),
            Some(b"third".to_vec())
        ]
    );
    assert_eq!(list.counted(Metric::Downloads), 3);
    assert_eq!(list.counted(Metric::DownloadBytes), 21);

    // A file the store would redirect to comes without its body.
    t.storage().inline.store(5, Ordering::SeqCst);
    let list = t
        .group_call(&made, Method::GET, "/files?bodies=1", b"")
        .await;
    let with: Vec<_> = list.json()["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.get("body").is_some())
        .collect();
    assert_eq!(with, [false, false, true]);
}

#[tokio::test]
async fn a_list_past_the_daily_downloads_carries_no_bodies() {
    let t = Test::with(Limits {
        download_bytes_per_day: 15,
        ..test_limits()
    })
    .await;
    let made = t.create().await;
    t.put(&made, "one", b"first body").await;
    t.put(&made, "two", b"second").await;
    let list = t
        .group_call(&made, Method::GET, "/files?bodies=1", b"")
        .await;
    assert_eq!(list.status, StatusCode::OK);
    assert!(list.json()["files"][0].get("body").is_none());
    assert_eq!(list.counted(Metric::Downloads), 0);
    // Each file is still there to fetch, within the day's downloads.
    let get = t.group_call(&made, Method::GET, "/files/one", b"").await;
    assert_eq!(get.status, StatusCode::OK);
}

#[tokio::test]
async fn a_list_carries_bodies_up_to_its_page_limit() {
    let big = 64 * 1024;
    let t = Test::with(Limits {
        group_bytes: 4 * 1024 * 1024,
        inline_upload_bytes: 128 * 1024,
        uploads_per_hour: 100,
        download_bytes_per_day: 64 * 1024 * 1024,
        list_files: 100,
        ..test_limits()
    })
    .await;
    let made = t.create().await;
    t.put(&made, "large", &vec![1; big + 1]).await;
    for i in 0..17 {
        t.put(&made, &format!("f{i:02}"), &vec![2; big]).await;
    }
    let list = t
        .group_call(&made, Method::GET, "/files?bodies=1", b"")
        .await;
    let with: Vec<_> = list.json()["files"]
        .as_array()
        .unwrap()
        .iter()
        .map(|f| f.get("body").is_some())
        .collect();
    // Past LIST_BODY_MAX: none; then 16 of 64 KiB fill LIST_BODIES_MAX, and the 17th waits.
    assert_eq!(with.len(), 18);
    assert!(!with[0]);
    assert!(with[1..17].iter().all(|w| *w));
    assert!(!with[17]);
    assert_eq!(list.counted(Metric::DownloadBytes), 16 * big as u64);
}

#[tokio::test]
async fn a_list_whose_body_storage_fails_fails() {
    let t = Test::new().await;
    let made = t.create().await;
    t.put(&made, "one", b"first body").await;
    // The storage calls a plain list makes all succeed; the next, reading a body, fails.
    let mut calls = 0;
    loop {
        t.storage().fail_in.store(calls, Ordering::SeqCst);
        let plain = t.group_call(&made, Method::GET, "/files", b"").await;
        t.storage().fail.store(false, Ordering::SeqCst);
        if plain.status == StatusCode::OK {
            break;
        }
        calls += 1;
    }
    // charge_download is the first call past them, read_blob the second.
    t.storage().fail_in.store(calls + 1, Ordering::SeqCst);
    let list = t
        .group_call(&made, Method::GET, "/files?bodies=1", b"")
        .await;
    assert_eq!(list.status, StatusCode::SERVICE_UNAVAILABLE);
    t.storage().fail_in.store(-1, Ordering::SeqCst);
    t.storage().fail.store(false, Ordering::SeqCst);
    let list = t
        .group_call(&made, Method::GET, "/files?bodies=1", b"")
        .await;
    assert_eq!(list.status, StatusCode::OK);
}

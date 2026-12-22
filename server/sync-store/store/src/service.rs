// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The protocol (docs/design.md §8.8, reference in server/sync-store/README.md): one HTTP
//! request in, one response out, over any `Storage`. The front ends only move requests and
//! responses; every decision is here.

use crate::ids::{BlobKey, FileName, GroupId, SlotId, Token, b64, hex, sha256, unb64};
use crate::limits::Limits;
use crate::rate::{self, AddressLimiter, ClientAddress};
use crate::signed::{self, PowError, Purpose, Secret, Ticket};
use crate::storage::{Commit, CommitOutcome, FileEntry, Group, Slot, Storage, StorageError};
use bytes::Bytes;
use futures_util::stream::{self, StreamExt};
use http::{HeaderMap, HeaderValue, Method, Request, Response, StatusCode, header};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::BTreeSet;
use std::net::IpAddr;
use std::sync::Arc;
use std::time::{SystemTime, UNIX_EPOCH};
use subtle::ConstantTimeEq;

/// The group's write token.
pub const TOKEN_HEADER: &str = "x-sync-token";
/// A solved challenge, for creating a pairing slot (whose body is the message itself).
pub const CHALLENGE_HEADER: &str = "x-sync-challenge";
pub const NONCE_HEADER: &str = "x-sync-nonce";
/// The body's SHA-256 in hex. CloudFront needs it to sign requests to Little Browser's store;
/// when it is sent, every store checks it.
pub const BODY_HASH_HEADER: &str = "x-amz-content-sha256";
/// The client's platform and release, `macos/159.0.8154.112-1` (README, "Headers").
pub const CLIENT_HEADER: &str = "x-sync-client";

/// Unix seconds.
pub trait Clock: Send + Sync + 'static {
    fn now(&self) -> u64;
}

pub struct SystemClock;

impl Clock for SystemClock {
    fn now(&self) -> u64 {
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_secs())
            .unwrap_or(0)
    }
}

/// Aggregate counts the store reports (docs/design.md §8.8): nothing in them identifies a
/// group, a device or an address.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Metric {
    Checks,
    FileLists,
    Uploads,
    UploadBytes,
    Downloads,
    DownloadBytes,
    FilesDeleted,
    GroupsCreated,
    GroupsDeleted,
    PairingSlots,
    PowFailures,
    StorageErrors,
    /// A request refused by one of the limits.
    Refused(Limit),
    /// The daily report on all groups (`sync-store-aws`'s `GroupReport`).
    Report(Report),
}

/// What the daily report counts across every group on the store.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Report {
    Groups,
    /// Write tokens in every group: one for each device, and one for a recovery phrase.
    Tokens,
    /// Groups a device checked today or yesterday, within the last 7 days, within the last 30.
    ActiveGroupsDay,
    ActiveGroupsWeek,
    ActiveGroupsMonth,
    /// Groups holding at least half their limit, and at least 90% of it.
    HalfFullGroups,
    FullGroups,
    StoredBytes,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Limit {
    GroupFull,
    TooLarge,
    TooManyUploads,
    DownloadLimit,
}

impl Metric {
    pub fn name(self) -> &'static str {
        match self {
            Self::Checks => "Checks",
            Self::FileLists => "FileLists",
            Self::Uploads => "Uploads",
            Self::UploadBytes => "UploadBytes",
            Self::Downloads => "Downloads",
            Self::DownloadBytes => "DownloadBytes",
            Self::FilesDeleted => "FilesDeleted",
            Self::GroupsCreated => "GroupsCreated",
            Self::GroupsDeleted => "GroupsDeleted",
            Self::PairingSlots => "PairingSlots",
            Self::PowFailures => "PowFailures",
            Self::StorageErrors => "StorageErrors",
            Self::Refused(Limit::GroupFull) => "RefusedGroupFull",
            Self::Refused(Limit::TooLarge) => "RefusedTooLarge",
            Self::Refused(Limit::TooManyUploads) => "RefusedTooManyUploads",
            Self::Refused(Limit::DownloadLimit) => "RefusedDownloadLimit",
            Self::Report(Report::Groups) => "Groups",
            Self::Report(Report::Tokens) => "Tokens",
            Self::Report(Report::ActiveGroupsDay) => "ActiveGroupsDay",
            Self::Report(Report::ActiveGroupsWeek) => "ActiveGroupsWeek",
            Self::Report(Report::ActiveGroupsMonth) => "ActiveGroupsMonth",
            Self::Report(Report::HalfFullGroups) => "HalfFullGroups",
            Self::Report(Report::FullGroups) => "FullGroups",
            Self::Report(Report::StoredBytes) => "StoredBytes",
        }
    }

    pub fn is_bytes(self) -> bool {
        matches!(
            self,
            Self::UploadBytes | Self::DownloadBytes | Self::Report(Report::StoredBytes)
        )
    }
}

/// A request's response and what it counted.
#[derive(Debug)]
pub struct Handled {
    pub response: Response<Bytes>,
    pub metrics: Vec<(Metric, u64)>,
    /// For a check, the client its [`CLIENT_HEADER`] names: the checks are counted by it too.
    pub checked_by: Option<Client>,
}

/// What a check's [`CLIENT_HEADER`] says: the platform and version it names, when it is short
/// and plain. Whether that is a release is for whoever counts it to say ([`crate::releases`]),
/// so a client can't make up a new count per check.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Client {
    /// No header: a client from before it.
    Legacy,
    Named {
        platform: String,
        version: String,
    },
    /// A header that doesn't name a platform and a version plainly.
    Other,
}

impl Client {
    pub fn from_header(value: Option<&str>) -> Self {
        let Some(value) = value else {
            return Client::Legacy;
        };
        let plain = |s: &str| {
            (1..=32).contains(&s.len())
                && s.bytes()
                    .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'.' || b == b'-')
        };
        match value.split_once('/') {
            Some((platform, version)) if plain(platform) && plain(version) => Client::Named {
                platform: platform.to_string(),
                version: version.to_string(),
            },
            _ => Client::Other,
        }
    }
}

/// The tokens a group keeps when a device names the ones to keep (`listed`, its own among
/// them): those, and each that a kept token let in less than `grace` seconds before `now`, so a
/// device being added, whose device record isn't on the route yet, stays. A token let in by
/// one that goes, goes too: a removed device can't keep the group through tokens it let in.
/// Sorted, as `Group::tokens` is.
pub(crate) fn kept_tokens(
    group: &Group,
    listed: &BTreeSet<[u8; 32]>,
    grace: u64,
    now: u64,
) -> Vec<[u8; 32]> {
    let mut kept: BTreeSet<[u8; 32]> = group
        .tokens
        .iter()
        .filter(|t| listed.contains(*t))
        .copied()
        .collect();
    loop {
        let more: Vec<[u8; 32]> = group
            .tokens
            .iter()
            .filter(|t| !kept.contains(*t))
            .filter(|t| {
                group
                    .minted
                    .get(*t)
                    .is_some_and(|m| kept.contains(&m.by) && m.at.saturating_add(grace) > now)
            })
            .copied()
            .collect();
        if more.is_empty() {
            return kept.into_iter().collect();
        }
        kept.extend(more);
    }
}

/// A refusal: status, the `error` code clients act on, and when to try again.
#[derive(Debug)]
struct Refusal {
    status: StatusCode,
    code: &'static str,
    retry_after: Option<u64>,
    /// `file_exists`: the cursor of the file listed under the name.
    cursor: Option<u64>,
}

fn refuse(status: StatusCode, code: &'static str) -> Refusal {
    Refusal {
        status,
        code,
        retry_after: None,
        cursor: None,
    }
}

/// `file_exists`, with where the file under the name is listed: file names are random, so it is
/// an earlier send of the same file, whose answer the client lost.
fn file_exists(entry: &FileEntry) -> Refusal {
    Refusal {
        cursor: Some(entry.cursor),
        ..refuse(StatusCode::CONFLICT, "file_exists")
    }
}

fn bad_request(code: &'static str) -> Refusal {
    refuse(StatusCode::BAD_REQUEST, code)
}

impl From<StorageError> for Refusal {
    fn from(err: StorageError) -> Self {
        // The description never holds an id or a token (StorageError's contract).
        eprintln!("sync-store: storage error: {err}");
        refuse(StatusCode::SERVICE_UNAVAILABLE, "storage_unavailable")
    }
}

type Reply = Result<Response<Bytes>, Refusal>;

fn json_response(status: StatusCode, value: Value) -> Response<Bytes> {
    let mut response = Response::new(Bytes::from(value.to_string()));
    *response.status_mut() = status;
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/json"),
    );
    response
}

fn empty(status: StatusCode) -> Response<Bytes> {
    let mut response = Response::new(Bytes::new());
    *response.status_mut() = status;
    response
}

fn octets(body: Bytes) -> Response<Bytes> {
    let mut response = Response::new(body);
    response.headers_mut().insert(
        header::CONTENT_TYPE,
        HeaderValue::from_static("application/octet-stream"),
    );
    response
}

fn parse_json<'a, T: Deserialize<'a>>(body: &'a [u8]) -> Result<T, Refusal> {
    serde_json::from_slice(body).map_err(|_| bad_request("bad_request"))
}

fn header_str<'a>(headers: &'a HeaderMap, name: &str) -> Option<&'a str> {
    headers.get(name).and_then(|v| v.to_str().ok())
}

/// The largest file whose body a list with `bodies=1` carries: change files and read markers, the
/// many small files a device would otherwise fetch one request each.
pub const LIST_BODY_MAX: u64 = 64 * 1024;
/// The most a list page carries in bodies; the files past it are listed without theirs.
pub const LIST_BODIES_MAX: u64 = 1024 * 1024;
/// How many bodies a list reads from storage at once.
const LIST_BODY_READS: usize = 16;

fn query_param<'a>(query: Option<&'a str>, name: &str) -> Option<&'a str> {
    query?
        .split('&')
        .filter_map(|pair| pair.split_once('=').or(Some((pair, ""))))
        .find(|(key, _)| *key == name)
        .map(|(_, value)| value)
}

pub struct Service<S> {
    storage: S,
    limits: Limits,
    secret: Secret,
    clock: Arc<dyn Clock>,
    /// Pairing slots made per client address, for requests that carry one (`ClientAddress`).
    pairing_slots: AddressLimiter,
}

#[derive(Deserialize)]
struct CreateGroup {
    group: String,
    token: String,
    challenge: String,
    nonce: u64,
    /// Made again after the store lost it: the hashes of the group's other tokens (its devices'
    /// and its recovery phrase's), let in with it.
    #[serde(default)]
    tokens: Vec<String>,
}

#[derive(Deserialize)]
struct NewToken {
    token: String,
}

#[derive(Deserialize)]
struct KeepTokens {
    tokens: Vec<String>,
}

/// Most token hashes one `POST …/tokens/keep` names.
const KEEP_TOKENS_MAX: usize = 64;

#[derive(Deserialize)]
struct UploadRequest {
    size: u64,
}

#[derive(Deserialize)]
struct CommitRequest {
    upload: String,
}

impl<S: Storage> Service<S> {
    pub fn new(storage: S, limits: Limits, secret: Secret, clock: Arc<dyn Clock>) -> Self {
        Self {
            pairing_slots: AddressLimiter::new(
                limits.pairing_slots_per_address,
                limits.pairing_address_seconds,
            ),
            storage,
            limits,
            secret,
            clock,
        }
    }

    pub fn storage(&self) -> &S {
        &self.storage
    }

    pub fn limits(&self) -> &Limits {
        &self.limits
    }

    pub async fn handle(&self, request: Request<Bytes>) -> Handled {
        let mut metrics = Vec::new();
        let mut response = match self.route(&request, &mut metrics).await {
            Ok(response) => response,
            Err(refusal) => {
                if refusal.status == StatusCode::SERVICE_UNAVAILABLE {
                    metrics.push((Metric::StorageErrors, 1));
                }
                let mut answer = json!({ "error": refusal.code });
                if let Some(cursor) = refusal.cursor {
                    answer["cursor"] = json!(cursor);
                }
                let mut response = json_response(refusal.status, answer);
                if let Some(seconds) = refusal.retry_after {
                    response
                        .headers_mut()
                        .insert(header::RETRY_AFTER, HeaderValue::from(seconds));
                }
                response
            }
        };
        response
            .headers_mut()
            .insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
        let checked_by = metrics.iter().any(|(m, _)| *m == Metric::Checks).then(|| {
            // One that isn't text names nothing, which isn't the same as having none.
            let named = request.headers().get(CLIENT_HEADER);
            Client::from_header(named.map(|v| v.to_str().unwrap_or("")))
        });
        Handled {
            response,
            metrics,
            checked_by,
        }
    }

    async fn route(&self, request: &Request<Bytes>, metrics: &mut Vec<(Metric, u64)>) -> Reply {
        let body = request.body();
        if let Some(hash) = header_str(request.headers(), BODY_HASH_HEADER)
            && hash != "UNSIGNED-PAYLOAD"
            && !hash.eq_ignore_ascii_case(&hex(&sha256(body)))
        {
            return Err(bad_request("body_hash"));
        }
        let Some(rest) = request.uri().path().strip_prefix("/v1/") else {
            return Err(refuse(StatusCode::NOT_FOUND, "not_found"));
        };
        let segments: Vec<&str> = rest.split('/').collect();
        let method = request.method();
        let not_allowed = || Err(refuse(StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed"));
        match segments.as_slice() {
            ["challenge"] => match *method {
                Method::GET => self.challenge(request.uri().query()),
                _ => not_allowed(),
            },
            ["groups"] => match *method {
                Method::POST => self.create_group(body, metrics).await,
                _ => not_allowed(),
            },
            ["groups", group, rest @ ..] => {
                let group = GroupId::parse(group).ok_or(bad_request("bad_group"))?;
                self.group_route(request, group, rest, metrics).await
            }
            ["pairing", slot] => {
                let slot = SlotId::parse(slot).ok_or(bad_request("bad_slot"))?;
                match *method {
                    Method::PUT => self.put_slot(request, slot, metrics).await,
                    Method::GET => self.get_slot(slot).await,
                    Method::DELETE => {
                        self.storage.delete_slot(&slot).await?;
                        Ok(empty(StatusCode::NO_CONTENT))
                    }
                    _ => not_allowed(),
                }
            }
            ["uploads", ticket] => match *method {
                Method::PUT => self.put_upload(ticket, body).await,
                _ => not_allowed(),
            },
            _ => Err(refuse(StatusCode::NOT_FOUND, "not_found")),
        }
    }

    fn challenge(&self, query: Option<&str>) -> Reply {
        let purpose = Purpose::parse(query_param(query, "for").unwrap_or("group"))
            .ok_or(bad_request("bad_request"))?;
        let bits = match purpose {
            Purpose::Group => self.limits.group_pow_bits,
            Purpose::Pairing => self.limits.pairing_pow_bits,
        };
        let expires = self.clock.now() + self.limits.challenge_seconds;
        let challenge = signed::issue_challenge(&self.secret, purpose, bits, expires);
        Ok(json_response(
            StatusCode::OK,
            json!({ "challenge": challenge, "difficulty": bits, "expires": expires }),
        ))
    }

    /// Checks a solved challenge and marks it spent.
    async fn spend(
        &self,
        challenge: &str,
        nonce: u64,
        purpose: Purpose,
        metrics: &mut Vec<(Metric, u64)>,
    ) -> Result<(), Refusal> {
        let now = self.clock.now();
        let solved = signed::verify_challenge(&self.secret, challenge, nonce, purpose, now)
            .map_err(|err| {
                metrics.push((Metric::PowFailures, 1));
                match err {
                    PowError::Invalid => refuse(StatusCode::FORBIDDEN, "challenge_invalid"),
                    PowError::Expired => refuse(StatusCode::FORBIDDEN, "challenge_expired"),
                    PowError::Unsolved => refuse(StatusCode::FORBIDDEN, "challenge_unsolved"),
                }
            })?;
        if !self
            .storage
            .spend_challenge(&solved.id, solved.expires, now)
            .await?
        {
            metrics.push((Metric::PowFailures, 1));
            return Err(refuse(StatusCode::CONFLICT, "challenge_spent"));
        }
        Ok(())
    }

    async fn create_group(&self, body: &[u8], metrics: &mut Vec<(Metric, u64)>) -> Reply {
        let request: CreateGroup = parse_json(body)?;
        let id = GroupId::parse(&request.group).ok_or(bad_request("bad_group"))?;
        let token = Token::parse(&request.token).ok_or(bad_request("bad_token"))?;
        let mut tokens = request
            .tokens
            .iter()
            .map(|t| unb64::<32>(t).ok_or(bad_request("bad_token")))
            .collect::<Result<BTreeSet<_>, _>>()?;
        tokens.insert(token.hash());
        if tokens.len() > self.limits.group_tokens {
            return Err(refuse(StatusCode::CONFLICT, "too_many_tokens"));
        }
        self.spend(&request.challenge, request.nonce, Purpose::Group, metrics)
            .await?;
        let now = self.clock.now();
        let mut group = Group::new(id, token.hash(), now, now + self.limits.retention_seconds());
        // Let in with the group, by no token of it: removing the device that made it again
        // takes none of them off.
        group.tokens = tokens.into_iter().collect();
        if !self.storage.create_group(&group, now).await? {
            return Err(refuse(StatusCode::CONFLICT, "group_exists"));
        }
        metrics.push((Metric::GroupsCreated, 1));
        let mut answer = json!({});
        if let Some(incarnation) = group.incarnation {
            answer["incarnation"] = json!(b64(&incarnation));
        }
        Ok(json_response(StatusCode::CREATED, answer))
    }

    /// The group, if the request carries its token. A device connecting moves the group's
    /// deletion date (one write a day at most).
    async fn authenticate(
        &self,
        headers: &HeaderMap,
        id: &GroupId,
    ) -> Result<(Group, [u8; 32]), Refusal> {
        let token = header_str(headers, TOKEN_HEADER)
            .and_then(Token::parse)
            .ok_or(refuse(StatusCode::UNAUTHORIZED, "token_required"))?;
        let now = self.clock.now();
        let mut group = self
            .storage
            .group(id, now)
            .await?
            .ok_or(refuse(StatusCode::NOT_FOUND, "no_group"))?;
        // Every hash is compared, so the time taken says nothing about which matched.
        let hash = token.hash();
        let known = group
            .tokens
            .iter()
            .fold(subtle::Choice::from(0), |any, t| any | hash.ct_eq(t));
        if !bool::from(known) {
            return Err(refuse(StatusCode::FORBIDDEN, "wrong_token"));
        }
        let today = now / 86_400;
        if group.seen_day != today {
            group.seen_day = today;
            group.expires = now + self.limits.retention_seconds();
            self.storage
                .touch_group(id, group.seen_day, group.expires, now)
                .await?;
        }
        Ok((group, hash))
    }

    async fn group_route(
        &self,
        request: &Request<Bytes>,
        id: GroupId,
        rest: &[&str],
        metrics: &mut Vec<(Metric, u64)>,
    ) -> Reply {
        let method = request.method().clone();
        let name = |text: &str| FileName::parse(text).ok_or(bad_request("bad_file"));
        // Unknown paths and methods are refused before the token is looked at.
        let known = matches!(
            (&method, rest),
            (&Method::DELETE, [])
                | (&Method::GET, ["head"])
                | (&Method::GET, ["files"])
                | (&Method::POST, ["tokens"] | ["tokens", "keep"])
                | (&Method::DELETE, ["tokens", _])
                | (&Method::PUT | &Method::GET | &Method::DELETE, ["files", _])
                | (&Method::POST, ["files", _, "upload" | "commit"])
        );
        if !known {
            let path_known = matches!(
                rest,
                [] | ["head"]
                    | ["files"]
                    | ["tokens"]
                    | ["tokens", _]
                    | ["files", _]
                    | ["files", _, "upload" | "commit"]
            );
            return Err(if path_known {
                refuse(StatusCode::METHOD_NOT_ALLOWED, "method_not_allowed")
            } else {
                refuse(StatusCode::NOT_FOUND, "not_found")
            });
        }
        let (group, caller) = self.authenticate(request.headers(), &id).await?;
        let now = self.clock.now();
        let body = request.body();
        match (method, rest) {
            (Method::GET, ["head"]) => {
                metrics.push((Metric::Checks, 1));
                let mut answer = json!({
                    "cursor": group.cursor,
                    "bytes": group.bytes,
                    "max_bytes": self.limits.group_bytes,
                });
                if let Some(incarnation) = group.incarnation {
                    answer["incarnation"] = json!(b64(&incarnation));
                }
                Ok(json_response(StatusCode::OK, answer))
            }
            (Method::GET, ["files"]) => self.list(&group, request.uri().query(), metrics).await,
            (Method::PUT, ["files", file]) => {
                self.put_file(group, name(file)?, body.clone(), metrics)
                    .await
            }
            (Method::GET, ["files", file]) => self.get_file(&group, &name(file)?, metrics).await,
            (Method::DELETE, ["files", file]) => {
                if let Some(entry) = self.storage.file(&id, &name(file)?).await?
                    && self.storage.remove_file(&id, &entry, now).await?
                {
                    self.storage.delete_blob(&id, &entry.key).await?;
                    metrics.push((Metric::FilesDeleted, 1));
                }
                Ok(empty(StatusCode::NO_CONTENT))
            }
            (Method::POST, ["files", file, "upload"]) => {
                let request: UploadRequest = parse_json(body)?;
                self.upload_address(&group, &name(file)?, request.size, metrics)
                    .await
            }
            (Method::POST, ["files", file, "commit"]) => {
                let request: CommitRequest = parse_json(body)?;
                let key = BlobKey::parse(&request.upload).ok_or(bad_request("bad_upload"))?;
                self.commit_upload(group, name(file)?, key, metrics).await
            }
            (Method::POST, ["tokens"]) => {
                let request: NewToken = parse_json(body)?;
                let token = Token::parse(&request.token).ok_or(bad_request("bad_token"))?;
                let hash = token.hash();
                if group.tokens.contains(&hash) {
                    return Ok(json_response(StatusCode::OK, json!({})));
                }
                if !self
                    .storage
                    .add_token(&id, &hash, &caller, self.limits.group_tokens, now)
                    .await?
                {
                    return Err(refuse(StatusCode::CONFLICT, "too_many_tokens"));
                }
                Ok(json_response(StatusCode::CREATED, json!({})))
            }
            (Method::POST, ["tokens", "keep"]) => {
                let request: KeepTokens = parse_json(body)?;
                if request.tokens.len() > KEEP_TOKENS_MAX {
                    return Err(bad_request("bad_request"));
                }
                let mut listed = request
                    .tokens
                    .iter()
                    .map(|t| unb64::<32>(t).ok_or(bad_request("bad_token")))
                    .collect::<Result<BTreeSet<_>, _>>()?;
                listed.insert(caller);
                self.keep_tokens(group, &listed).await
            }
            (Method::DELETE, ["tokens", hash]) => {
                let hash: [u8; 32] = unb64(hash).ok_or(bad_request("bad_token"))?;
                // The group's last token: nobody can reach the group any more.
                if self.storage.remove_token(&id, &hash, now).await? == Some(0) {
                    self.storage.delete_group(&id).await?;
                    metrics.push((Metric::GroupsDeleted, 1));
                }
                Ok(empty(StatusCode::NO_CONTENT))
            }
            (Method::DELETE, []) => {
                self.storage.delete_group(&id).await?;
                metrics.push((Metric::GroupsDeleted, 1));
                Ok(empty(StatusCode::NO_CONTENT))
            }
            _ => unreachable!("checked above"),
        }
    }

    /// `POST …/tokens/keep`: takes every token off the group but `listed` and those that
    /// [`kept_tokens`] keeps for being new, as one change of the group's tokens.
    async fn keep_tokens(&self, mut group: Group, listed: &BTreeSet<[u8; 32]>) -> Reply {
        let grace = self.limits.token_grace_seconds;
        for _ in 0..8 {
            let now = self.clock.now();
            let kept = kept_tokens(&group, listed, grace, now);
            // Its own token went since it was let in: it was removed.
            if kept.is_empty() {
                return Err(refuse(StatusCode::FORBIDDEN, "wrong_token"));
            }
            let removed = group.tokens.len() - kept.len();
            let replaced = removed == 0
                || self
                    .storage
                    .replace_tokens(&group.id, &group.tokens, &kept, now)
                    .await?
                    .ok_or(refuse(StatusCode::NOT_FOUND, "no_group"))?;
            if replaced {
                // When the first token kept only for being new would go, if still not listed.
                let again = kept
                    .iter()
                    .filter(|t| !listed.contains(*t))
                    .filter_map(|t| group.minted.get(t))
                    .map(|m| (m.at + grace).saturating_sub(now))
                    .min();
                let mut answer = json!({"removed": removed});
                if let Some(again) = again {
                    answer["again_after"] = json!(again);
                }
                return Ok(json_response(StatusCode::OK, answer));
            }
            // Another device's token came or went since: decide again.
            group = self
                .storage
                .group(&group.id, now)
                .await?
                .ok_or(refuse(StatusCode::NOT_FOUND, "no_group"))?;
        }
        Err(refuse(StatusCode::SERVICE_UNAVAILABLE, "busy"))
    }

    async fn list(
        &self,
        group: &Group,
        query: Option<&str>,
        metrics: &mut Vec<(Metric, u64)>,
    ) -> Reply {
        let number = |name, default| match query_param(query, name) {
            None => Ok(default),
            Some(text) => text.parse::<u64>().map_err(|_| bad_request("bad_request")),
        };
        let after = number("after", 0)?;
        let max = self.limits.list_files as u64;
        let limit = number("limit", max)?.clamp(1, max) as usize;
        let mut files = self.storage.list_files(&group.id, after, limit + 1).await?;
        let more = files.len() > limit;
        files.truncate(limit);
        metrics.push((Metric::FileLists, 1));
        let bodies = if query_param(query, "bodies") == Some("1") {
            self.list_bodies(group, &files, metrics).await?
        } else {
            Vec::new()
        };
        let files: Vec<Value> = files
            .iter()
            .zip(bodies.into_iter().map(Some).chain(std::iter::repeat(None)))
            .map(|(f, body)| {
                let mut entry =
                    json!({ "name": f.name.as_str(), "cursor": f.cursor, "size": f.size });
                if let Some(Some(body)) = body {
                    entry["body"] = json!(b64(&body));
                }
                entry
            })
            .collect();
        Ok(json_response(
            StatusCode::OK,
            json!({ "files": files, "more": more }),
        ))
    }

    /// The bodies a list carries, in its order: of its first files up to [`LIST_BODY_MAX`] each,
    /// until they would pass [`LIST_BODIES_MAX`] in all; each `None` past that, for a larger file,
    /// or for one deleted since it was listed. They count as downloads; a group past its daily
    /// downloads gets none, and fetches each file as before, which says so.
    async fn list_bodies(
        &self,
        group: &Group,
        files: &[FileEntry],
        metrics: &mut Vec<(Metric, u64)>,
    ) -> Result<Vec<Option<Bytes>>, Refusal> {
        let most = LIST_BODY_MAX.min(self.storage.inline_download_bytes());
        let mut total = 0u64;
        let chosen: Vec<bool> = files
            .iter()
            .map(|f| {
                let fits = f.size <= most && total + f.size <= LIST_BODIES_MAX;
                if fits {
                    total += f.size;
                }
                fits
            })
            .collect();
        if total == 0 {
            return Ok(Vec::new());
        }
        let now = self.clock.now();
        let charged = self
            .storage
            .charge_download(
                &group.id,
                now / 86_400,
                total,
                self.limits.download_bytes_per_day,
                now,
            )
            .await?;
        if !charged {
            return Ok(Vec::new());
        }
        let reads: Vec<_> = files
            .iter()
            .zip(chosen)
            .map(|(f, chosen)| self.listed_body(&group.id, &f.key, chosen))
            .collect();
        let bodies: Vec<Result<Option<Bytes>, StorageError>> = stream::iter(reads)
            .buffered(LIST_BODY_READS)
            .collect()
            .await;
        let bodies = bodies.into_iter().collect::<Result<Vec<_>, _>>()?;
        let read = bodies.iter().flatten().count() as u64;
        metrics.push((Metric::Downloads, read));
        metrics.push((
            Metric::DownloadBytes,
            bodies.iter().flatten().map(|b| b.len() as u64).sum(),
        ));
        Ok(bodies)
    }

    /// A listed file's body, if it was `chosen` to come with the list.
    async fn listed_body(
        &self,
        id: &GroupId,
        key: &BlobKey,
        chosen: bool,
    ) -> Result<Option<Bytes>, StorageError> {
        if chosen {
            self.storage.read_blob(id, key).await
        } else {
            Ok(None)
        }
    }

    /// Refuses an upload of `size` bytes that the group's limits don't allow right now.
    fn check_upload(&self, group: &Group, size: u64, now: u64) -> Result<(), Refusal> {
        if size > self.limits.group_bytes {
            return Err(refuse(StatusCode::PAYLOAD_TOO_LARGE, "too_large"));
        }
        let hour = now / 3600;
        if group.hour == hour && group.uploads_hour >= self.limits.uploads_per_hour {
            return Err(Refusal {
                status: StatusCode::TOO_MANY_REQUESTS,
                code: "too_many_uploads",
                retry_after: Some((hour + 1) * 3600 - now),
                cursor: None,
            });
        }
        if group.bytes + size > self.limits.group_bytes {
            return Err(refuse(StatusCode::INSUFFICIENT_STORAGE, "group_full"));
        }
        Ok(())
    }

    fn count_refusal(refusal: &Refusal, metrics: &mut Vec<(Metric, u64)>) {
        let limit = match refusal.code {
            "too_large" => Limit::TooLarge,
            "too_many_uploads" => Limit::TooManyUploads,
            "group_full" => Limit::GroupFull,
            "download_limit" => Limit::DownloadLimit,
            _ => return,
        };
        metrics.push((Metric::Refused(limit), 1));
    }

    /// A retried upload: the name is already listed. The same body again (same key, or same
    /// size for an inline upload, since names are random per file) answers as the first time.
    async fn existing(
        &self,
        group: &Group,
        name: &FileName,
        matches: impl Fn(&FileEntry) -> bool,
    ) -> Result<Option<Response<Bytes>>, Refusal> {
        match self.storage.file(&group.id, name).await? {
            None => Ok(None),
            Some(entry) if matches(&entry) => Ok(Some(json_response(
                StatusCode::OK,
                json!({ "cursor": entry.cursor }),
            ))),
            Some(entry) => Err(file_exists(&entry)),
        }
    }

    async fn put_file(
        &self,
        group: Group,
        name: FileName,
        body: Bytes,
        metrics: &mut Vec<(Metric, u64)>,
    ) -> Reply {
        let size = body.len() as u64;
        if size > self.limits.inline_upload_bytes {
            metrics.push((Metric::Refused(Limit::TooLarge), 1));
            return Err(refuse(StatusCode::PAYLOAD_TOO_LARGE, "too_large"));
        }
        if let Some(response) = self.existing(&group, &name, |e| e.size == size).await? {
            return Ok(response);
        }
        self.check_upload(&group, size, self.clock.now())
            .inspect_err(|r| Self::count_refusal(r, metrics))?;
        let key = BlobKey::random();
        self.storage.put_blob(&group.id, &key, body).await?;
        self.commit(group, name, key, size, |e| e.size == size, metrics)
            .await
    }

    async fn upload_address(
        &self,
        group: &Group,
        name: &FileName,
        size: u64,
        metrics: &mut Vec<(Metric, u64)>,
    ) -> Reply {
        let now = self.clock.now();
        if let Some(entry) = self.storage.file(&group.id, name).await? {
            return Err(file_exists(&entry));
        }
        self.check_upload(group, size, now)
            .inspect_err(|r| Self::count_refusal(r, metrics))?;
        let key = BlobKey::random();
        let seconds = self.limits.address_seconds;
        let (url, headers) = match self
            .storage
            .upload_address(&group.id, &key, size, seconds)
            .await?
        {
            Some(address) => (address.url, address.headers),
            None => {
                let ticket = Ticket {
                    group: group.id,
                    key,
                    size,
                    expires: now + seconds,
                };
                (format!("v1/uploads/{}", ticket.sign(&self.secret)), vec![])
            }
        };
        let headers: serde_json::Map<String, Value> = headers
            .into_iter()
            .map(|(k, v)| (k, Value::String(v)))
            .collect();
        Ok(json_response(
            StatusCode::OK,
            json!({
                "upload": key.to_string(),
                "url": url,
                "headers": headers,
                "expires": now + seconds,
            }),
        ))
    }

    async fn put_upload(&self, ticket: &str, body: &Bytes) -> Reply {
        let now = self.clock.now();
        let ticket = Ticket::verify(&self.secret, ticket, now)
            .ok_or(refuse(StatusCode::FORBIDDEN, "bad_upload_address"))?;
        if body.len() as u64 != ticket.size {
            return Err(bad_request("wrong_size"));
        }
        // A group deleted since: nothing would ever remove the body.
        if self.storage.group(&ticket.group, now).await?.is_none() {
            return Err(refuse(StatusCode::NOT_FOUND, "no_group"));
        }
        self.storage
            .put_pending(&ticket.group, &ticket.key, body.clone())
            .await?;
        Ok(empty(StatusCode::NO_CONTENT))
    }

    async fn commit_upload(
        &self,
        group: Group,
        name: FileName,
        key: BlobKey,
        metrics: &mut Vec<(Metric, u64)>,
    ) -> Reply {
        if let Some(response) = self.existing(&group, &name, |e| e.key == key).await? {
            return Ok(response);
        }
        let size = self
            .storage
            .promote_pending(&group.id, &key)
            .await?
            .ok_or(refuse(StatusCode::NOT_FOUND, "no_upload"))?;
        if let Err(refusal) = self.check_upload(&group, size, self.clock.now()) {
            Self::count_refusal(&refusal, metrics);
            self.storage.delete_blob(&group.id, &key).await?;
            return Err(refusal);
        }
        self.commit(group, name, key, size, |_| false, metrics)
            .await
    }

    /// Lists a stored body as the group's next file. Another device uploading or deleting at
    /// the same moment changes the group under us; then it is read again and checked again.
    /// `retry_of` says whether a file already listed under the name is this same upload sent
    /// again. The body is deleted only if it surely isn't listed.
    async fn commit(
        &self,
        mut group: Group,
        name: FileName,
        key: BlobKey,
        size: u64,
        retry_of: impl Fn(&FileEntry) -> bool,
        metrics: &mut Vec<(Metric, u64)>,
    ) -> Reply {
        enum Listed {
            /// By this request (perhaps by a retry of its own write whose answer was lost).
            Now(u64),
            /// By an earlier request with the same upload.
            Before(u64),
        }
        // A refusal, and whether the body is surely not listed (a storage error leaves that
        // unknown: the write may have landed).
        let unknown = |err: StorageError| (Refusal::from(err), false);
        let result: Result<Listed, (Refusal, bool)> = async {
            for _ in 0..8 {
                let now = self.clock.now();
                let hour = now / 3600;
                let commit = Commit {
                    name: name.clone(),
                    key,
                    size,
                    after_cursor: group.cursor,
                    hour,
                    uploads_hour: if group.hour == hour {
                        group.uploads_hour + 1
                    } else {
                        1
                    },
                    max_bytes: self.limits.group_bytes,
                    now,
                };
                let outcome = self
                    .storage
                    .commit_file(&group.id, &commit)
                    .await
                    .map_err(unknown)?;
                if outcome == CommitOutcome::Committed {
                    return Ok(Listed::Now(group.cursor + 1));
                }
                // The name may be listed already: by this very commit, if a retried write
                // landed twice, or by the same upload sent again.
                match self.storage.file(&group.id, &name).await.map_err(unknown)? {
                    Some(entry) if entry.key == key => return Ok(Listed::Now(entry.cursor)),
                    Some(entry) if retry_of(&entry) => return Ok(Listed::Before(entry.cursor)),
                    Some(entry) => return Err((file_exists(&entry), true)),
                    None => {}
                }
                group = self
                    .storage
                    .group(&group.id, now)
                    .await
                    .map_err(unknown)?
                    .ok_or((refuse(StatusCode::NOT_FOUND, "no_group"), true))?;
                self.check_upload(&group, size, now)
                    .map_err(|refusal| (refusal, true))?;
            }
            Err((refuse(StatusCode::SERVICE_UNAVAILABLE, "busy"), true))
        }
        .await;
        match result {
            Ok(Listed::Now(cursor)) => {
                metrics.push((Metric::Uploads, 1));
                metrics.push((Metric::UploadBytes, size));
                Ok(json_response(
                    StatusCode::CREATED,
                    json!({ "cursor": cursor }),
                ))
            }
            Ok(Listed::Before(cursor)) => {
                // Ours is a second copy under another key. Best effort, as below.
                let _ = self.storage.delete_blob(&group.id, &key).await;
                Ok(json_response(StatusCode::OK, json!({ "cursor": cursor })))
            }
            Err((refusal, not_listed)) => {
                Self::count_refusal(&refusal, metrics);
                // Best effort: an orphaned body goes with its group anyway.
                if not_listed {
                    let _ = self.storage.delete_blob(&group.id, &key).await;
                }
                Err(refusal)
            }
        }
    }

    async fn get_file(
        &self,
        group: &Group,
        name: &FileName,
        metrics: &mut Vec<(Metric, u64)>,
    ) -> Reply {
        let no_file = || refuse(StatusCode::NOT_FOUND, "no_file");
        let entry = self
            .storage
            .file(&group.id, name)
            .await?
            .ok_or_else(no_file)?;
        let now = self.clock.now();
        let day = now / 86_400;
        if !self
            .storage
            .charge_download(
                &group.id,
                day,
                entry.size,
                self.limits.download_bytes_per_day,
                now,
            )
            .await?
        {
            metrics.push((Metric::Refused(Limit::DownloadLimit), 1));
            return Err(Refusal {
                status: StatusCode::TOO_MANY_REQUESTS,
                code: "download_limit",
                retry_after: Some((day + 1) * 86_400 - now),
                cursor: None,
            });
        }
        metrics.push((Metric::Downloads, 1));
        metrics.push((Metric::DownloadBytes, entry.size));
        if entry.size <= self.storage.inline_download_bytes() {
            let body = self
                .storage
                .read_blob(&group.id, &entry.key)
                .await?
                .ok_or_else(no_file)?;
            return Ok(octets(body));
        }
        let url = self
            .storage
            .download_address(&group.id, &entry.key, self.limits.address_seconds)
            .await?;
        let mut response = empty(StatusCode::TEMPORARY_REDIRECT);
        response.headers_mut().insert(
            header::LOCATION,
            HeaderValue::from_str(&url)
                .map_err(|_| StorageError("download address isn't a valid header value".into()))?,
        );
        Ok(response)
    }

    async fn put_slot(
        &self,
        request: &Request<Bytes>,
        id: SlotId,
        metrics: &mut Vec<(Metric, u64)>,
    ) -> Reply {
        let body = request.body().clone();
        if body.len() as u64 > self.limits.pairing_bytes {
            metrics.push((Metric::Refused(Limit::TooLarge), 1));
            return Err(refuse(StatusCode::PAYLOAD_TOO_LARGE, "too_large"));
        }
        let now = self.clock.now();
        let headers = request.headers();
        let challenge = header_str(headers, CHALLENGE_HEADER);
        let nonce = header_str(headers, NONCE_HEADER).and_then(|n| n.parse::<u64>().ok());
        // Without a solved challenge, a reply in a live slot; with one, a new slot, which never
        // replaces a live one's message (another pairing's digits are in it).
        let (Some(challenge), Some(nonce)) = (challenge, nonce) else {
            if self.storage.update_slot(&id, body, now).await? {
                return Ok(empty(StatusCode::NO_CONTENT));
            }
            return Err(refuse(StatusCode::FORBIDDEN, "challenge_required"));
        };
        self.spend(challenge, nonce, Purpose::Pairing, metrics)
            .await?;
        // Paid for, but one address can't take many: the slots are shared by every group.
        if let Some(ClientAddress(address)) = request.extensions().get::<ClientAddress>()
            && let Err(wait) = self.count_pairing_slot(*address, now).await?
        {
            return Err(Refusal {
                status: StatusCode::TOO_MANY_REQUESTS,
                code: "rate_limited",
                retry_after: Some(wait),
                cursor: None,
            });
        }
        let slot = Slot {
            id,
            body: body.clone(),
            expires: now + self.limits.pairing_seconds,
        };
        if !self.storage.create_slot(&slot, now).await? {
            return Err(refuse(StatusCode::CONFLICT, "slot_taken"));
        }
        metrics.push((Metric::PairingSlots, 1));
        Ok(empty(StatusCode::CREATED))
    }

    /// Counts a new pairing slot for `address`, or refuses it with the seconds to wait. The
    /// storage counts it if it is shared by several processes, in fixed windows under a keyed
    /// hash of the address; otherwise this process does, in memory.
    async fn count_pairing_slot(
        &self,
        address: IpAddr,
        now: u64,
    ) -> Result<Result<(), u64>, StorageError> {
        let max = self.limits.pairing_slots_per_address;
        let seconds = self.limits.pairing_address_seconds.max(1);
        let Some(key) = rate::address_key(address).filter(|_| max > 0) else {
            return Ok(Ok(()));
        };
        let window = now / seconds;
        let ends = (window + 1) * seconds;
        let hashed = self.secret.address_key(&key, window);
        match self
            .storage
            .count_pairing_address(&hashed, max, ends, now)
            .await?
        {
            Some(true) => Ok(Ok(())),
            Some(false) => Ok(Err(ends - now)),
            None => Ok(self.pairing_slots.take(address, now)),
        }
    }

    async fn get_slot(&self, id: SlotId) -> Reply {
        let slot = self
            .storage
            .slot(&id, self.clock.now())
            .await?
            .ok_or(refuse(StatusCode::NOT_FOUND, "no_slot"))?;
        Ok(octets(slot.body))
    }
}

/// The value for `x-amz-content-sha256`: a body's SHA-256 in hex.
pub fn body_hash(body: &[u8]) -> String {
    hex(&sha256(body))
}

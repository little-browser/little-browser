// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The sync store's client (docs/design.md §8.8; the protocol reference is
//! `server/sync-store/README.md`), sans-IO: each call builds a [`Request`] and a `read_*`
//! function reads the [`Response`]. The shell sends them: it joins a request's `path` to the
//! store's address (or uses it as is when it is absolute), never follows redirects, and runs
//! [`solve`] off the main thread.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::crypto::{Crypto, Key};

/// The largest file sent in the upload request itself. Larger files, and any a store refuses
/// with `too_large`, go through an upload address.
pub const INLINE_MAX: usize = 4 * 1024 * 1024;

/// The most write tokens a group has on the store, this device's and the recovery phrase's
/// among them: no more go along when a group is made again.
pub const GROUP_TOKENS_MAX: usize = 16;

const TOKEN_HEADER: &str = "x-sync-token";
const BODY_HASH_HEADER: &str = "x-amz-content-sha256";
const CHALLENGE_HEADER: &str = "x-sync-challenge";
const NONCE_HEADER: &str = "x-sync-nonce";
/// Names the client's platform and release, `macos/159.0.8154.112-1`, on every request to the
/// store itself; the store counts checks by it (README, "Headers").
pub const CLIENT_HEADER: &str = "x-sync-client";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Method {
    Get,
    Put,
    Post,
    Delete,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Put => "PUT",
            Method::Post => "POST",
            Method::Delete => "DELETE",
        }
    }
}

/// A request for the shell to send.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Request {
    pub method: Method,
    /// Relative to the store's address (`v1/…`), or absolute (an upload or download address).
    pub path: String,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

/// What came back. Header names in any case.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Response {
    pub status: u16,
    pub headers: Vec<(String, String)>,
    pub body: Vec<u8>,
}

impl Response {
    pub fn header(&self, name: &str) -> Option<&str> {
        self.headers
            .iter()
            .find(|(n, _)| n.eq_ignore_ascii_case(name))
            .map(|(_, v)| v.as_str())
    }
}

/// An `error` code the store answers with (README, "Errors").
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Code {
    BadRequest,
    BadGroup,
    BadToken,
    BadFile,
    BadSlot,
    BadUpload,
    BodyHash,
    WrongSize,
    TokenRequired,
    /// This device's token isn't the group's any more: it was removed.
    WrongToken,
    ChallengeInvalid,
    ChallengeExpired,
    ChallengeUnsolved,
    ChallengeRequired,
    BadUploadAddress,
    /// The group is gone: make it again and upload a snapshot.
    NoGroup,
    NoFile,
    NoUpload,
    NoSlot,
    /// Another pairing's slot has these digits: pick others.
    SlotTaken,
    NotFound,
    MethodNotAllowed,
    GroupExists,
    FileExists,
    ChallengeSpent,
    TooManyTokens,
    TooLarge,
    TooManyUploads,
    DownloadLimit,
    RateLimited,
    StorageUnavailable,
    Busy,
    /// The upload doesn't fit in the group's `max_bytes`: delete what can go.
    GroupFull,
    /// A code this version doesn't know.
    Other(String),
}

impl Code {
    const NAMED: [(&'static str, Code); 33] = [
        ("bad_request", Code::BadRequest),
        ("bad_group", Code::BadGroup),
        ("bad_token", Code::BadToken),
        ("bad_file", Code::BadFile),
        ("bad_slot", Code::BadSlot),
        ("bad_upload", Code::BadUpload),
        ("body_hash", Code::BodyHash),
        ("wrong_size", Code::WrongSize),
        ("token_required", Code::TokenRequired),
        ("wrong_token", Code::WrongToken),
        ("challenge_invalid", Code::ChallengeInvalid),
        ("challenge_expired", Code::ChallengeExpired),
        ("challenge_unsolved", Code::ChallengeUnsolved),
        ("challenge_required", Code::ChallengeRequired),
        ("bad_upload_address", Code::BadUploadAddress),
        ("no_group", Code::NoGroup),
        ("no_file", Code::NoFile),
        ("no_upload", Code::NoUpload),
        ("no_slot", Code::NoSlot),
        ("slot_taken", Code::SlotTaken),
        ("not_found", Code::NotFound),
        ("method_not_allowed", Code::MethodNotAllowed),
        ("group_exists", Code::GroupExists),
        ("file_exists", Code::FileExists),
        ("challenge_spent", Code::ChallengeSpent),
        ("too_many_tokens", Code::TooManyTokens),
        ("too_large", Code::TooLarge),
        ("too_many_uploads", Code::TooManyUploads),
        ("download_limit", Code::DownloadLimit),
        ("rate_limited", Code::RateLimited),
        ("storage_unavailable", Code::StorageUnavailable),
        ("busy", Code::Busy),
        ("group_full", Code::GroupFull),
    ];

    pub fn parse(text: &str) -> Code {
        Code::NAMED
            .into_iter()
            .find(|(name, _)| *name == text)
            .map(|(_, code)| code)
            .unwrap_or_else(|| Code::Other(text.to_string()))
    }

    /// Whether the same request can work later unchanged (limits, a busy store).
    pub fn is_temporary(&self) -> bool {
        matches!(
            self,
            Code::TooManyUploads
                | Code::DownloadLimit
                | Code::RateLimited
                | Code::StorageUnavailable
                | Code::Busy
        )
    }

    /// Whether a fresh challenge, solved, would let the request through.
    pub fn needs_new_challenge(&self) -> bool {
        matches!(
            self,
            Code::ChallengeInvalid
                | Code::ChallengeExpired
                | Code::ChallengeUnsolved
                | Code::ChallengeRequired
                | Code::ChallengeSpent
        )
    }
}

/// Why a request didn't do what it was for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum StoreError {
    /// The store said no, with a code. `retry_after` is in seconds, when the store knows it.
    Refused {
        status: u16,
        code: Code,
        retry_after: Option<u64>,
    },
    /// No answer from the store itself (a firewall's plain 403, a 5xx, a page in between, no
    /// answer at all): keep the data and check again at the idle rhythm.
    Unreachable,
    /// A success the client couldn't read: a store that speaks another protocol.
    Unexpected(&'static str),
}

impl StoreError {
    pub fn code(&self) -> Option<&Code> {
        match self {
            StoreError::Refused { code, .. } => Some(code),
            _ => None,
        }
    }
}

// ---------------------------------------------------------------------------------- encoding

const B64: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789-_";

/// Unpadded base64url, the protocol's encoding for binary values.
pub fn b64(bytes: &[u8]) -> String {
    let mut out = String::with_capacity((bytes.len() * 4).div_ceil(3));
    for chunk in bytes.chunks(3) {
        let n = chunk
            .iter()
            .enumerate()
            .fold(0u32, |n, (i, &b)| n | u32::from(b) << (16 - 8 * i));
        for i in 0..=chunk.len() {
            out.push(char::from(B64[(n >> (18 - 6 * i)) as usize & 63]));
        }
    }
    out
}

/// Decodes unpadded base64url; `None` for anything else, including a non-canonical spelling.
pub fn unb64(text: &str) -> Option<Vec<u8>> {
    if text.len() % 4 == 1 {
        return None;
    }
    let mut out = Vec::with_capacity(text.len() * 3 / 4);
    for chunk in text.as_bytes().chunks(4) {
        let mut n = 0u32;
        for (i, &c) in chunk.iter().enumerate() {
            let v = B64.iter().position(|&d| d == c)? as u32;
            n |= v << (18 - 6 * i);
        }
        let bytes = n.to_be_bytes();
        let len = chunk.len() - 1;
        out.extend_from_slice(&bytes[1..=len]);
        // Bits past the last byte must be zero, so each value has one spelling.
        if bytes[1 + len..].iter().any(|&b| b != 0) {
            return None;
        }
    }
    Some(out)
}

/// A key, or a token's hash, from its base64url; `None` for anything but 32 bytes.
pub(super) fn key_from(text: &str) -> Option<Key> {
    unb64(text)?.try_into().ok()
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

// ---------------------------------------------------------------------------------- ids

/// A group's id on the store: 16 random bytes, the same in every epoch.
pub type GroupId = [u8; 16];

/// A new random group id.
pub fn new_group_id(crypto: &dyn Crypto) -> GroupId {
    let mut id = [0; 16];
    crypto.random(&mut id);
    id
}

/// A new random write token for this device.
pub fn new_token(crypto: &dyn Crypto) -> Key {
    let mut token = [0; 32];
    crypto.random(&mut token);
    token
}

/// How a token is named to remove it, and in device records: its SHA-256, base64url.
pub fn token_hash(crypto: &dyn Crypto, token: &Key) -> String {
    b64(&crypto.sha256(token))
}

/// A new random file name: 22 characters of base64url, which the store accepts.
pub fn new_file_name(crypto: &dyn Crypto) -> String {
    let mut bytes = [0; 16];
    crypto.random(&mut bytes);
    b64(&bytes)
}

/// Whether the store accepts `name` as a file name: 1 to 64 of `A–Z a–z 0–9 - _`.
pub fn is_file_name(name: &str) -> bool {
    (1..=64).contains(&name.len())
        && name
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
}

// ---------------------------------------------------------------------------------- requests

fn request(method: Method, path: String) -> Request {
    Request {
        method,
        path,
        headers: Vec::new(),
        body: Vec::new(),
    }
}

impl Request {
    fn header(mut self, name: &str, value: String) -> Self {
        self.headers.push((name.to_string(), value));
        self
    }

    /// Sets the body and its SHA-256, which every request with a body carries.
    fn body(mut self, crypto: &dyn Crypto, body: Vec<u8>) -> Self {
        self.headers
            .push((BODY_HASH_HEADER.to_string(), hex(&crypto.sha256(&body))));
        self.body = body;
        self
    }

    fn json(self, crypto: &dyn Crypto, value: Value) -> Self {
        self.header("content-type", "application/json".into())
            .body(crypto, value.to_string().into_bytes())
    }
}

/// What a proof of work is for.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Purpose {
    Group,
    Pairing,
}

/// A group on the store and this device's write token for it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub id: GroupId,
    pub token: Key,
}

impl Group {
    fn path(&self, rest: &str) -> String {
        format!("v1/groups/{}{rest}", b64(&self.id))
    }

    fn request(&self, method: Method, rest: &str) -> Request {
        request(method, self.path(rest)).header(TOKEN_HEADER, b64(&self.token))
    }

    fn file(&self, method: Method, name: &str, rest: &str) -> Request {
        self.request(method, &format!("/files/{name}{rest}"))
    }

    /// `POST /v1/groups`: makes the group, with a solved group challenge. `tokens`: the hashes
    /// ([`token_hash`]) of the other tokens to let in with it, when the store lost it and this
    /// device makes it again; none for a new group.
    pub fn create(
        &self,
        crypto: &dyn Crypto,
        challenge: &str,
        nonce: u64,
        tokens: &[String],
    ) -> Request {
        let mut body = json!({"group": b64(&self.id), "token": b64(&self.token),
                              "challenge": challenge, "nonce": nonce});
        if !tokens.is_empty() {
            body["tokens"] = json!(tokens);
        }
        request(Method::Post, "v1/groups".into()).json(crypto, body)
    }

    /// `GET …/head`: the cheap check devices repeat.
    pub fn head(&self) -> Request {
        self.request(Method::Get, "/head")
    }

    /// `GET …/files?after=…`: files added after `cursor`, at most `limit` (`None`: the store's
    /// most). `bodies`: with the small ones' contents ([`FileList::bodies`]), which a store from
    /// before them leaves out.
    pub fn list(&self, after: u64, limit: Option<u32>, bodies: bool) -> Request {
        let limit = limit.map(|n| format!("&limit={n}")).unwrap_or_default();
        let bodies = if bodies { "&bodies=1" } else { "" };
        self.request(Method::Get, &format!("/files?after={after}{limit}{bodies}"))
    }

    /// `PUT …/files/{name}`: a file of up to [`INLINE_MAX`] bytes in the request.
    pub fn put_file(&self, crypto: &dyn Crypto, name: &str, body: Vec<u8>) -> Request {
        self.file(Method::Put, name, "").body(crypto, body)
    }

    /// `POST …/files/{name}/upload`: asks for an address to send a larger file to.
    pub fn upload_address(&self, crypto: &dyn Crypto, name: &str, size: u64) -> Request {
        self.file(Method::Post, name, "/upload")
            .json(crypto, json!({"size": size}))
    }

    /// `POST …/files/{name}/commit`: adds a file sent to an upload address.
    pub fn commit(&self, crypto: &dyn Crypto, name: &str, upload: &str) -> Request {
        self.file(Method::Post, name, "/commit")
            .json(crypto, json!({"upload": upload}))
    }

    /// `GET …/files/{name}`: answers with the file or where to fetch it ([`read_download`]).
    pub fn get_file(&self, name: &str) -> Request {
        self.file(Method::Get, name, "")
    }

    /// `DELETE …/files/{name}`.
    pub fn delete_file(&self, name: &str) -> Request {
        self.file(Method::Delete, name, "")
    }

    /// `POST …/tokens`: lets another device (or the recovery key) in with its own token.
    pub fn add_token(&self, crypto: &dyn Crypto, token: &Key) -> Request {
        self.request(Method::Post, "/tokens")
            .json(crypto, json!({"token": b64(token)}))
    }

    /// `DELETE …/tokens/{hash}`: shuts a device out (removing it, by the hash in its device
    /// record; or this device leaving, by [`token_hash`] of its own token). The group's last token
    /// going deletes the group.
    pub fn remove_token(&self, token_hash: &str) -> Request {
        self.request(Method::Delete, &format!("/tokens/{token_hash}"))
    }

    /// `POST …/tokens/keep`: takes every token off the group but this device's own, those
    /// whose hashes ([`token_hash`]) are named, and those the store keeps for being new
    /// ([`read_kept`]); with a token that goes, those it let in go too.
    pub fn keep_tokens(&self, crypto: &dyn Crypto, hashes: &[String]) -> Request {
        self.request(Method::Post, "/tokens/keep")
            .json(crypto, json!({"tokens": hashes}))
    }

    /// `DELETE /v1/groups/{id}`: the group's last device turned sync off.
    pub fn delete(&self) -> Request {
        self.request(Method::Delete, "")
    }
}

/// `GET /v1/challenge`: a proof-of-work puzzle for making a group or a pairing slot.
pub fn challenge(purpose: Purpose) -> Request {
    let purpose = match purpose {
        Purpose::Group => "group",
        Purpose::Pairing => "pairing",
    };
    request(Method::Get, format!("v1/challenge?for={purpose}"))
}

/// Headers the network stack sets itself from the request, and refuses to be given: an S3
/// address presigns `content-length`, which the body's length already sends.
const SET_BY_THE_NETWORK: [&str; 2] = ["content-length", "host"];

/// The [`CLIENT_HEADER`] for a request to `path`, from this device's `platform` as its device
/// record names it and the `release` it runs (`159.0.8154.112-1`, or the Chromium version alone
/// in a build that isn't a release): only on a request to the store, whose paths, relative to its
/// address, all start `v1/`, never one to an upload or download address elsewhere, absolute or
/// starting `//` (another host, once resolved). `None` too when either
/// has a character a header value can't carry plainly, so a request is never refused for it.
pub fn client_header(path: &str, platform: &str, release: &str) -> Option<(String, String)> {
    let fits = |s: &str, extra: &[u8]| {
        (1..=32).contains(&s.len())
            && s.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || extra.contains(&b))
    };
    if !path.starts_with("v1/") || !fits(platform, &[]) || !fits(release, b".-") {
        return None;
    }
    Some((CLIENT_HEADER.to_string(), format!("{platform}/{release}")))
}

/// Sends a file to an upload address: its headers, but for those the network stack sets, and no
/// token.
pub fn upload(address: &UploadAddress, body: Vec<u8>) -> Request {
    let headers = address
        .headers
        .iter()
        .filter(|(name, _)| {
            !SET_BY_THE_NETWORK
                .iter()
                .any(|n| name.eq_ignore_ascii_case(n))
        })
        .cloned()
        .collect();
    Request {
        method: Method::Put,
        path: address.url.clone(),
        headers,
        body,
    }
}

/// Fetches a file from where a download redirected to, without the token.
pub fn fetch(location: &str) -> Request {
    request(Method::Get, location.to_string())
}

/// A pairing slot's path; slot ids are 32 bytes.
fn slot_path(slot: &Key) -> String {
    format!("v1/pairing/{}", b64(slot))
}

/// `PUT /v1/pairing/{slot}`: writes the slot's message. Creating the slot needs a solved
/// pairing challenge; replacing its message doesn't.
pub fn put_slot(
    crypto: &dyn Crypto,
    slot: &Key,
    message: Vec<u8>,
    solved: Option<(&str, u64)>,
) -> Request {
    let mut r = request(Method::Put, slot_path(slot));
    if let Some((challenge, nonce)) = solved {
        r = r
            .header(CHALLENGE_HEADER, challenge.to_string())
            .header(NONCE_HEADER, nonce.to_string());
    }
    r.body(crypto, message)
}

/// `GET /v1/pairing/{slot}`.
pub fn get_slot(slot: &Key) -> Request {
    request(Method::Get, slot_path(slot))
}

/// `DELETE /v1/pairing/{slot}`: the device that read the last message clears the slot.
pub fn delete_slot(slot: &Key) -> Request {
    request(Method::Delete, slot_path(slot))
}

// ---------------------------------------------------------------------------------- answers

/// When the store answered, by its own clock (the `Date` header every HTTP server sends), in Unix
/// milliseconds; `None` without one.
pub fn read_time(r: &Response) -> Option<u64> {
    // "Tue, 22 Dec 2026 00:50:47 GMT"
    let (_, date) = r.header("date")?.trim().split_once(", ")?;
    let parts: Vec<&str> = date.split(' ').collect();
    let [day, month, year, time, "GMT"] = parts[..] else {
        return None;
    };
    const MONTHS: &str = "JanFebMarAprMayJunJulAugSepOctNovDec";
    let month = MONTHS
        .find(month)
        .filter(|at| month.len() == 3 && at % 3 == 0)? as u64
        / 3
        + 1;
    let number = |text: &str| {
        text.bytes()
            .all(|b| b.is_ascii_digit())
            .then(|| text.parse::<u64>().ok())?
    };
    let (day, year) = (number(day)?, number(year)?);
    let hms: Vec<u64> = time.split(':').map(number).collect::<Option<_>>()?;
    let [hour, minute, second] = hms[..] else {
        return None;
    };
    if !(1970..10_000).contains(&year) || !(1..=31).contains(&day) || hour > 23 || minute > 59 {
        return None;
    }
    // Days since 1970, counting years from March so that a leap day ends one.
    let (y, m) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let days = y * 365 + y / 4 - y / 100 + y / 400 + (153 * m + 2) / 5 + day - 1 - 719_468;
    Some((((days * 24 + hour) * 60 + minute) * 60 + second) * 1000)
}

/// A refusal or an unreachable store, for any answer that isn't a 2xx.
fn failure(r: &Response) -> StoreError {
    let code = serde_json::from_slice::<Value>(&r.body)
        .ok()
        .and_then(|v| v.get("error")?.as_str().map(Code::parse));
    // Only the store's own JSON errors are refusals; anything else in front of it means it
    // can't be reached right now.
    match code {
        Some(code) if (400..600).contains(&r.status) => StoreError::Refused {
            status: r.status,
            code,
            retry_after: r.header("retry-after").and_then(|v| v.trim().parse().ok()),
        },
        _ => StoreError::Unreachable,
    }
}

fn success(r: &Response) -> Result<(), StoreError> {
    if (200..300).contains(&r.status) {
        Ok(())
    } else {
        Err(failure(r))
    }
}

fn json_body(r: &Response) -> Result<Value, StoreError> {
    success(r)?;
    serde_json::from_slice(&r.body).map_err(|_| StoreError::Unexpected("not JSON"))
}

fn u64_field(v: &Value, name: &'static str) -> Result<u64, StoreError> {
    v[name].as_u64().ok_or(StoreError::Unexpected(name))
}

fn str_field<'a>(v: &'a Value, name: &'static str) -> Result<&'a str, StoreError> {
    v[name].as_str().ok_or(StoreError::Unexpected(name))
}

/// A challenge to solve with [`solve`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Challenge {
    pub challenge: String,
    pub difficulty: u32,
    /// Unix seconds.
    pub expires: u64,
}

/// The most leading zero bits a challenge may ask for: billions of hashes at most, where every
/// bit more doubles the work. A store that asks more is broken, or wants the device to hang.
pub const MAX_DIFFICULTY: u32 = 32;

pub fn read_challenge(r: &Response) -> Result<Challenge, StoreError> {
    let v = json_body(r)?;
    let difficulty = u64_field(&v, "difficulty")?;
    if difficulty > u64::from(MAX_DIFFICULTY) {
        return Err(StoreError::Unexpected("difficulty"));
    }
    Ok(Challenge {
        challenge: str_field(&v, "challenge")?.to_string(),
        difficulty: difficulty as u32,
        expires: u64_field(&v, "expires")?,
    })
}

/// The leading zero bits of SHA-256(challenge ‖ nonce as 8 bytes big-endian).
fn work(crypto: &dyn Crypto, challenge: &[u8], nonce: u64) -> u32 {
    let hash = crypto.sha256(&[challenge, &nonce.to_be_bytes()].concat());
    let mut bits = 0;
    for byte in hash {
        bits += byte.leading_zeros();
        if byte != 0 {
            break;
        }
    }
    bits
}

/// Finds a nonce that solves a challenge: one whose hash with the challenge's bytes starts with
/// `difficulty` zero bits. A few seconds on a phone for a group; run it off the main thread.
/// `None` when the challenge isn't base64url.
pub fn solve(crypto: &dyn Crypto, challenge: &Challenge) -> Option<u64> {
    let bytes = unb64(&challenge.challenge)?;
    (0..u64::MAX).find(|&nonce| work(crypto, &bytes, nonce) >= challenge.difficulty)
}

/// Any answer that only says "done": 200, 201 or 204.
pub fn read_done(r: &Response) -> Result<(), StoreError> {
    success(r)
}

/// `POST …/tokens/keep`'s answer: in how many seconds keeping the same tokens would take
/// more off (a token kept for being new grows old), or `None` when it wouldn't. A store from
/// before this call refuses it as `not_found` or `method_not_allowed` ([`is_unsupported`]).
pub fn read_kept(r: &Response) -> Result<Option<u64>, StoreError> {
    let v = json_body(r)?;
    match v.get("again_after") {
        None | Some(Value::Null) => Ok(None),
        Some(again) => Ok(Some(
            again
                .as_u64()
                .ok_or(StoreError::Unexpected("again_after"))?,
        )),
    }
}

/// Whether the store doesn't have the call at all: one from before it.
pub fn is_unsupported(err: &StoreError) -> bool {
    matches!(err.code(), Some(Code::NotFound | Code::MethodNotAllowed))
}

/// `GET …/head`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Head {
    /// The newest file's cursor; 0 for none.
    pub cursor: u64,
    pub bytes: u64,
    pub max_bytes: u64,
    /// Which creation of the group this is: another one than a device read means the store
    /// lost the group and a device made it again. `None` from a store from before it.
    pub incarnation: Option<String>,
}

pub fn read_head(r: &Response) -> Result<Head, StoreError> {
    let v = json_body(r)?;
    Ok(Head {
        cursor: u64_field(&v, "cursor")?,
        bytes: u64_field(&v, "bytes")?,
        max_bytes: u64_field(&v, "max_bytes")?,
        incarnation: v["incarnation"].as_str().map(str::to_string),
    })
}

/// `POST /v1/groups`' answer: the group's incarnation (`None` from a store from before it).
pub fn read_created(r: &Response) -> Result<Option<String>, StoreError> {
    let v = json_body(r)?;
    Ok(v["incarnation"].as_str().map(str::to_string))
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileEntry {
    pub name: String,
    pub cursor: u64,
    pub size: u64,
}

/// A page of the file list, in cursor order. When `more` is set, list again after the last
/// cursor. `bodies` has the files the store sent with the list, by name: those need no download.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct FileList {
    pub files: Vec<FileEntry>,
    pub more: bool,
    pub bodies: BTreeMap<String, Vec<u8>>,
}

pub fn read_list(r: &Response) -> Result<FileList, StoreError> {
    let v = json_body(r)?;
    let mut bodies = BTreeMap::new();
    let files = v["files"]
        .as_array()
        .ok_or(StoreError::Unexpected("files"))?
        .iter()
        .map(|f| {
            let entry = FileEntry {
                name: str_field(f, "name")?.to_string(),
                cursor: u64_field(f, "cursor")?,
                size: u64_field(f, "size")?,
            };
            if let Some(body) = f.get("body") {
                let bytes = body
                    .as_str()
                    .and_then(unb64)
                    .ok_or(StoreError::Unexpected("body"))?;
                bodies.insert(entry.name.clone(), bytes);
            }
            Ok(entry)
        })
        .collect::<Result<_, StoreError>>()?;
    Ok(FileList {
        files,
        more: v["more"].as_bool().ok_or(StoreError::Unexpected("more"))?,
        bodies,
    })
}

/// The cursor of a file just added (`PUT` a file, or commit an upload). Sending the same file
/// again answers with its cursor too.
pub fn read_cursor(r: &Response) -> Result<u64, StoreError> {
    u64_field(&json_body(r)?, "cursor")
}

/// The cursor a `file_exists` refusal gives: where the file already listed under the name is.
/// `None` from a store that doesn't say.
pub fn existing_cursor(r: &Response) -> Option<u64> {
    let v: Value = serde_json::from_slice(&r.body).ok()?;
    (v.get("error")?.as_str()? == "file_exists")
        .then(|| v.get("cursor")?.as_u64())
        .flatten()
}

/// Where to send a large file, for [`upload`] and then [`Group::commit`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UploadAddress {
    pub upload: String,
    pub url: String,
    pub headers: Vec<(String, String)>,
    pub expires: u64,
}

pub fn read_upload_address(r: &Response) -> Result<UploadAddress, StoreError> {
    let v = json_body(r)?;
    let headers = v["headers"]
        .as_object()
        .ok_or(StoreError::Unexpected("headers"))?
        .iter()
        .map(|(name, value)| {
            value
                .as_str()
                .map(|value| (name.clone(), value.to_string()))
                .ok_or(StoreError::Unexpected("headers"))
        })
        .collect::<Result<_, _>>()?;
    Ok(UploadAddress {
        upload: str_field(&v, "upload")?.to_string(),
        url: str_field(&v, "url")?.to_string(),
        headers,
        expires: u64_field(&v, "expires")?,
    })
}

/// A file download's answer.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Download {
    /// The file itself.
    File(Vec<u8>),
    /// Fetch it here with [`fetch`], without the token.
    Fetch(String),
}

pub fn read_download(r: &Response) -> Result<Download, StoreError> {
    if r.status == 307 {
        return r
            .header("location")
            .map(|l| Download::Fetch(l.to_string()))
            .ok_or(StoreError::Unexpected("location"));
    }
    if r.status == 200 {
        return Ok(Download::File(r.body.clone()));
    }
    success(r)?;
    Err(StoreError::Unexpected("download status"))
}

/// A downloaded or fetched file, checked against the size its list gave: a body cut off on the
/// way (the connection dropped after the headers) came with a success status, but is no answer.
pub fn whole(bytes: Vec<u8>, size: u64) -> Result<Vec<u8>, StoreError> {
    if bytes.len() as u64 == size {
        Ok(bytes)
    } else {
        Err(StoreError::Unreachable)
    }
}

/// Whether a file's own address (where a download redirected) answered that it isn't there: it
/// was deleted after the redirect. Only a 404: anything else from it is no answer.
pub fn is_gone(r: &Response) -> bool {
    r.status == 404
}

/// The bytes of an answer that is just the content: a fetched file, a pairing slot's message.
pub fn read_bytes(r: &Response) -> Result<Vec<u8>, StoreError> {
    success(r)?;
    Ok(r.body.clone())
}

#[cfg(test)]
mod tests {
    use super::super::crypto::fake::FakeCrypto;
    use super::*;

    fn answer(status: u16, body: &str) -> Response {
        Response {
            status,
            headers: vec![],
            body: body.as_bytes().to_vec(),
        }
    }

    fn group() -> Group {
        Group {
            id: [1; 16],
            token: [2; 32],
        }
    }

    fn header<'a>(r: &'a Request, name: &str) -> Option<&'a str> {
        r.headers
            .iter()
            .find(|(n, _)| n == name)
            .map(|(_, v)| v.as_str())
    }

    #[test]
    fn a_key_or_a_tokens_hash_is_32_bytes() {
        assert_eq!(key_from(&b64(&[7; 32])), Some([7; 32]));
        for bad in [&b64(&[7; 31]), &b64(&[7; 33]), "", "../../groups/x"] {
            assert_eq!(key_from(bad), None, "{bad}");
        }
    }

    #[test]
    fn the_client_header_goes_to_the_store_only_and_only_plain() {
        assert_eq!(
            client_header("v1/groups/g/head", "macos", "159.0.8154.112-1"),
            Some((CLIENT_HEADER.into(), "macos/159.0.8154.112-1".into()))
        );
        // An upload address relative to the store's goes to the store too.
        assert!(client_header("v1/groups/g/files/f", "android", "159.0.8154.112").is_some());
        for (path, platform, release) in [
            ("https://s3.example/x?sig=1", "macos", "159.0.8154.112-1"),
            ("//cdn.example/v1/x", "macos", "159.0.8154.112-1"),
            ("/v1/groups/g/head", "macos", "159.0.8154.112-1"),
            ("v1/groups/g/head", "", "159.0.8154.112-1"),
            ("v1/groups/g/head", "macos", ""),
            ("v1/groups/g/head", "macOS", "159.0.8154.112-1"),
            ("v1/groups/g/head", "macos", "159.0 beta"),
            ("v1/groups/g/head", "macos", "1\r\nx-sync-token: 1"),
            ("v1/groups/g/head", "macos", &"1".repeat(33)),
        ] {
            assert_eq!(
                client_header(path, platform, release),
                None,
                "{platform}/{release}"
            );
        }
    }

    #[test]
    fn only_a_404_from_a_files_address_says_it_is_gone() {
        assert!(is_gone(&answer(
            404,
            "<Error><Code>NoSuchKey</Code></Error>"
        )));
        for status in [0, 200, 403, 500] {
            assert!(!is_gone(&answer(status, "")), "{status}");
        }
    }

    #[test]
    fn b64_matches_the_rfc_and_round_trips() {
        // RFC 4648 §10, unpadded, with the url-safe alphabet.
        for (plain, encoded) in [
            ("", ""),
            ("f", "Zg"),
            ("fo", "Zm8"),
            ("foo", "Zm9v"),
            ("foob", "Zm9vYg"),
            ("fooba", "Zm9vYmE"),
            ("foobar", "Zm9vYmFy"),
        ] {
            assert_eq!(b64(plain.as_bytes()), encoded);
            assert_eq!(unb64(encoded).unwrap(), plain.as_bytes());
        }
        assert_eq!(b64(&[0xfb, 0xff]), "-_8");
        assert_eq!(unb64("-_8").unwrap(), [0xfb, 0xff]);
        let all: Vec<u8> = (0..=255).collect();
        assert_eq!(unb64(&b64(&all)).unwrap(), all);
    }

    #[test]
    fn unb64_refuses_other_spellings() {
        assert_eq!(unb64("Zm9="), None);
        assert_eq!(unb64("Zm+v"), None);
        assert_eq!(unb64("Z"), None);
        // "Zh" has bits set past the one byte it holds.
        assert_eq!(unb64("Zh"), None);
    }

    #[test]
    fn group_requests_carry_the_token_and_their_paths() {
        let c = FakeCrypto::default();
        let g = group();
        let id = b64(&[1; 16]);
        let cases = [
            (g.head(), Method::Get, format!("v1/groups/{id}/head")),
            (
                g.list(7, None, true),
                Method::Get,
                format!("v1/groups/{id}/files?after=7&bodies=1"),
            ),
            (
                g.list(0, Some(50), true),
                Method::Get,
                format!("v1/groups/{id}/files?after=0&limit=50&bodies=1"),
            ),
            (
                g.put_file(&c, "n", vec![1]),
                Method::Put,
                format!("v1/groups/{id}/files/n"),
            ),
            (
                g.upload_address(&c, "n", 9),
                Method::Post,
                format!("v1/groups/{id}/files/n/upload"),
            ),
            (
                g.commit(&c, "n", "u"),
                Method::Post,
                format!("v1/groups/{id}/files/n/commit"),
            ),
            (
                g.get_file("n"),
                Method::Get,
                format!("v1/groups/{id}/files/n"),
            ),
            (
                g.delete_file("n"),
                Method::Delete,
                format!("v1/groups/{id}/files/n"),
            ),
            (
                g.add_token(&c, &[3; 32]),
                Method::Post,
                format!("v1/groups/{id}/tokens"),
            ),
            (
                g.remove_token(&token_hash(&c, &[3; 32])),
                Method::Delete,
                format!("v1/groups/{id}/tokens/{}", token_hash(&c, &[3; 32])),
            ),
            (
                g.keep_tokens(&c, &[]),
                Method::Post,
                format!("v1/groups/{id}/tokens/keep"),
            ),
            (g.delete(), Method::Delete, format!("v1/groups/{id}")),
        ];
        for (r, method, path) in cases {
            assert_eq!((r.method, &r.path), (method, &path));
            assert_eq!(
                header(&r, TOKEN_HEADER),
                Some(b64(&[2; 32]).as_str()),
                "{path}"
            );
        }
    }

    #[test]
    fn bodies_carry_their_hash_and_json_bodies_their_type() {
        let c = FakeCrypto::default();
        let g = group();
        let r = g.put_file(&c, "n", vec![1, 2, 3]);
        assert_eq!(r.body, [1, 2, 3]);
        assert_eq!(
            header(&r, BODY_HASH_HEADER),
            Some(hex(&c.sha256(&[1, 2, 3])).as_str())
        );
        assert_eq!(header(&r, "content-type"), None);

        let r = g.commit(&c, "n", "up");
        let body: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(body, json!({"upload": "up"}));
        assert_eq!(header(&r, "content-type"), Some("application/json"));
        assert_eq!(
            header(&r, BODY_HASH_HEADER),
            Some(hex(&c.sha256(&r.body)).as_str())
        );

        let body: Value = serde_json::from_slice(&g.upload_address(&c, "n", 9).body).unwrap();
        assert_eq!(body, json!({"size": 9}));
        let body: Value = serde_json::from_slice(&g.add_token(&c, &[3; 32]).body).unwrap();
        assert_eq!(body, json!({"token": b64(&[3; 32])}));
        let keep = g.keep_tokens(&c, &["h1".into(), "h2".into()]);
        let body: Value = serde_json::from_slice(&keep.body).unwrap();
        assert_eq!(body, json!({"tokens": ["h1", "h2"]}));
        assert!(g.head().body.is_empty());
        assert_eq!(header(&g.head(), BODY_HASH_HEADER), None);
    }

    #[test]
    fn keeping_tokens_answers_when_to_keep_them_again_and_old_stores_dont_have_it() {
        let ok = |body: &str| read_kept(&answer(200, body));
        assert_eq!(ok(r#"{"removed": 2}"#), Ok(None));
        assert_eq!(ok(r#"{"removed": 0, "again_after": null}"#), Ok(None));
        assert_eq!(ok(r#"{"removed": 1, "again_after": 60}"#), Ok(Some(60)));
        assert_eq!(
            ok(r#"{"again_after": "soon"}"#),
            Err(StoreError::Unexpected("again_after"))
        );
        for (status, code, unsupported) in [
            (405, "method_not_allowed", true),
            (404, "not_found", true),
            (503, "busy", false),
            (403, "wrong_token", false),
        ] {
            let body = format!(r#"{{"error": "{code}"}}"#);
            let err = read_kept(&answer(status, &body)).unwrap_err();
            assert_eq!(is_unsupported(&err), unsupported, "{code}");
        }
        assert!(!is_unsupported(&StoreError::Unreachable));
    }

    #[test]
    fn creating_a_group_sends_its_id_token_and_solution_without_a_token_header() {
        let c = FakeCrypto::default();
        let r = group().create(&c, "chal", 42, &[]);
        assert_eq!((r.method, r.path.as_str()), (Method::Post, "v1/groups"));
        assert_eq!(header(&r, TOKEN_HEADER), None);
        let body: Value = serde_json::from_slice(&r.body).unwrap();
        assert_eq!(
            body,
            json!({"group": b64(&[1; 16]), "token": b64(&[2; 32]), "challenge": "chal", "nonce": 42})
        );
        // Made again: with the other tokens to let in.
        let again = group().create(&c, "chal", 42, &["h1".into(), "h2".into()]);
        let body: Value = serde_json::from_slice(&again.body).unwrap();
        assert_eq!(body["tokens"], json!(["h1", "h2"]));
        assert_eq!(
            read_created(&answer(201, r#"{"incarnation": "AAEC"}"#)),
            Ok(Some("AAEC".into()))
        );
        assert_eq!(read_created(&answer(201, "{}")), Ok(None));
        assert!(read_created(&answer(409, r#"{"error": "group_exists"}"#)).is_err());
    }

    #[test]
    fn challenges_uploads_fetches_and_slots() {
        let c = FakeCrypto::default();
        assert_eq!(challenge(Purpose::Group).path, "v1/challenge?for=group");
        assert_eq!(challenge(Purpose::Pairing).path, "v1/challenge?for=pairing");

        let address = UploadAddress {
            upload: "u".into(),
            url: "https://s3.example/x?sig=1".into(),
            headers: vec![("content-length".into(), "3".into())],
            expires: 9,
        };
        let r = upload(&address, vec![1, 2, 3]);
        assert_eq!(
            (r.method, r.path.as_str()),
            (Method::Put, "https://s3.example/x?sig=1")
        );
        // The network stack sets these itself, and refuses a request that has them.
        assert!(r.headers.is_empty());
        let address = UploadAddress {
            headers: vec![
                ("Content-Length".into(), "3".into()),
                ("HOST".into(), "s3.example".into()),
                ("x-amz-acl".into(), "private".into()),
            ],
            ..address
        };
        assert_eq!(
            upload(&address, vec![1, 2, 3]).headers,
            [("x-amz-acl".to_string(), "private".to_string())]
        );

        let r = fetch("https://s3.example/y");
        assert_eq!(
            (r.method, r.path.as_str(), r.headers.len()),
            (Method::Get, "https://s3.example/y", 0)
        );

        let slot = [5; 32];
        let path = format!("v1/pairing/{}", b64(&slot));
        let r = put_slot(&c, &slot, vec![7], Some(("chal", 3)));
        assert_eq!((r.method, &r.path), (Method::Put, &path));
        assert_eq!(header(&r, CHALLENGE_HEADER), Some("chal"));
        assert_eq!(header(&r, NONCE_HEADER), Some("3"));
        assert!(header(&r, BODY_HASH_HEADER).is_some());
        let r = put_slot(&c, &slot, vec![7], None);
        assert_eq!(header(&r, CHALLENGE_HEADER), None);
        assert_eq!(
            (get_slot(&slot).method, get_slot(&slot).path),
            (Method::Get, path.clone())
        );
        assert_eq!(delete_slot(&slot).method, Method::Delete);
        assert_eq!(Method::Delete.as_str(), "DELETE");
        assert_eq!(Method::Post.as_str(), "POST");
        assert_eq!(Method::Put.as_str(), "PUT");
        assert_eq!(Method::Get.as_str(), "GET");
    }

    #[test]
    fn ids_and_file_names() {
        let c = FakeCrypto::default();
        assert_ne!(new_token(&c), new_token(&c));
        assert_eq!(token_hash(&c, &[1; 32]), b64(&c.sha256(&[1; 32])));
        assert_ne!(new_group_id(&c), new_group_id(&c));
        let name = new_file_name(&c);
        assert_eq!(name.len(), 22);
        assert!(is_file_name(&name));
        assert!(is_file_name(&"a".repeat(64)));
        assert!(!is_file_name(&"a".repeat(65)));
        assert!(!is_file_name(""));
        assert!(!is_file_name("a.b"));
    }

    #[test]
    fn every_code_parses_and_unknown_ones_are_kept() {
        for (name, code) in Code::NAMED {
            assert_eq!(Code::parse(name), code);
        }
        assert_eq!(Code::parse("new_thing"), Code::Other("new_thing".into()));
        assert_eq!(Code::parse("group_full"), Code::GroupFull);
        assert!(Code::RateLimited.is_temporary());
        assert!(!Code::WrongToken.is_temporary());
        assert!(Code::ChallengeSpent.needs_new_challenge());
        assert!(!Code::NoGroup.needs_new_challenge());
    }

    #[test]
    fn refusals_carry_their_code_and_retry_after() {
        let mut r = answer(429, r#"{"error": "rate_limited"}"#);
        r.headers.push(("Retry-After".into(), " 120 ".into()));
        let err = read_head(&r).unwrap_err();
        assert_eq!(
            err,
            StoreError::Refused {
                status: 429,
                code: Code::RateLimited,
                retry_after: Some(120)
            }
        );
        assert_eq!(err.code(), Some(&Code::RateLimited));
        assert_eq!(
            read_head(&answer(403, r#"{"error": "wrong_token"}"#))
                .unwrap_err()
                .code(),
            Some(&Code::WrongToken)
        );
        assert_eq!(
            read_done(&answer(404, r#"{"error": "no_group"}"#))
                .unwrap_err()
                .code(),
            Some(&Code::NoGroup)
        );
    }

    #[test]
    fn a_file_that_exists_says_where() {
        let exists = answer(409, r#"{"error":"file_exists","cursor":7}"#);
        assert_eq!(existing_cursor(&exists), Some(7));
        // A store from before it said so, another refusal, or not JSON.
        for (status, body) in [
            (409, r#"{"error":"file_exists"}"#),
            (409, r#"{"error":"group_exists","cursor":7}"#),
            (409, r#"{"error":"file_exists","cursor":"7"}"#),
            (409, "oops"),
        ] {
            assert_eq!(existing_cursor(&answer(status, body)), None, "{body}");
        }
    }

    #[test]
    fn answers_not_from_the_store_mean_it_cannot_be_reached() {
        for r in [
            answer(403, "<html>Forbidden</html>"),
            answer(502, ""),
            answer(429, r#"{"message": "slow down"}"#),
            answer(302, r#"{"error": "x"}"#),
            answer(0, ""),
        ] {
            assert_eq!(read_head(&r), Err(StoreError::Unreachable), "{r:?}");
            assert_eq!(StoreError::Unreachable.code(), None);
        }
    }

    #[test]
    fn reads_challenge_head_list_cursor_and_upload_address() {
        assert_eq!(
            read_challenge(&answer(
                200,
                r#"{"challenge": "abc", "difficulty": 22, "expires": 99}"#
            )),
            Ok(Challenge {
                challenge: "abc".into(),
                difficulty: 22,
                expires: 99
            })
        );
        assert_eq!(
            read_head(&answer(
                200,
                r#"{"cursor": 3, "bytes": 10, "max_bytes": 50}"#
            )),
            Ok(Head {
                cursor: 3,
                bytes: 10,
                max_bytes: 50,
                incarnation: None,
            })
        );
        assert_eq!(
            read_head(&answer(
                200,
                r#"{"cursor": 3, "bytes": 10, "max_bytes": 50, "incarnation": "AAEC"}"#
            ))
            .map(|h| h.incarnation),
            Ok(Some("AAEC".into()))
        );
        assert_eq!(
            read_list(&answer(
                200,
                r#"{"files": [{"name": "a", "cursor": 1, "size": 5}], "more": true}"#
            )),
            Ok(FileList {
                files: vec![FileEntry {
                    name: "a".into(),
                    cursor: 1,
                    size: 5
                }],
                more: true,
                bodies: BTreeMap::new(),
            })
        );
        // A small file's body comes with the list; one that isn't base64url isn't a list.
        assert_eq!(
            read_list(&answer(
                200,
                r#"{"files": [{"name": "a", "cursor": 1, "size": 3, "body": "Zm9v"},
                              {"name": "b", "cursor": 2, "size": 9}], "more": false}"#
            ))
            .map(|l| l.bodies),
            Ok([("a".to_string(), b"foo".to_vec())].into())
        );
        assert_eq!(
            read_list(&answer(
                200,
                r#"{"files": [{"name": "a", "cursor": 1, "size": 3, "body": "Zm9="}], "more": false}"#
            )),
            Err(StoreError::Unexpected("body"))
        );
        assert_eq!(read_cursor(&answer(201, r#"{"cursor": 4}"#)), Ok(4));
        assert_eq!(read_cursor(&answer(200, r#"{"cursor": 4}"#)), Ok(4));
        assert_eq!(
            read_upload_address(&answer(
                200,
                r#"{"upload": "u", "url": "uploads/t", "headers": {"x-a": "1"}, "expires": 5}"#
            )),
            Ok(UploadAddress {
                upload: "u".into(),
                url: "uploads/t".into(),
                headers: vec![("x-a".into(), "1".into())],
                expires: 5
            })
        );
        assert_eq!(read_done(&answer(204, "")), Ok(()));
        assert_eq!(read_done(&answer(201, "{}")), Ok(()));
    }

    #[test]
    fn malformed_successes_are_unexpected() {
        assert_eq!(
            read_head(&answer(200, "nope")),
            Err(StoreError::Unexpected("not JSON"))
        );
        assert_eq!(
            read_head(&answer(200, r#"{"cursor": 1, "bytes": 1}"#)),
            Err(StoreError::Unexpected("max_bytes"))
        );
        assert_eq!(
            read_challenge(&answer(200, r#"{"difficulty": 1, "expires": 1}"#)),
            Err(StoreError::Unexpected("challenge"))
        );
        assert_eq!(
            read_challenge(&answer(
                200,
                r#"{"challenge": "a", "difficulty": 4294967296, "expires": 1}"#
            )),
            Err(StoreError::Unexpected("difficulty"))
        );
        // More work than a device can do: a store that asks it is broken or hostile.
        assert_eq!(
            read_challenge(&answer(
                200,
                r#"{"challenge": "a", "difficulty": 33, "expires": 1}"#
            )),
            Err(StoreError::Unexpected("difficulty"))
        );
        assert_eq!(
            read_challenge(&answer(
                200,
                r#"{"challenge": "a", "difficulty": 32, "expires": 1}"#
            ))
            .map(|c| c.difficulty),
            Ok(32)
        );
        assert_eq!(
            read_list(&answer(200, r#"{"more": false}"#)),
            Err(StoreError::Unexpected("files"))
        );
        assert_eq!(
            read_list(&answer(
                200,
                r#"{"files": [{"name": "a", "cursor": 1}], "more": false}"#
            )),
            Err(StoreError::Unexpected("size"))
        );
        assert_eq!(
            read_list(&answer(200, r#"{"files": []}"#)),
            Err(StoreError::Unexpected("more"))
        );
        assert_eq!(
            read_upload_address(&answer(200, r#"{"upload": "u", "url": "x", "expires": 5}"#)),
            Err(StoreError::Unexpected("headers"))
        );
        assert_eq!(
            read_upload_address(&answer(
                200,
                r#"{"upload": "u", "url": "x", "headers": {"a": 1}, "expires": 5}"#
            )),
            Err(StoreError::Unexpected("headers"))
        );
    }

    #[test]
    fn downloads_are_the_file_or_where_to_fetch_it() {
        assert_eq!(
            read_download(&answer(200, "abc")),
            Ok(Download::File(b"abc".to_vec()))
        );
        let mut redirect = answer(307, "");
        redirect
            .headers
            .push(("Location".into(), "https://s3.example/f".into()));
        assert_eq!(
            read_download(&redirect),
            Ok(Download::Fetch("https://s3.example/f".into()))
        );
        assert_eq!(
            read_download(&answer(307, "")),
            Err(StoreError::Unexpected("location"))
        );
        assert_eq!(
            read_download(&answer(204, "")),
            Err(StoreError::Unexpected("download status"))
        );
        assert_eq!(
            read_download(&answer(404, r#"{"error": "no_file"}"#))
                .unwrap_err()
                .code(),
            Some(&Code::NoFile)
        );
        assert_eq!(read_bytes(&answer(200, "msg")), Ok(b"msg".to_vec()));
        // A file is whole only at the size its list gave; one cut off on the way is no answer.
        assert_eq!(whole(b"abc".to_vec(), 3), Ok(b"abc".to_vec()));
        assert_eq!(whole(vec![], 0), Ok(vec![]));
        assert_eq!(whole(vec![], 3), Err(StoreError::Unreachable));
        assert_eq!(whole(b"ab".to_vec(), 3), Err(StoreError::Unreachable));
        assert_eq!(whole(b"abcd".to_vec(), 3), Err(StoreError::Unreachable));
        assert_eq!(read_bytes(&answer(500, "")), Err(StoreError::Unreachable));
    }

    #[test]
    fn solve_finds_a_nonce_with_enough_zero_bits() {
        let c = FakeCrypto::default();
        let challenge = Challenge {
            challenge: b64(&[9; 43]),
            difficulty: 10,
            expires: 0,
        };
        let nonce = solve(&c, &challenge).unwrap();
        assert!(work(&c, &[9; 43], nonce) >= 10);
        assert!(nonce == 0 || work(&c, &[9; 43], nonce - 1) < 10);
        let easy = Challenge {
            difficulty: 0,
            ..challenge.clone()
        };
        assert_eq!(solve(&c, &easy), Some(0));
        let bad = Challenge {
            challenge: "not base64!".into(),
            ..challenge
        };
        assert_eq!(solve(&c, &bad), None);
    }

    #[test]
    fn the_stores_time_is_read_from_its_date_header() {
        let at = |date: &str| {
            read_time(&Response {
                headers: vec![("date".into(), date.into())],
                ..answer(200, "")
            })
        };
        assert_eq!(at("Thu, 01 Jan 1970 00:00:00 GMT"), Some(0));
        assert_eq!(at("Tue, 22 Dec 2026 00:50:47 GMT"), Some(1_797_900_647_000));
        // Leap days, and the days around them.
        assert_eq!(at("Thu, 29 Feb 2024 23:59:59 GMT"), Some(1_709_251_199_000));
        assert_eq!(at("Fri, 01 Mar 2024 00:00:00 GMT"), Some(1_709_251_200_000));
        assert_eq!(at("Mon, 01 Mar 2100 00:00:00 GMT"), Some(4_107_542_400_000));
        for bad in [
            "",
            "Tue, 22 Dec 2026 00:50:47",
            "Tue, 22 Dec 2026 00:50:47 CET",
            "Tue, 22 Foo 2026 00:50:47 GMT",
            "Tue, 22 anF 2026 00:50:47 GMT",
            "Tue, +2 Dec 2026 00:50:47 GMT",
            "Tue, 22 Dec 1969 00:50:47 GMT",
            "Tue, 22 Dec 10000 00:50:47 GMT",
            "Tue, 0 Dec 2026 00:50:47 GMT",
            "Tue, 32 Dec 2026 00:50:47 GMT",
            "Tue, 22 Dec 2026 24:50:47 GMT",
            "Tue, 22 Dec 2026 00:60:47 GMT",
            "Tue, 22 Dec 2026 00:50 GMT",
        ] {
            assert_eq!(at(bad), None, "{bad}");
        }
        assert_eq!(read_time(&answer(200, "")), None);
    }
}

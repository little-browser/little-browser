// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A sync store in memory, for tests: just enough of its protocol (`server/sync-store/README.md`)
//! for a group's devices to check, let others in and leave.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use super::crypto::fake::FakeCrypto;
use super::crypto::Key;
use super::store::{b64, token_hash, Group, Method, Request, Response};

/// Just enough of the sync store's protocol, in memory.
#[derive(Default)]
pub(crate) struct FakeStore {
    pub(crate) groups: BTreeMap<String, FakeGroup>,
    /// Files larger than this are refused inline (0: no limit).
    pub(crate) inline_max: usize,
    /// Downloads answer with a redirect.
    pub(crate) redirect: bool,
    /// Files per list page (0: all).
    pub(crate) page: usize,
    /// Lists carry each file's body, as the store does for its small files.
    pub(crate) bodies: bool,
    /// Answers the next request with this instead.
    pub(crate) inject: Option<Response>,
    /// Headers an upload address asks for, as a presigned S3 address does.
    pub(crate) address_headers: Vec<(String, String)>,
    /// A group's most bytes, as `max_bytes` (0: no limit).
    pub(crate) max_bytes: usize,
    /// `POST …/tokens/keep`: refused as a store from before it does (`method_not_allowed`).
    pub(crate) no_keep: bool,
    /// … or answered with this `again_after`.
    pub(crate) keep_again_after: Option<u64>,
    /// Answers as a store from before `file_exists` said where the file is.
    pub(crate) old: bool,
    pub(crate) uploads: BTreeMap<String, Vec<u8>>,
    pub(crate) requests: Vec<String>,
    /// The bodies of `POST /v1/groups`, in order.
    pub(crate) created: Vec<Value>,
    /// How many groups were made: each one's incarnation.
    pub(crate) made: u64,
}

#[derive(Default)]
pub(crate) struct FakeGroup {
    pub(crate) tokens: BTreeSet<String>,
    /// Tokens let in by hash, with the group made again.
    pub(crate) hashes: BTreeSet<String>,
    pub(crate) files: Vec<(String, u64, Vec<u8>)>,
    pub(crate) cursor: u64,
    pub(crate) incarnation: u64,
}

pub(crate) fn json_answer(status: u16, v: Value) -> Response {
    Response {
        status,
        headers: vec![],
        body: v.to_string().into_bytes(),
    }
}

pub(crate) fn refuse(status: u16, code: &str) -> Response {
    json_answer(status, json!({"error": code}))
}

/// The most tokens a group has, and the most `tokens/keep` lists, as the store's defaults.
const GROUP_TOKENS: usize = 16;
const KEEP_TOKENS: usize = 64;

/// Whether every item of `body`'s list `name` (none when missing) is a hash as the store reads
/// them: one that isn't refuses the whole call.
fn all_hashes(body: &Value, name: &str) -> bool {
    body[name].as_array().into_iter().flatten().all(|h| {
        h.as_str()
            .and_then(super::store::unb64)
            .is_some_and(|hash| hash.len() == 32)
    })
}

/// A group's incarnation as the store gives it.
fn g_incarnation(n: u64) -> String {
    b64(&n.to_be_bytes())
}

impl FakeStore {
    fn token(r: &Request) -> String {
        r.headers
            .iter()
            .find(|(n, _)| n == "x-sync-token")
            .map(|(_, v)| v.clone())
            .unwrap_or_default()
    }

    fn add(group: &mut FakeGroup, name: &str, body: Vec<u8>) -> u64 {
        if let Some((_, cursor, _)) = group.files.iter().find(|(n, _, _)| n == name) {
            return *cursor;
        }
        group.cursor += 1;
        group.files.push((name.to_string(), group.cursor, body));
        group.cursor
    }

    /// Whether an upload of `size` more bytes is refused with `group_full`.
    fn full(group: &FakeGroup, max_bytes: usize, size: usize) -> bool {
        max_bytes > 0
            && group.files.iter().map(|(_, _, b)| b.len()).sum::<usize>() + size > max_bytes
    }

    pub(crate) fn answer(&mut self, r: &Request) -> Response {
        self.requests
            .push(format!("{} {}", r.method.as_str(), r.path));
        if let Some(injected) = self.inject.take() {
            return injected;
        }
        let path = r.path.clone();
        let (path, query) = path.split_once('?').unwrap_or((&path, ""));
        let parts: Vec<&str> = path.split('/').collect();
        let body: Value = serde_json::from_slice(&r.body).unwrap_or(Value::Null);
        match (r.method, parts.as_slice()) {
            (Method::Get, ["v1", "challenge"]) => json_answer(
                200,
                json!({"challenge": b64(&[7; 43]), "difficulty": 2, "expires": 1}),
            ),
            (Method::Post, ["v1", "groups"]) => {
                self.created.push(body.clone());
                let id = body["group"].as_str().unwrap().to_string();
                if !all_hashes(&body, "tokens") {
                    return refuse(400, "bad_token");
                }
                if self.groups.contains_key(&id) {
                    return refuse(409, "group_exists");
                }
                self.made += 1;
                let mut g = FakeGroup {
                    incarnation: self.made,
                    ..FakeGroup::default()
                };
                g.tokens.insert(body["token"].as_str().unwrap().to_string());
                let own: Key = super::store::unb64(body["token"].as_str().unwrap())
                    .and_then(|t| t.try_into().ok())
                    .unwrap();
                let own = token_hash(&FakeCrypto::default(), &own);
                for hash in body["tokens"].as_array().into_iter().flatten() {
                    let hash = hash.as_str().unwrap();
                    if hash != own {
                        g.hashes.insert(hash.to_string());
                    }
                }
                if g.hashes.len() >= GROUP_TOKENS {
                    return refuse(409, "too_many_tokens");
                }
                self.groups.insert(id, g);
                if self.old {
                    return json_answer(201, json!({}));
                }
                json_answer(201, json!({"incarnation": g_incarnation(self.made)}))
            }
            (Method::Put, ["uploads", id]) => {
                // Chromium's network stack refuses to send these: no answer.
                if r.headers.iter().any(|(n, _)| {
                    n.eq_ignore_ascii_case("content-length") || n.eq_ignore_ascii_case("host")
                }) {
                    return Response::default();
                }
                self.uploads.insert(id.to_string(), r.body.clone());
                json_answer(200, json!({}))
            }
            (Method::Get, ["blobs", group, name]) => {
                let g = &self.groups[*group];
                let (_, _, bytes) = g.files.iter().find(|(n, _, _)| n == name).unwrap();
                Response {
                    status: 200,
                    headers: vec![],
                    body: bytes.clone(),
                }
            }
            (method, ["v1", "groups", group, rest @ ..]) => {
                let token = Self::token(r);
                let (redirect, inline_max, page, max_bytes, bodies) = (
                    self.redirect,
                    self.inline_max,
                    self.page,
                    self.max_bytes,
                    self.bodies,
                );
                let (no_keep, keep_again_after, old) =
                    (self.no_keep, self.keep_again_after, self.old);
                let exists = |cursor: u64| {
                    let mut answer = json!({"error": "file_exists"});
                    if !old {
                        answer["cursor"] = json!(cursor);
                    }
                    json_answer(409, answer)
                };
                let address_headers: serde_json::Map<String, Value> = self
                    .address_headers
                    .iter()
                    .map(|(n, v)| (n.clone(), json!(v)))
                    .collect();
                let Some(g) = self.groups.get_mut(*group) else {
                    return refuse(404, "no_group");
                };
                let hash = |t: &str| {
                    let key: Option<Key> =
                        crate::sync::store::unb64(t).and_then(|k| k.try_into().ok());
                    key.map(|k| token_hash(&FakeCrypto::default(), &k))
                        .unwrap_or_default()
                };
                if !g.tokens.contains(&token) && !g.hashes.contains(&hash(&token)) {
                    return refuse(403, "wrong_token");
                }
                match (method, rest) {
                    (Method::Get, ["head"]) => {
                        let mut head = json!({"cursor": g.cursor, "bytes": 0, "max_bytes": 1});
                        if !old {
                            head["incarnation"] = json!(g_incarnation(g.incarnation));
                        }
                        json_answer(200, head)
                    }
                    (Method::Get, ["files"]) => {
                        let after: u64 = query
                            .split('&')
                            .find_map(|p| p.strip_prefix("after="))
                            .unwrap()
                            .parse()
                            .unwrap();
                        let all: Vec<Value> = g
                            .files
                            .iter()
                            .filter(|(_, c, _)| *c > after)
                            .map(|(n, c, b)| {
                                let mut f = json!({"name": n, "cursor": c, "size": b.len()});
                                // Asked for with `bodies=1`, as every list of the client is.
                                if bodies && query.contains("bodies=1") {
                                    f["body"] = json!(b64(b));
                                }
                                f
                            })
                            .collect();
                        let take = if page == 0 {
                            all.len()
                        } else {
                            page.min(all.len())
                        };
                        json_answer(200, json!({"files": all[..take], "more": take < all.len()}))
                    }
                    (Method::Put, ["files", name]) => {
                        if inline_max > 0 && r.body.len() > inline_max {
                            return refuse(413, "too_large");
                        }
                        // The same file sent again answers as the first time (the real store
                        // matches its size).
                        match g.files.iter().find(|(n, _, _)| n == name) {
                            Some((_, cursor, b)) if b.len() == r.body.len() => {
                                return json_answer(200, json!({"cursor": cursor}));
                            }
                            Some((_, cursor, _)) => return exists(*cursor),
                            None => {}
                        }
                        if Self::full(g, max_bytes, r.body.len()) {
                            return refuse(507, "group_full");
                        }
                        let cursor = Self::add(g, name, r.body.clone());
                        json_answer(201, json!({"cursor": cursor}))
                    }
                    (Method::Post, ["files", name, "upload"]) => {
                        // A name listed already, even by this same file: the real store gives
                        // no second address.
                        if let Some((_, cursor, _)) = g.files.iter().find(|(n, _, _)| n == name) {
                            return exists(*cursor);
                        }
                        let size = body["size"].as_u64().unwrap() as usize;
                        if Self::full(g, max_bytes, size) {
                            return refuse(507, "group_full");
                        }
                        json_answer(
                            200,
                            json!({"upload": format!("up-{name}"), "url": format!("uploads/up-{name}"),
                                   "headers": address_headers, "expires": 1}),
                        )
                    }
                    (Method::Post, ["files", name, "commit"]) => {
                        let id = body["upload"].as_str().unwrap().to_string();
                        if let Some((_, cursor, _)) = g.files.iter().find(|(n, _, _)| n == name) {
                            return json_answer(200, json!({"cursor": cursor}));
                        }
                        let Some(bytes) = self.uploads.remove(&id) else {
                            return refuse(404, "no_upload");
                        };
                        let g = self.groups.get_mut(*group).unwrap();
                        if Self::full(g, max_bytes, bytes.len()) {
                            return refuse(507, "group_full");
                        }
                        let cursor = Self::add(g, name, bytes);
                        json_answer(201, json!({"cursor": cursor}))
                    }
                    (Method::Get, ["files", name]) => {
                        match g.files.iter().find(|(n, _, _)| n == name) {
                            None => refuse(404, "no_file"),
                            Some(_) if redirect => Response {
                                status: 307,
                                headers: vec![("Location".into(), format!("blobs/{group}/{name}"))],
                                body: vec![],
                            },
                            Some((_, _, bytes)) => Response {
                                status: 200,
                                headers: vec![],
                                body: bytes.clone(),
                            },
                        }
                    }
                    (Method::Delete, ["files", name]) => {
                        g.files.retain(|(n, _, _)| n != name);
                        json_answer(204, json!({}))
                    }
                    (Method::Post, ["tokens"]) => {
                        if g.tokens.len() + g.hashes.len() >= GROUP_TOKENS {
                            return refuse(409, "too_many_tokens");
                        }
                        g.tokens.insert(body["token"].as_str().unwrap().to_string());
                        json_answer(204, json!({}))
                    }
                    // The tokens let in lately and which let them in aren't kept here: the
                    // named ones and the caller's stay.
                    (Method::Post, ["tokens", "keep"]) if no_keep => {
                        refuse(405, "method_not_allowed")
                    }
                    (Method::Post, ["tokens", "keep"])
                        if !all_hashes(&body, "tokens")
                            || body["tokens"].as_array().unwrap().len() > KEEP_TOKENS =>
                    {
                        refuse(400, "bad_token")
                    }
                    (Method::Post, ["tokens", "keep"]) => {
                        let c = FakeCrypto::default();
                        let keep: Vec<&str> = body["tokens"]
                            .as_array()
                            .unwrap()
                            .iter()
                            .map(|h| h.as_str().unwrap())
                            .collect();
                        let before = g.tokens.len() + g.hashes.len();
                        let own = hash(&token);
                        g.tokens.retain(|t| {
                            let key: Key =
                                crate::sync::store::unb64(t).unwrap().try_into().unwrap();
                            *t == token || keep.contains(&token_hash(&c, &key).as_str())
                        });
                        g.hashes.retain(|h| *h == own || keep.contains(&h.as_str()));
                        let after = g.tokens.len() + g.hashes.len();
                        let mut answer = json!({"removed": before - after});
                        if let Some(again) = keep_again_after {
                            answer["again_after"] = json!(again);
                        }
                        json_answer(200, answer)
                    }
                    (Method::Delete, ["tokens", gone]) => {
                        let c = FakeCrypto::default();
                        g.tokens.retain(|t| {
                            let t: Key = crate::sync::store::unb64(t).unwrap().try_into().unwrap();
                            token_hash(&c, &t) != *gone
                        });
                        g.hashes.remove(*gone);
                        json_answer(204, json!({}))
                    }
                    other => panic!("fake store: {other:?}"),
                }
            }
            other => panic!("fake store: {other:?}"),
        }
    }

    pub(crate) fn files(&self, group: &Group) -> usize {
        self.groups[&b64(&group.id)].files.len()
    }

    pub(crate) fn tokens(&self, group: &Group) -> usize {
        self.groups[&b64(&group.id)].tokens.len()
    }

    pub(crate) fn has_token(&self, group: &Group, token: &Key) -> bool {
        self.groups[&b64(&group.id)].tokens.contains(&b64(token))
    }

    pub(crate) fn add_token(&mut self, group: &Group, token: &Key) {
        let g = self.groups.get_mut(&b64(&group.id)).unwrap();
        g.tokens.insert(b64(token));
    }
}

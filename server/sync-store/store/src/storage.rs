// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Where the store keeps things. The protocol logic (`service`) decides what is allowed; a
//! storage only has to do each operation atomically. Two implement it: `fs::FsStorage` for the
//! standalone store and `sync-store-aws` (DynamoDB and S3) for Little Browser's.
//!
//! Every method takes the current time where expiry matters: something past its expiry is gone
//! the moment it expires, whenever the storage gets round to deleting it.

use crate::ids::{BlobKey, FileName, GroupId, SlotId};
use bytes::Bytes;
use std::collections::BTreeMap;
use std::fmt;
use std::future::Future;

/// A storage failure. It carries a short description fit for an error log: never an id, a
/// token or a path.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct StorageError(pub String);

impl fmt::Display for StorageError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl std::error::Error for StorageError {}

pub type Result<T> = std::result::Result<T, StorageError>;

/// A group's own record.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Group {
    pub id: GroupId,
    /// The SHA-256 of each device's write token (and the recovery key's), sorted.
    pub tokens: Vec<[u8; 32]>,
    /// For each of `tokens` that another let in: which, and when. The group's first token has
    /// none, nor do tokens let in before the store kept this.
    pub minted: BTreeMap<[u8; 32], Minted>,
    /// The newest file's cursor; 0 before the first file. Cursors count up from 1 per group.
    pub cursor: u64,
    /// Bytes stored.
    pub bytes: u64,
    /// Files committed in `hour` (Unix hours).
    pub uploads_hour: u32,
    pub hour: u64,
    /// Bytes handed out for download on `day` (Unix days).
    pub download_bytes_day: u64,
    pub day: u64,
    /// The last day a device connected.
    pub seen_day: u64,
    /// When the group is deleted (Unix seconds), unless a device connects first.
    pub expires: u64,
    /// Random per creation of the group: a group made again under the same id (after it was
    /// lost or deleted) is another incarnation, which devices read from the start. `None` for a
    /// group made before the store kept it.
    pub incarnation: Option<[u8; 16]>,
}

impl Group {
    /// A new group whose first device has the token with this hash, as a new incarnation.
    pub fn new(id: GroupId, token_sha256: [u8; 32], now: u64, expires: u64) -> Self {
        Self {
            id,
            incarnation: Some(crate::ids::random()),
            tokens: vec![token_sha256],
            minted: BTreeMap::new(),
            cursor: 0,
            bytes: 0,
            uploads_hour: 0,
            hour: now / 3600,
            download_bytes_day: 0,
            day: now / 86_400,
            seen_day: now / 86_400,
            expires,
        }
    }
}

/// How a token came to be the group's: the token (its hash) that let it in, and when (Unix
/// seconds).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Minted {
    pub by: [u8; 32],
    pub at: u64,
}

/// A committed file.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct FileEntry {
    pub name: FileName,
    pub cursor: u64,
    pub size: u64,
    pub key: BlobKey,
}

/// What `commit_file` writes, decided by the service from the group as it read it.
#[derive(Clone, Debug)]
pub struct Commit {
    pub name: FileName,
    pub key: BlobKey,
    pub size: u64,
    /// The group's cursor as read; the commit fails with `MetaChanged` unless it still is.
    pub after_cursor: u64,
    /// The new counters for the hour of the commit.
    pub hour: u64,
    pub uploads_hour: u32,
    /// The commit fails with `MetaChanged` if it would take the group past this many bytes.
    pub max_bytes: u64,
    /// Now (Unix seconds): an expired group takes no commit (`MetaChanged`, then gone).
    pub now: u64,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum CommitOutcome {
    /// The file is listed with cursor `after_cursor + 1`.
    Committed,
    /// The group's cursor or bytes changed since it was read (another upload or a delete), or
    /// the group is gone: read it again and decide again.
    MetaChanged,
    /// The group already has a file of this name.
    NameTaken,
}

/// Where a client sends a large file's body, or fetches a file from: a presigned address and
/// the headers it must send with it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Address {
    pub url: String,
    pub headers: Vec<(String, String)>,
}

/// A pairing slot: one opaque message of up to `Limits::pairing_bytes`.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Slot {
    pub id: SlotId,
    pub body: Bytes,
    pub expires: u64,
}

pub trait Storage: Send + Sync + 'static {
    /// The group, unless it doesn't exist or has expired.
    fn group(&self, id: &GroupId, now: u64) -> impl Future<Output = Result<Option<Group>>> + Send;

    /// Creates the group unless a live one has its id (then `false`). An expired group of the
    /// same id, and any of its files still there, are removed first.
    fn create_group(&self, group: &Group, now: u64) -> impl Future<Output = Result<bool>> + Send;

    /// Records a device connecting: the day, and the new deletion date. Nothing for a group
    /// that doesn't exist or has expired.
    fn touch_group(
        &self,
        id: &GroupId,
        seen_day: u64,
        expires: u64,
        now: u64,
    ) -> impl Future<Output = Result<()>> + Send;

    /// Adds a token's hash, let in by the token `by` at `now` (its `Minted`), unless the group
    /// has `max` already (then `false`). Adding one it has succeeds and changes nothing, but may
    /// give it a `Minted` if it had none. `false` too when the group doesn't exist or has expired.
    fn add_token(
        &self,
        id: &GroupId,
        token_sha256: &[u8; 32],
        by: &[u8; 32],
        max: usize,
        now: u64,
    ) -> impl Future<Output = Result<bool>> + Send;

    /// Removes a token's hash, with its `Minted`. Answers how many tokens the group has left, or
    /// `None` when it doesn't exist or has expired. Removing one it doesn't have changes nothing.
    fn remove_token(
        &self,
        id: &GroupId,
        token_sha256: &[u8; 32],
        now: u64,
    ) -> impl Future<Output = Result<Option<usize>>> + Send;

    /// Makes `tokens` (sorted, never empty) the group's tokens if they are still `expected`
    /// (then `Some(true)`); the tokens that go lose their `Minted`. `Some(false)` when they
    /// changed since they were read, `None` when the group doesn't exist or has expired.
    fn replace_tokens(
        &self,
        id: &GroupId,
        expected: &[[u8; 32]],
        tokens: &[[u8; 32]],
        now: u64,
    ) -> impl Future<Output = Result<Option<bool>>> + Send;

    /// Deletes the group with its files. Deleting a group that doesn't exist succeeds.
    fn delete_group(&self, id: &GroupId) -> impl Future<Output = Result<()>> + Send;

    /// Files with a cursor above `after`, in cursor order, at most `limit` of them.
    fn list_files(
        &self,
        id: &GroupId,
        after: u64,
        limit: usize,
    ) -> impl Future<Output = Result<Vec<FileEntry>>> + Send;

    fn file(
        &self,
        id: &GroupId,
        name: &FileName,
    ) -> impl Future<Output = Result<Option<FileEntry>>> + Send;

    /// Stores a body under `key`, not yet part of any file. A body that `commit_file` never
    /// lists is removed with its group.
    fn put_blob(
        &self,
        id: &GroupId,
        key: &BlobKey,
        body: Bytes,
    ) -> impl Future<Output = Result<()>> + Send;

    fn read_blob(
        &self,
        id: &GroupId,
        key: &BlobKey,
    ) -> impl Future<Output = Result<Option<Bytes>>> + Send;

    fn delete_blob(&self, id: &GroupId, key: &BlobKey) -> impl Future<Output = Result<()>> + Send;

    /// Lists a stored body as a file, atomically with the group's new cursor, bytes and hourly
    /// count, if the group's cursor is still `after_cursor`.
    fn commit_file(
        &self,
        id: &GroupId,
        commit: &Commit,
    ) -> impl Future<Output = Result<CommitOutcome>> + Send;

    /// Unlists a file and takes its size off the group's bytes (`false` if it wasn't listed).
    /// The caller deletes the body. `false` too when the group has expired.
    fn remove_file(
        &self,
        id: &GroupId,
        file: &FileEntry,
        now: u64,
    ) -> impl Future<Output = Result<bool>> + Send;

    /// Adds `size` to the group's download bytes for `day` if that stays within `max` (then
    /// `true`); a new day starts the count again. `false` when the group doesn't exist or has
    /// expired.
    fn charge_download(
        &self,
        id: &GroupId,
        day: u64,
        size: u64,
        max: u64,
        now: u64,
    ) -> impl Future<Output = Result<bool>> + Send;

    /// A presigned address to upload a pending body of `size` bytes to, if this storage has
    /// such addresses. Otherwise the store gives out its own (`PUT /v1/uploads/…`), which calls
    /// `put_pending`.
    fn upload_address(
        &self,
        id: &GroupId,
        key: &BlobKey,
        size: u64,
        seconds: u64,
    ) -> impl Future<Output = Result<Option<Address>>> + Send;

    fn put_pending(
        &self,
        id: &GroupId,
        key: &BlobKey,
        body: Bytes,
    ) -> impl Future<Output = Result<()>> + Send;

    /// Turns a pending body into a stored one (as `put_blob` would have) and gives its size, or
    /// `None` if nothing was uploaded, or if a body is already stored under `key` (an upload
    /// address used again after its commit: it never replaces a committed file's body).
    /// Pending bodies never promoted are removed within days.
    fn promote_pending(
        &self,
        id: &GroupId,
        key: &BlobKey,
    ) -> impl Future<Output = Result<Option<u64>>> + Send;

    /// The largest file the store answers with directly; larger ones get a download address.
    fn inline_download_bytes(&self) -> u64;

    /// A presigned address to download a stored body from, which needs no headers (the client
    /// is redirected to it). Only asked for files larger than `inline_download_bytes`.
    fn download_address(
        &self,
        id: &GroupId,
        key: &BlobKey,
        seconds: u64,
    ) -> impl Future<Output = Result<String>> + Send;

    /// The slot, unless it doesn't exist or has expired.
    fn slot(&self, id: &SlotId, now: u64) -> impl Future<Output = Result<Option<Slot>>> + Send;

    /// Creates the slot unless a live one has its id (then `false`).
    fn create_slot(&self, slot: &Slot, now: u64) -> impl Future<Output = Result<bool>> + Send;

    /// Replaces a live slot's message, keeping its expiry (`false` if there is none).
    fn update_slot(
        &self,
        id: &SlotId,
        body: Bytes,
        now: u64,
    ) -> impl Future<Output = Result<bool>> + Send;

    fn delete_slot(&self, id: &SlotId) -> impl Future<Output = Result<()>> + Send;

    /// Marks a proof-of-work challenge spent until it expires (`false` if it already was).
    fn spend_challenge(
        &self,
        id: &[u8; 16],
        expires: u64,
        now: u64,
    ) -> impl Future<Output = Result<bool>> + Send;

    /// Counts one more pairing slot for a client address, known only by `key` (a keyed hash
    /// that changes with each window), if fewer than `max` have been counted under it (then
    /// `Some(true)`). The count lasts until `ends`, when the window does. A storage shared by
    /// several processes counts here; one that answers `None` (the default) leaves the count to
    /// the process, in memory.
    fn count_pairing_address(
        &self,
        key: &[u8; 16],
        max: u32,
        ends: u64,
        now: u64,
    ) -> impl Future<Output = Result<Option<bool>>> + Send {
        let _ = (key, max, ends, now);
        async { Ok(None) }
    }
}

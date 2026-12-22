// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The standalone store's storage: a folder.
//!
//! ```text
//! <root>/groups/<group id>/meta.json     the group and its file list
//! <root>/groups/<group id>/blobs/<key>   file bodies
//! <root>/groups/<group id>/pending/<key> large uploads not yet committed
//! ```
//!
//! Group records live in memory too, behind one lock, and every change is written to
//! `meta.json` (a new file, then a rename) before it counts. Pairing slots and spent challenges
//! live in memory only: they last minutes, and a restart that loses them only means pairing
//! again. One process per folder.

use crate::ids::{BlobKey, FileName, GroupId, SlotId, hex, unhex};
use crate::storage::{
    Address, Commit, CommitOutcome, FileEntry, Group, Minted, Result, Slot, Storage, StorageError,
};
use bytes::Bytes;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashMap};
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};
use tokio::io::AsyncWriteExt;
use tokio::sync::Mutex;

/// How long a pending upload that was never committed is kept.
const PENDING_SECONDS: u64 = 86_400;

fn io_error(what: &str, err: std::io::Error) -> StorageError {
    // The error's kind only: its message could hold a path, which holds a group id.
    StorageError(format!("{what}: {:?}", err.kind()))
}

#[derive(Clone)]
struct GroupState {
    group: Group,
    files: BTreeMap<u64, FileEntry>,
    names: HashMap<FileName, u64>,
}

#[derive(Default)]
struct State {
    groups: HashMap<GroupId, GroupState>,
    slots: HashMap<SlotId, Slot>,
    spent: HashMap<[u8; 16], u64>,
}

#[derive(Serialize, Deserialize)]
struct StoredFile {
    name: String,
    cursor: u64,
    size: u64,
    key: String,
}

#[derive(Serialize, Deserialize)]
struct StoredMinted {
    token: String,
    by: String,
    at: u64,
}

#[derive(Serialize, Deserialize)]
struct StoredGroup {
    tokens: Vec<String>,
    #[serde(default)]
    minted: Vec<StoredMinted>,
    cursor: u64,
    bytes: u64,
    uploads_hour: u32,
    hour: u64,
    download_bytes_day: u64,
    day: u64,
    seen_day: u64,
    expires: u64,
    #[serde(default)]
    incarnation: Option<String>,
    files: Vec<StoredFile>,
}

impl GroupState {
    fn stored(&self) -> StoredGroup {
        let g = &self.group;
        StoredGroup {
            tokens: g.tokens.iter().map(|t| hex(t)).collect(),
            minted: g
                .minted
                .iter()
                .map(|(token, m)| StoredMinted {
                    token: hex(token),
                    by: hex(&m.by),
                    at: m.at,
                })
                .collect(),
            cursor: g.cursor,
            bytes: g.bytes,
            uploads_hour: g.uploads_hour,
            hour: g.hour,
            download_bytes_day: g.download_bytes_day,
            day: g.day,
            seen_day: g.seen_day,
            expires: g.expires,
            incarnation: g.incarnation.map(|i| hex(&i)),
            files: self
                .files
                .values()
                .map(|f| StoredFile {
                    name: f.name.as_str().to_owned(),
                    cursor: f.cursor,
                    size: f.size,
                    key: f.key.to_string(),
                })
                .collect(),
        }
    }

    fn load(id: GroupId, stored: StoredGroup) -> Option<Self> {
        let group = Group {
            id,
            tokens: stored
                .tokens
                .iter()
                .map(|t| unhex(t))
                .collect::<Option<_>>()?,
            minted: stored
                .minted
                .iter()
                .map(|m| {
                    let minted = Minted {
                        by: unhex(&m.by)?,
                        at: m.at,
                    };
                    Some((unhex(&m.token)?, minted))
                })
                .collect::<Option<_>>()?,
            cursor: stored.cursor,
            bytes: stored.bytes,
            uploads_hour: stored.uploads_hour,
            hour: stored.hour,
            download_bytes_day: stored.download_bytes_day,
            day: stored.day,
            seen_day: stored.seen_day,
            expires: stored.expires,
            incarnation: match &stored.incarnation {
                None => None,
                Some(i) => Some(unhex(i)?),
            },
        };
        let mut state = Self {
            group,
            files: BTreeMap::new(),
            names: HashMap::new(),
        };
        for file in stored.files {
            let entry = FileEntry {
                name: FileName::parse(&file.name)?,
                cursor: file.cursor,
                size: file.size,
                key: BlobKey::parse(&file.key)?,
            };
            state.names.insert(entry.name.clone(), entry.cursor);
            state.files.insert(entry.cursor, entry);
        }
        Some(state)
    }
}

pub struct FsStorage {
    groups: PathBuf,
    state: Mutex<State>,
}

impl FsStorage {
    /// Opens (or starts) the folder and reads every group in it. A group folder without a
    /// `meta.json` is the remains of a deleted group and is removed, as is anything that isn't a
    /// group's. A `meta.json` that can't be read stops the store from opening: the group is there.
    /// One that isn't what the store writes is left alone, and logged: the store has no such
    /// group until the group's devices make it again.
    pub async fn open(root: &Path) -> Result<Self> {
        let groups = root.join("groups");
        tokio::fs::create_dir_all(&groups)
            .await
            .map_err(|e| io_error("create folder", e))?;
        let mut state = State::default();
        let mut entries = tokio::fs::read_dir(&groups)
            .await
            .map_err(|e| io_error("read folder", e))?;
        while let Some(entry) = entries
            .next_entry()
            .await
            .map_err(|e| io_error("read folder", e))?
        {
            let name = entry.file_name();
            let meta = match name.to_str().and_then(GroupId::parse) {
                Some(id) => match tokio::fs::read(entry.path().join("meta.json")).await {
                    Ok(text) => Some((id, text)),
                    Err(e)
                        if [ErrorKind::NotFound, ErrorKind::NotADirectory].contains(&e.kind()) =>
                    {
                        None
                    }
                    Err(e) => return Err(io_error("read meta.json", e)),
                },
                None => None,
            };
            match meta {
                Some((id, text)) => {
                    let stored = serde_json::from_slice::<StoredGroup>(&text).ok();
                    match stored.and_then(|s| GroupState::load(id, s)) {
                        Some(group) => {
                            state.groups.insert(id, group);
                        }
                        None => eprintln!("sync-store: a group's meta.json is damaged: left out"),
                    }
                }
                None if entry.file_type().await.is_ok_and(|t| t.is_dir()) => {
                    remove_dir(&entry.path()).await?
                }
                None => remove_file(&entry.path()).await?,
            }
        }
        Ok(Self {
            groups,
            state: Mutex::new(state),
        })
    }

    fn dir(&self, id: &GroupId) -> PathBuf {
        self.groups.join(id.to_string())
    }

    /// Takes a group's folder away: moved aside at once, so whatever stops the removing of its
    /// files, the group is gone as a whole and never comes back at the next start (what is left
    /// then goes: it is no group's). An error leaves the group as it was.
    async fn remove_group(&self, id: &GroupId) -> Result<()> {
        let aside = self.groups.join(format!(
            ".gone-{}",
            crate::ids::b64(&crate::ids::random::<8>())
        ));
        match tokio::fs::rename(self.dir(id), &aside).await {
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(()),
            Err(e) => return Err(io_error("remove folder", e)),
            Ok(()) => {}
        }
        if let Err(err) = remove_dir(&aside).await {
            eprintln!("sync-store: {err}");
        }
        Ok(())
    }

    async fn save(&self, state: &GroupState) -> Result<()> {
        let dir = self.dir(&state.group.id);
        let text = serde_json::to_vec(&state.stored())
            .map_err(|_| StorageError("encode meta.json".into()))?;
        write_atomic(&dir, "meta.json", &text).await
    }

    /// Saves a group changed in memory, or puts it back as it was (`before`) if that fails, so
    /// memory never holds what the disk doesn't.
    async fn save_or_undo(&self, state: &mut GroupState, before: GroupState) -> Result<()> {
        let saved = self.save(state).await;
        if saved.is_err() {
            *state = before;
        }
        saved
    }

    /// Deletes expired groups, pairing slots and spent challenges, and pending uploads older
    /// than a day. The standalone server runs it every hour.
    pub async fn sweep(&self, now: u64) -> Result<()> {
        {
            let mut state = self.state.lock().await;
            state.slots.retain(|_, slot| slot.expires > now);
            state.spent.retain(|_, expires| *expires > now);
            let expired = state
                .groups
                .iter()
                .filter(|(_, g)| g.group.expires <= now)
                .map(|(id, _)| *id)
                .collect::<Vec<_>>();
            // Removed under the lock, so a group created again with the same id meanwhile
            // can't lose its new folder.
            for id in &expired {
                self.remove_group(id).await?;
                state.groups.remove(id);
            }
        }
        let live: Vec<GroupId> = self.state.lock().await.groups.keys().copied().collect();
        let cutoff =
            SystemTime::UNIX_EPOCH + Duration::from_secs(now.saturating_sub(PENDING_SECONDS));
        for id in live {
            let Ok(mut entries) = tokio::fs::read_dir(self.dir(&id).join("pending")).await else {
                continue;
            };
            while let Ok(Some(entry)) = entries.next_entry().await {
                let old = entry
                    .metadata()
                    .await
                    .and_then(|m| m.modified())
                    .is_ok_and(|modified| modified < cutoff);
                if old {
                    remove_file(&entry.path()).await?;
                }
            }
        }
        Ok(())
    }
}

/// The group, unless it doesn't exist or has expired.
fn live_mut<'a>(state: &'a mut State, id: &GroupId, now: u64) -> Option<&'a mut GroupState> {
    state.groups.get_mut(id).filter(|g| g.group.expires > now)
}

async fn write_atomic(dir: &Path, name: &str, data: &[u8]) -> Result<()> {
    tokio::fs::create_dir_all(dir)
        .await
        .map_err(|e| io_error("create folder", e))?;
    let temp = dir.join(format!(
        ".{name}.{}",
        crate::ids::b64(&crate::ids::random::<8>())
    ));
    // On disk before the rename, so a crash leaves the old file or the new one, never an
    // empty one.
    let mut file = tokio::fs::File::create(&temp)
        .await
        .map_err(|e| io_error("write", e))?;
    file.write_all(data)
        .await
        .map_err(|e| io_error("write", e))?;
    file.sync_all().await.map_err(|e| io_error("write", e))?;
    drop(file);
    tokio::fs::rename(&temp, dir.join(name))
        .await
        .map_err(|e| io_error("rename", e))?;
    // The rename itself (not every system can sync a folder).
    if let Ok(folder) = tokio::fs::File::open(dir).await {
        let _ = folder.sync_all().await;
    }
    Ok(())
}

async fn remove_dir(path: &Path) -> Result<()> {
    match tokio::fs::remove_dir_all(path).await {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(io_error("remove folder", e)),
        _ => Ok(()),
    }
}

async fn remove_file(path: &Path) -> Result<()> {
    match tokio::fs::remove_file(path).await {
        Err(e) if e.kind() != ErrorKind::NotFound => Err(io_error("remove file", e)),
        _ => Ok(()),
    }
}

fn live(state: &State, id: &GroupId, now: u64) -> bool {
    state.groups.get(id).is_some_and(|g| g.group.expires > now)
}

impl Storage for FsStorage {
    async fn group(&self, id: &GroupId, now: u64) -> Result<Option<Group>> {
        let state = self.state.lock().await;
        Ok(state
            .groups
            .get(id)
            .filter(|g| g.group.expires > now)
            .map(|g| g.group.clone()))
    }

    async fn create_group(&self, group: &Group, now: u64) -> Result<bool> {
        let mut state = self.state.lock().await;
        if live(&state, &group.id, now) {
            return Ok(false);
        }
        self.remove_group(&group.id).await?;
        state.groups.remove(&group.id);
        let new = GroupState {
            group: group.clone(),
            files: BTreeMap::new(),
            names: HashMap::new(),
        };
        self.save(&new).await?;
        state.groups.insert(group.id, new);
        Ok(true)
    }

    async fn touch_group(&self, id: &GroupId, seen_day: u64, expires: u64, now: u64) -> Result<()> {
        let mut state = self.state.lock().await;
        if let Some(g) = live_mut(&mut state, id, now) {
            let before = g.clone();
            g.group.seen_day = seen_day;
            g.group.expires = expires;
            self.save_or_undo(g, before).await?;
        }
        Ok(())
    }

    async fn add_token(
        &self,
        id: &GroupId,
        token_sha256: &[u8; 32],
        by: &[u8; 32],
        max: usize,
        now: u64,
    ) -> Result<bool> {
        let mut state = self.state.lock().await;
        let Some(g) = live_mut(&mut state, id, now) else {
            return Ok(false);
        };
        let tokens = &g.group.tokens;
        if tokens.contains(token_sha256) {
            return Ok(true);
        }
        if tokens.len() >= max {
            return Ok(false);
        }
        let before = g.clone();
        g.group.tokens.push(*token_sha256);
        g.group.tokens.sort();
        let minted = Minted { by: *by, at: now };
        g.group.minted.insert(*token_sha256, minted);
        self.save_or_undo(g, before).await?;
        Ok(true)
    }

    async fn remove_token(
        &self,
        id: &GroupId,
        token_sha256: &[u8; 32],
        now: u64,
    ) -> Result<Option<usize>> {
        let mut state = self.state.lock().await;
        let Some(g) = live_mut(&mut state, id, now) else {
            return Ok(None);
        };
        let before = g.clone();
        g.group.tokens.retain(|t| t != token_sha256);
        g.group.minted.remove(token_sha256);
        if g.group.tokens.len() != before.group.tokens.len() {
            self.save_or_undo(g, before).await?;
        }
        Ok(Some(g.group.tokens.len()))
    }

    async fn replace_tokens(
        &self,
        id: &GroupId,
        expected: &[[u8; 32]],
        tokens: &[[u8; 32]],
        now: u64,
    ) -> Result<Option<bool>> {
        let mut state = self.state.lock().await;
        let Some(g) = live_mut(&mut state, id, now) else {
            return Ok(None);
        };
        if g.group.tokens != expected {
            return Ok(Some(false));
        }
        let before = g.clone();
        g.group.tokens = tokens.to_vec();
        g.group.minted.retain(|t, _| tokens.contains(t));
        if g.group.tokens != before.group.tokens {
            self.save_or_undo(g, before).await?;
        }
        Ok(Some(true))
    }

    async fn delete_group(&self, id: &GroupId) -> Result<()> {
        let mut state = self.state.lock().await;
        self.remove_group(id).await?;
        state.groups.remove(id);
        Ok(())
    }

    async fn list_files(&self, id: &GroupId, after: u64, limit: usize) -> Result<Vec<FileEntry>> {
        let state = self.state.lock().await;
        Ok(state
            .groups
            .get(id)
            .map(|g| {
                g.files
                    .range(after.saturating_add(1)..)
                    .take(limit)
                    .map(|(_, f)| f.clone())
                    .collect()
            })
            .unwrap_or_default())
    }

    async fn file(&self, id: &GroupId, name: &FileName) -> Result<Option<FileEntry>> {
        let state = self.state.lock().await;
        Ok(state.groups.get(id).and_then(|g| {
            let cursor = g.names.get(name)?;
            g.files.get(cursor).cloned()
        }))
    }

    async fn put_blob(&self, id: &GroupId, key: &BlobKey, body: Bytes) -> Result<()> {
        write_atomic(&self.dir(id).join("blobs"), &key.to_string(), &body).await
    }

    async fn read_blob(&self, id: &GroupId, key: &BlobKey) -> Result<Option<Bytes>> {
        match tokio::fs::read(self.dir(id).join("blobs").join(key.to_string())).await {
            Ok(data) => Ok(Some(Bytes::from(data))),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_error("read", e)),
        }
    }

    async fn delete_blob(&self, id: &GroupId, key: &BlobKey) -> Result<()> {
        remove_file(&self.dir(id).join("blobs").join(key.to_string())).await
    }

    async fn commit_file(&self, id: &GroupId, commit: &Commit) -> Result<CommitOutcome> {
        let mut state = self.state.lock().await;
        let Some(g) = live_mut(&mut state, id, commit.now) else {
            return Ok(CommitOutcome::MetaChanged);
        };
        if g.group.cursor != commit.after_cursor || g.group.bytes + commit.size > commit.max_bytes {
            return Ok(CommitOutcome::MetaChanged);
        }
        if g.names.contains_key(&commit.name) {
            return Ok(CommitOutcome::NameTaken);
        }
        let cursor = commit.after_cursor + 1;
        let before = g.clone();
        g.group.cursor = cursor;
        g.group.bytes += commit.size;
        g.group.hour = commit.hour;
        g.group.uploads_hour = commit.uploads_hour;
        g.names.insert(commit.name.clone(), cursor);
        g.files.insert(
            cursor,
            FileEntry {
                name: commit.name.clone(),
                cursor,
                size: commit.size,
                key: commit.key,
            },
        );
        self.save_or_undo(g, before).await?;
        Ok(CommitOutcome::Committed)
    }

    async fn remove_file(&self, id: &GroupId, file: &FileEntry, now: u64) -> Result<bool> {
        let mut state = self.state.lock().await;
        let Some(g) = live_mut(&mut state, id, now) else {
            return Ok(false);
        };
        if g.files.get(&file.cursor) != Some(file) {
            return Ok(false);
        }
        let before = g.clone();
        g.files.remove(&file.cursor);
        g.names.remove(&file.name);
        g.group.bytes = g.group.bytes.saturating_sub(file.size);
        self.save_or_undo(g, before).await?;
        Ok(true)
    }

    async fn charge_download(
        &self,
        id: &GroupId,
        day: u64,
        size: u64,
        max: u64,
        now: u64,
    ) -> Result<bool> {
        let mut state = self.state.lock().await;
        let Some(g) = live_mut(&mut state, id, now) else {
            return Ok(false);
        };
        let used = if g.group.day == day {
            g.group.download_bytes_day
        } else {
            0
        };
        if used + size > max {
            return Ok(false);
        }
        let before = g.clone();
        g.group.day = day;
        g.group.download_bytes_day = used + size;
        self.save_or_undo(g, before).await?;
        Ok(true)
    }

    async fn upload_address(
        &self,
        _id: &GroupId,
        _key: &BlobKey,
        _size: u64,
        _seconds: u64,
    ) -> Result<Option<Address>> {
        Ok(None)
    }

    async fn put_pending(&self, id: &GroupId, key: &BlobKey, body: Bytes) -> Result<()> {
        write_atomic(&self.dir(id).join("pending"), &key.to_string(), &body).await
    }

    async fn promote_pending(&self, id: &GroupId, key: &BlobKey) -> Result<Option<u64>> {
        let dir = self.dir(id);
        let from = dir.join("pending").join(key.to_string());
        let size = match tokio::fs::metadata(&from).await {
            Ok(meta) => meta.len(),
            Err(e) if e.kind() == ErrorKind::NotFound => return Ok(None),
            Err(e) => return Err(io_error("read", e)),
        };
        let blobs = dir.join("blobs");
        let to = blobs.join(key.to_string());
        // Already stored: the upload address was used again after its commit.
        if tokio::fs::try_exists(&to).await.unwrap_or(false) {
            remove_file(&from).await?;
            return Ok(None);
        }
        tokio::fs::create_dir_all(&blobs)
            .await
            .map_err(|e| io_error("create folder", e))?;
        match tokio::fs::rename(&from, to).await {
            Ok(()) => Ok(Some(size)),
            Err(e) if e.kind() == ErrorKind::NotFound => Ok(None),
            Err(e) => Err(io_error("rename", e)),
        }
    }

    /// The standalone server has no response size limit, so it never redirects.
    fn inline_download_bytes(&self) -> u64 {
        u64::MAX
    }

    async fn download_address(&self, _id: &GroupId, _key: &BlobKey, _s: u64) -> Result<String> {
        Err(StorageError("no download addresses on disk".into()))
    }

    async fn slot(&self, id: &SlotId, now: u64) -> Result<Option<Slot>> {
        let state = self.state.lock().await;
        Ok(state.slots.get(id).filter(|s| s.expires > now).cloned())
    }

    async fn create_slot(&self, slot: &Slot, now: u64) -> Result<bool> {
        let mut state = self.state.lock().await;
        if state.slots.get(&slot.id).is_some_and(|s| s.expires > now) {
            return Ok(false);
        }
        state.slots.insert(slot.id, slot.clone());
        Ok(true)
    }

    async fn update_slot(&self, id: &SlotId, body: Bytes, now: u64) -> Result<bool> {
        let mut state = self.state.lock().await;
        match state.slots.get_mut(id) {
            Some(slot) if slot.expires > now => {
                slot.body = body;
                Ok(true)
            }
            _ => Ok(false),
        }
    }

    async fn delete_slot(&self, id: &SlotId) -> Result<()> {
        self.state.lock().await.slots.remove(id);
        Ok(())
    }

    async fn spend_challenge(&self, id: &[u8; 16], expires: u64, now: u64) -> Result<bool> {
        let mut state = self.state.lock().await;
        if state.spent.get(id).is_some_and(|e| *e > now) {
            return Ok(false);
        }
        state.spent.insert(*id, expires);
        Ok(true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn conformance() {
        let dir = tempfile::tempdir().unwrap();
        let storage = FsStorage::open(dir.path()).await.unwrap();
        crate::conformance::run(&storage).await;
    }

    #[tokio::test]
    async fn groups_survive_a_restart() {
        let dir = tempfile::tempdir().unwrap();
        let id = GroupId::random();
        let key = BlobKey::random();
        let made = Group::new(id, [1; 32], 0, 1_000);
        {
            let storage = FsStorage::open(dir.path()).await.unwrap();
            assert!(storage.create_group(&made, 0).await.unwrap());
            assert!(
                storage
                    .add_token(&id, &[2; 32], &[1; 32], 16, 7)
                    .await
                    .unwrap()
            );
            storage
                .put_blob(&id, &key, Bytes::from_static(b"body"))
                .await
                .unwrap();
            let commit = Commit {
                name: FileName::parse("f").unwrap(),
                key,
                size: 4,
                after_cursor: 0,
                hour: 0,
                uploads_hour: 1,
                max_bytes: 100,
                now: 0,
            };
            assert_eq!(
                storage.commit_file(&id, &commit).await.unwrap(),
                CommitOutcome::Committed
            );
        }
        let storage = FsStorage::open(dir.path()).await.unwrap();
        let group = storage.group(&id, 0).await.unwrap().unwrap();
        assert_eq!(
            (group.cursor, group.bytes, group.tokens),
            (1, 4, vec![[1; 32], [2; 32]])
        );
        // The same incarnation: its devices go on from where they were.
        assert!(made.incarnation.is_some());
        assert_eq!(group.incarnation, made.incarnation);
        let minted = Minted { by: [1; 32], at: 7 };
        assert_eq!(group.minted, BTreeMap::from([([2; 32], minted)]));
        let file = storage
            .file(&id, &FileName::parse("f").unwrap())
            .await
            .unwrap()
            .unwrap();
        assert_eq!(file.key, key);
        assert_eq!(
            storage.read_blob(&id, &key).await.unwrap().unwrap(),
            Bytes::from_static(b"body")
        );
    }

    #[tokio::test]
    async fn leftovers_are_removed_on_open() {
        let dir = tempfile::tempdir().unwrap();
        let groups = dir.path().join("groups");
        // A deleted group's folder that a late blob write recreated, one moved aside whose
        // removing was cut off, and what isn't a group's.
        let orphan = groups.join(GroupId::random().to_string()).join("blobs");
        std::fs::create_dir_all(&orphan).unwrap();
        std::fs::create_dir_all(groups.join(".gone-x").join("blobs")).unwrap();
        std::fs::write(groups.join(".gone-x").join("meta.json"), b"{}").unwrap();
        std::fs::create_dir_all(groups.join("not-a-group")).unwrap();
        std::fs::write(groups.join(".DS_Store"), b"").unwrap();
        FsStorage::open(dir.path()).await.unwrap();
        assert_eq!(std::fs::read_dir(&groups).unwrap().count(), 0);
    }

    // Damaged or unreadable, a group's files aren't thrown away: only a group without a
    // meta.json was deleted.
    #[tokio::test]
    async fn a_group_that_cant_be_read_isnt_removed() {
        let dir = tempfile::tempdir().unwrap();
        let storage = FsStorage::open(dir.path()).await.unwrap();
        let group = Group::new(GroupId::random(), [1; 32], 0, 1_000);
        assert!(storage.create_group(&group, 0).await.unwrap());
        let folder = storage.dir(&group.id);
        let meta = folder.join("meta.json");
        std::fs::write(&meta, b"{").unwrap();
        let storage = FsStorage::open(dir.path()).await.unwrap();
        assert!(storage.group(&group.id, 0).await.unwrap().is_none());
        assert!(meta.exists());
        // Its devices make it again.
        assert!(storage.create_group(&group, 0).await.unwrap());
        assert!(storage.group(&group.id, 0).await.unwrap().is_some());
        // A folder can't be read as a file, whoever runs the test.
        std::fs::remove_file(&meta).unwrap();
        std::fs::create_dir(&meta).unwrap();
        assert!(FsStorage::open(dir.path()).await.is_err());
        assert!(folder.exists());
    }

    // A group whose folder can't be moved aside is still there, not gone until the next start.
    #[tokio::test]
    async fn a_group_goes_whole_or_not_at_all() {
        let dir = tempfile::tempdir().unwrap();
        let storage = FsStorage::open(dir.path()).await.unwrap();
        let group = Group::new(GroupId::random(), [1; 32], 0, 1_000);
        assert!(storage.create_group(&group, 0).await.unwrap());
        storage.delete_group(&group.id).await.unwrap();
        assert!(storage.group(&group.id, 0).await.unwrap().is_none());
        assert_eq!(std::fs::read_dir(&storage.groups).unwrap().count(), 0);
        // Deleting it again changes nothing.
        storage.delete_group(&group.id).await.unwrap();
    }

    #[tokio::test]
    async fn a_change_that_cant_be_saved_is_undone() {
        let dir = tempfile::tempdir().unwrap();
        let storage = FsStorage::open(dir.path()).await.unwrap();
        let group = Group::new(GroupId::random(), [1; 32], 0, 1_000);
        assert!(storage.create_group(&group, 0).await.unwrap());
        // A folder with something in it where meta.json goes, so no save can rename onto it:
        // unlike a read-only folder, that stops root too, which CI's tests run as.
        let meta = storage.dir(&group.id).join("meta.json");
        std::fs::remove_file(&meta).unwrap();
        std::fs::create_dir_all(meta.join("in-the-way")).unwrap();
        assert!(
            storage
                .add_token(&group.id, &[2; 32], &[1; 32], 16, 0)
                .await
                .is_err()
        );
        assert!(storage.remove_token(&group.id, &[1; 32], 0).await.is_err());
        assert!(
            storage
                .replace_tokens(&group.id, &[[1; 32]], &[[3; 32]], 0)
                .await
                .is_err()
        );
        assert!(storage.touch_group(&group.id, 5, 2_000, 0).await.is_err());
        assert!(
            storage
                .charge_download(&group.id, 0, 10, 100, 0)
                .await
                .is_err()
        );
        assert_eq!(storage.group(&group.id, 0).await.unwrap(), Some(group));
    }

    #[tokio::test]
    async fn sweep_deletes_what_expired() {
        let dir = tempfile::tempdir().unwrap();
        let storage = FsStorage::open(dir.path()).await.unwrap();
        let old = GroupId::random();
        let kept = GroupId::random();
        storage
            .create_group(&Group::new(old, [0; 32], 0, 100), 0)
            .await
            .unwrap();
        // Created now, so its pending upload is fresh by the file system's clock.
        let now = SystemTime::now()
            .duration_since(SystemTime::UNIX_EPOCH)
            .unwrap()
            .as_secs();
        storage
            .create_group(&Group::new(kept, [0; 32], now, now + 10 * 86_400), now)
            .await
            .unwrap();
        let pending = BlobKey::random();
        storage
            .put_pending(&kept, &pending, Bytes::from_static(b"x"))
            .await
            .unwrap();
        let slot = Slot {
            id: SlotId::random(),
            body: Bytes::new(),
            expires: 100,
        };
        storage.create_slot(&slot, 0).await.unwrap();
        storage.spend_challenge(&[1; 16], 100, 0).await.unwrap();

        storage.sweep(now).await.unwrap();
        assert!(!dir.path().join("groups").join(old.to_string()).exists());
        assert!(storage.group(&kept, now).await.unwrap().is_some());
        assert!(storage.state.lock().await.slots.is_empty());
        assert!(storage.state.lock().await.spent.is_empty());
        assert_eq!(
            storage.promote_pending(&kept, &pending).await.unwrap(),
            Some(1)
        );

        // A day later the pending upload counts as abandoned.
        let again = BlobKey::random();
        storage
            .put_pending(&kept, &again, Bytes::from_static(b"y"))
            .await
            .unwrap();
        storage.sweep(now + 2 * 86_400).await.unwrap();
        assert_eq!(storage.promote_pending(&kept, &again).await.unwrap(), None);
    }

    #[tokio::test]
    async fn the_disk_has_no_addresses() {
        let dir = tempfile::tempdir().unwrap();
        let storage = FsStorage::open(dir.path()).await.unwrap();
        let id = GroupId::random();
        let key = BlobKey::random();
        assert_eq!(storage.upload_address(&id, &key, 1, 1).await.unwrap(), None);
        assert!(storage.download_address(&id, &key, 1).await.is_err());
        assert_eq!(storage.inline_download_bytes(), u64::MAX);
    }

    #[tokio::test]
    async fn errors_name_no_path() {
        let dir = tempfile::tempdir().unwrap();
        let storage = FsStorage::open(dir.path()).await.unwrap();
        let id = GroupId::random();
        // A file where the group's folder would be.
        std::fs::write(dir.path().join("groups").join(id.to_string()), b"").unwrap();
        let err = storage
            .put_blob(&id, &BlobKey::random(), Bytes::new())
            .await
            .unwrap_err();
        assert!(!err.0.contains(&id.to_string()), "{err}");
        // And one where every group's would be.
        std::fs::remove_dir_all(&storage.groups).unwrap();
        std::fs::write(&storage.groups, b"").unwrap();
        let err = storage
            .create_group(&Group::new(id, [0; 32], 0, 100), 0)
            .await
            .unwrap_err();
        assert!(!err.0.contains(&id.to_string()), "{err}");
    }
}

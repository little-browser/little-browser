// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A device's check of Little Browser's sync store (docs/design.md §8.4, §8.8), sans-IO: the
//! [`Engine`] decides what to read and write, the [`store`] client speaks the protocol, and this
//! sequences them. The shell sends the requests one at a time and hands back each answer:
//!
//! ```text
//! driver.start();
//! let mut answer = None;
//! loop {
//!     match driver.next(crypto, answer.take(), now) {
//!         Step::Send(request) => answer = Some(send(request)),
//!         Step::Done(outcome) => break,   // schedule::next_check(activity, outcome)
//!         Step::Removed => break,         // "This device was removed from sync"
//!     }
//! }
//! ```
//!
//! A check: make the group if the store doesn't have it yet (solving its proof of work),
//! `head`, and when it moved, list and fetch the new files; then upload what the engine has
//! (in the request, or through an upload address for large files and stores that refuse them
//! inline), and delete what it no longer needs. The group is made again when the store lost it.
//! A refusal that only time fixes, or no answer, ends the check with the right
//! [`Outcome`], keeping everything for the next one.

use std::collections::{BTreeMap, VecDeque};

use serde_json::{json, Value};

use super::crypto::{Crypto, Key};
use super::engine::{Engine, LoadError, Received, Upload};
use super::keys::{DeviceKey, EpochKeys};
use super::schedule::Outcome;
use super::store::{
    self, Code, Download, FileEntry, Group, Purpose, Request, Response, StoreError, UploadAddress,
};

/// The cursor of an upload whose answer was lost: none the engine reads as the next one.
const UNKNOWN_CURSOR: u64 = 0;

/// What the shell does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Send this request and pass the answer to the next [`Driver::next`] (a `Response` with
    /// status 0 when there was none).
    Send(Request),
    /// The check is over.
    Done(Outcome),
    /// The store refuses this device's token: another device removed it.
    Removed,
}

/// What a check is doing, for Settings → Sync to show while it runs (docs/ux.md §15, "When it
/// syncs"): a first sync can take a while, and a page that says nothing looks stuck.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Stage {
    /// No check is running.
    #[default]
    Idle,
    /// Reaching the store and asking what is new (making the group, `head`, the list).
    Connecting,
    /// Reading the files other devices wrote: [`Progress::done`] of [`Progress::total`].
    Receiving,
    /// Sending this device's changes. Files go up one at a time, made as they go, so there is
    /// no count.
    Sending,
    /// Deleting files no device needs any more, and the last steps of the check.
    Finishing,
}

/// How far a check has got: its [`Stage`], and while receiving, the files read of those listed.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct Progress {
    pub stage: Stage,
    pub done: u32,
    pub total: u32,
}

/// What the last request was for.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Waiting {
    Nothing,
    Challenge,
    Create,
    Head,
    List,
    File(FileEntry),
    Fetch(FileEntry),
    Put(Upload),
    Address(Upload),
    Upload(Upload, UploadAddress),
    Commit(Upload),
    Delete(String),
    Keep,
}

/// One device's checks of one group on a sync store.
#[derive(Debug, Clone)]
pub struct Driver {
    engine: Engine,
    group: Group,
    /// The store has the group (made by this device or another).
    exists: bool,
    /// This device has read the group's files at least once: it has what the group had.
    read: bool,
    waiting: Waiting,
    to_fetch: VecDeque<FileEntry>,
    /// How many files this check listed to read, for [`Driver::progress`].
    listed: u32,
    /// The listed files whose contents came with the list, by name: read without a download.
    bodies: BTreeMap<String, Vec<u8>>,
    to_delete: VecDeque<String>,
    /// Upload through an address even when small: the store refused the file inline.
    via_address: bool,
    uploaded: bool,
    /// The store refused an upload for want of room: this check deletes what can go, then tries
    /// once more if that freed anything (`retried`), and otherwise ends.
    full: bool,
    /// A file was deleted since the refusal.
    freed: bool,
    retried: bool,
    changed: bool,
    removed: bool,
    running: bool,
    /// This check kept the group's store tokens already.
    kept: bool,
}

impl Driver {
    /// `exists`: whether the group is on the store already (false only on the device starting
    /// it, until its first check).
    pub fn new(engine: Engine, group: Group, exists: bool) -> Self {
        Driver {
            engine,
            group,
            exists,
            read: false,
            waiting: Waiting::Nothing,
            to_fetch: VecDeque::new(),
            listed: 0,
            bodies: BTreeMap::new(),
            to_delete: VecDeque::new(),
            via_address: false,
            uploaded: false,
            full: false,
            freed: false,
            retried: false,
            changed: false,
            removed: false,
            running: false,
            kept: false,
        }
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// The state to save, without secrets: the engine's (see [`Engine::save`]), the group's id,
    /// whether the store has it, whether this device has read it and whether it was removed. The
    /// device key, the epoch keys and the write token go in the keychain.
    pub fn save(&self) -> String {
        json!({"engine": self.engine.save(), "group": store::b64(&self.group.id),
               "exists": self.exists, "read": self.read, "removed": self.removed})
        .to_string()
    }

    /// A driver from [`Driver::save`]'s state and the secrets from the keychain.
    pub fn load(
        saved: &str,
        device_key: DeviceKey,
        keys: Vec<EpochKeys>,
        token: Key,
    ) -> Result<Driver, LoadError> {
        let bad = |what: &str| LoadError(what.to_string());
        let v: Value = serde_json::from_str(saved).map_err(|_| bad("not JSON"))?;
        let id = v["group"]
            .as_str()
            .and_then(store::unb64)
            .and_then(|id| id.try_into().ok())
            .ok_or_else(|| bad("group"))?;
        let exists = v["exists"].as_bool().ok_or_else(|| bad("exists"))?;
        let engine = Engine::load(
            v["engine"].as_str().ok_or_else(|| bad("engine"))?,
            device_key,
            keys,
        )?;
        let mut driver = Driver::new(engine, Group { id, token }, exists);
        driver.read = v["read"].as_bool().unwrap_or(false);
        // The key file that said so is known already, so no later check would see it again.
        driver.removed = v["removed"].as_bool().unwrap_or(false);
        Ok(driver)
    }

    /// For local edits, and the group's devices and recovery. Not during a check.
    pub fn engine_mut(&mut self) -> &mut Engine {
        &mut self.engine
    }

    pub fn group(&self) -> &Group {
        &self.group
    }

    /// Whether the store has the group, for the shell to save next to the engine's state.
    pub fn exists(&self) -> bool {
        self.exists
    }

    /// Whether this device has read the group's files at least once since it joined or started
    /// it, so its records have what the group had: until then, what other devices made is
    /// missing from them (a joining device's profiles wait for it, docs/design.md §8.3).
    pub fn has_read(&self) -> bool {
        self.read
    }

    /// Whether the records changed since the last call: the shell updates its models.
    pub fn take_changed(&mut self) -> bool {
        std::mem::take(&mut self.changed)
    }

    /// What the check is doing now, between two steps: the request about to go out (or the last
    /// one, once it is done) says which [`Stage`]. A file being downloaded counts as not read yet.
    pub fn progress(&self) -> Progress {
        let stage = if !self.running {
            Stage::Idle
        } else {
            match self.waiting {
                Waiting::Nothing
                | Waiting::Challenge
                | Waiting::Create
                | Waiting::Head
                | Waiting::List => Stage::Connecting,
                Waiting::File(_) | Waiting::Fetch(_) => Stage::Receiving,
                Waiting::Put(_)
                | Waiting::Address(_)
                | Waiting::Upload(..)
                | Waiting::Commit(_) => Stage::Sending,
                Waiting::Delete(_) | Waiting::Keep => Stage::Finishing,
            }
        };
        if stage != Stage::Receiving {
            return Progress {
                stage,
                ..Progress::default()
            };
        }
        let left = u32::try_from(self.to_fetch.len()).unwrap_or(u32::MAX);
        Progress {
            stage,
            // The file downloading now is one of those not read yet.
            done: self.listed.saturating_sub(left).saturating_sub(1),
            total: self.listed,
        }
    }

    /// Starts a check. A check already running starts over.
    pub fn start(&mut self) {
        self.waiting = Waiting::Nothing;
        self.to_fetch.clear();
        self.listed = 0;
        self.bodies.clear();
        self.to_delete.clear();
        self.uploaded = false;
        self.full = false;
        self.freed = false;
        self.retried = false;
        self.kept = false;
        self.running = true;
    }

    /// The next step, given the answer to the last request (`None` right after
    /// [`Driver::start`]), at wall-clock `now` in milliseconds.
    pub fn next(&mut self, crypto: &dyn Crypto, answer: Option<Response>, now: u64) -> Step {
        if self.removed {
            self.running = false;
            return Step::Removed;
        }
        if !self.running {
            return Step::Done(Outcome::Checked);
        }
        let step = self.step(crypto, answer, now);
        if !matches!(step, Step::Send(_)) {
            self.running = false;
        }
        step
    }

    fn step(&mut self, crypto: &dyn Crypto, answer: Option<Response>, now: u64) -> Step {
        let waiting = std::mem::replace(&mut self.waiting, Waiting::Nothing);
        let step = match (waiting, answer) {
            (Waiting::Nothing, _) => Ok(self.begin()),
            (waiting, Some(answer)) => self.answered(crypto, waiting, &answer, now),
            // A step that wanted an answer and got none: as if the store didn't answer.
            (_, None) => Err(StoreError::Unreachable),
        };
        match step {
            Ok(Some(step)) => step,
            Ok(None) => self.after_reading(crypto, now),
            Err(err) => self.failed(err),
        }
    }

    fn send(&mut self, waiting: Waiting, request: Request) -> Option<Step> {
        self.waiting = waiting;
        Some(Step::Send(request))
    }

    fn begin(&mut self) -> Option<Step> {
        if !self.exists {
            return self.send(Waiting::Challenge, store::challenge(Purpose::Group));
        }
        self.send(Waiting::Head, self.group.head())
    }

    /// Handles an answer. `Ok(None)`: reading is over, go on to writing.
    fn answered(
        &mut self,
        crypto: &dyn Crypto,
        waiting: Waiting,
        answer: &Response,
        now: u64,
    ) -> Result<Option<Step>, StoreError> {
        match waiting {
            Waiting::Nothing => unreachable!("handled by next"),
            Waiting::Challenge => {
                let challenge = store::read_challenge(answer)?;
                let nonce =
                    store::solve(crypto, &challenge).ok_or(StoreError::Unexpected("challenge"))?;
                let create = self.group.create(crypto, &challenge.challenge, nonce);
                Ok(self.send(Waiting::Create, create))
            }
            Waiting::Create => {
                match store::read_done(answer) {
                    Ok(()) => {}
                    // Made already: by this device, when the answer got lost.
                    Err(err) if err.code() == Some(&Code::GroupExists) => {}
                    Err(err) => return Err(err),
                }
                self.exists = true;
                Ok(self.send(Waiting::Head, self.group.head()))
            }
            Waiting::Head => {
                let head = store::read_head(answer)?;
                if head.cursor < self.engine.cursor() {
                    // The store's group is newer than what this device read: it was lost and
                    // made again.
                    self.engine.route_lost();
                }
                if head.cursor == self.engine.cursor() {
                    return Ok(None);
                }
                Ok(self.send(Waiting::List, self.group.list(self.engine.cursor(), None)))
            }
            Waiting::List => {
                let list = store::read_list(answer)?;
                let last = list.files.last().map(|f| f.cursor);
                // Which to fetch is decided as each is reached, in cursor order: skipping a
                // known file moves the cursor past it, so never before the files ahead of it
                // were read.
                self.listed = self
                    .listed
                    .saturating_add(u32::try_from(list.files.len()).unwrap_or(u32::MAX));
                self.to_fetch.extend(list.files);
                self.bodies.extend(list.bodies);
                if list.more {
                    if let Some(after) = last {
                        return Ok(self.send(Waiting::List, self.group.list(after, None)));
                    }
                }
                Ok(self.fetch_next(crypto, now))
            }
            Waiting::File(entry) => match store::read_download(answer) {
                Ok(Download::File(bytes)) => {
                    let bytes = store::whole(bytes, entry.size)?;
                    self.read(crypto, &entry, &bytes, now);
                    Ok(self.fetch_next(crypto, now))
                }
                Ok(Download::Fetch(location)) => {
                    Ok(self.send(Waiting::Fetch(entry), store::fetch(&location)))
                }
                Err(err) if err.code() == Some(&Code::NoFile) => {
                    self.engine.gone(&entry);
                    Ok(self.fetch_next(crypto, now))
                }
                Err(err) => Err(err),
            },
            // Deleted between the redirect and the download (a snapshot replaced it).
            Waiting::Fetch(entry) if store::is_gone(answer) => {
                self.engine.gone(&entry);
                Ok(self.fetch_next(crypto, now))
            }
            Waiting::Fetch(entry) => {
                let bytes = store::read_bytes(answer).map_err(|_| StoreError::Unreachable)?;
                let bytes = store::whole(bytes, entry.size)?;
                self.read(crypto, &entry, &bytes, now);
                Ok(self.fetch_next(crypto, now))
            }
            Waiting::Put(upload) => match store::read_cursor(answer) {
                Ok(cursor) => {
                    self.confirmed(cursor);
                    Ok(self.write(crypto, now))
                }
                Err(err) if err.code() == Some(&Code::TooLarge) => {
                    self.via_address = true;
                    Ok(self.upload(crypto, upload))
                }
                Err(err) => self.upload_refused(crypto, err, now),
            },
            Waiting::Address(upload) => match store::read_upload_address(answer) {
                Ok(address) => {
                    let request = store::upload(&address, upload.bytes.clone());
                    Ok(self.send(Waiting::Upload(upload, address), request))
                }
                Err(err) => self.upload_refused(crypto, err, now),
            },
            Waiting::Upload(upload, address) => {
                if !(200..300).contains(&answer.status) {
                    return Err(StoreError::Unreachable);
                }
                let commit = self.group.commit(crypto, &upload.name, &address.upload);
                Ok(self.send(Waiting::Commit(upload), commit))
            }
            Waiting::Commit(_) => match store::read_cursor(answer) {
                Ok(cursor) => {
                    self.confirmed(cursor);
                    Ok(self.write(crypto, now))
                }
                Err(err) => self.upload_refused(crypto, err, now),
            },
            Waiting::Delete(name) => {
                store::read_done(answer)?;
                self.engine.deleted(&name);
                self.freed |= self.full;
                Ok(self.delete_next(crypto, now))
            }
            Waiting::Keep => {
                let again = match store::read_kept(answer) {
                    Ok(again) => again,
                    // A store from before the call: removing by hash is all it has.
                    Err(err) if store::is_unsupported(&err) => None,
                    Err(err) => return Err(err),
                };
                let again_ms = again.map(|seconds| seconds.saturating_mul(1000));
                self.engine.tokens_kept(again_ms, now);
                Ok(Some(self.done()))
            }
        }
    }

    /// An upload the store refused (or that didn't get through).
    fn upload_refused(
        &mut self,
        crypto: &dyn Crypto,
        err: StoreError,
        now: u64,
    ) -> Result<Option<Step>, StoreError> {
        match err.code() {
            // Its name is listed already: file names are random, so it is this very file, sent
            // before when the answer got lost. Its cursor comes with the next list.
            Some(Code::FileExists) => {
                self.confirmed(UNKNOWN_CURSOR);
                Ok(self.write(crypto, now))
            }
            // No room: the file wasn't kept, so it goes back to waiting (changes made since go up
            // first next time, rather than behind it). Deleting what can go is the only way the
            // group gets room again. `too_large` here is a file bigger than a whole group.
            Some(Code::GroupFull | Code::TooLarge) => {
                self.engine.upload_failed();
                self.full = true;
                self.to_delete = self.engine.deletions(now).into();
                Ok(self.delete_next(crypto, now))
            }
            _ => Err(err),
        }
    }

    fn read(&mut self, crypto: &dyn Crypto, entry: &FileEntry, bytes: &[u8], now: u64) {
        match self.engine.received(crypto, entry, bytes, now) {
            Received::Changed => self.changed = true,
            Received::Removed => self.removed = true,
            Received::Read | Received::Unreadable(_) => {}
        }
    }

    /// The next listed file to read: one whose contents came with the list is read here, the
    /// next one is downloaded. `None` once all are read.
    fn fetch_next(&mut self, crypto: &dyn Crypto, now: u64) -> Option<Step> {
        loop {
            if self.removed {
                return Some(Step::Removed);
            }
            let entry = self.to_fetch.pop_front()?;
            if !self.engine.listed(&entry) {
                self.bodies.remove(&entry.name);
                continue;
            }
            // A body that isn't the listed size is downloaded instead.
            match self
                .bodies
                .remove(&entry.name)
                .map(|b| store::whole(b, entry.size))
            {
                Some(Ok(bytes)) => self.read(crypto, &entry, &bytes, now),
                _ => {
                    let request = self.group.get_file(&entry.name);
                    return self.send(Waiting::File(entry), request);
                }
            }
        }
    }

    /// Reading is done: write.
    fn after_reading(&mut self, crypto: &dyn Crypto, now: u64) -> Step {
        self.read = true;
        let own = store::token_hash(crypto, &self.group.token);
        self.engine.keep_token_hash(&own, now);
        self.write(crypto, now)
            .unwrap_or(Step::Done(Outcome::Checked))
    }

    fn write(&mut self, crypto: &dyn Crypto, now: u64) -> Option<Step> {
        if self.engine.is_removed() {
            self.removed = true;
            return Some(Step::Removed);
        }
        match self.engine.next_upload(crypto, now) {
            Some(upload) => self.upload(crypto, upload),
            None => {
                self.to_delete = self.engine.deletions(now).into();
                self.delete_next(crypto, now)
            }
        }
    }

    fn upload(&mut self, crypto: &dyn Crypto, upload: Upload) -> Option<Step> {
        if self.via_address || upload.bytes.len() > store::INLINE_MAX {
            let request =
                self.group
                    .upload_address(crypto, &upload.name, upload.bytes.len() as u64);
            return self.send(Waiting::Address(upload), request);
        }
        let request = self
            .group
            .put_file(crypto, &upload.name, upload.bytes.clone());
        self.send(Waiting::Put(upload), request)
    }

    fn confirmed(&mut self, cursor: u64) {
        self.engine.uploaded(cursor);
        self.uploaded = true;
    }

    fn delete_next(&mut self, crypto: &dyn Crypto, now: u64) -> Option<Step> {
        match self.to_delete.pop_front() {
            Some(name) => {
                let request = self.group.delete_file(&name);
                self.send(Waiting::Delete(name), request)
            }
            // Deleting made room: the upload tries again, once.
            None if self.full && self.freed && !self.retried => {
                self.retried = true;
                self.full = false;
                self.freed = false;
                self.write(crypto, now)
            }
            None => Some(self.keep_tokens(crypto, now)),
        }
    }

    /// Writing is done: once a device was removed, keep only the group's store tokens
    /// ([`Engine::tokens_to_keep`]), then end.
    fn keep_tokens(&mut self, crypto: &dyn Crypto, now: u64) -> Step {
        if !self.kept {
            if let Some(hashes) = self.engine.tokens_to_keep(now) {
                self.kept = true;
                let request = self.group.keep_tokens(crypto, &hashes);
                self.waiting = Waiting::Keep;
                return Step::Send(request);
            }
        }
        self.done()
    }

    fn done(&self) -> Step {
        // An upload that didn't fit waits for the next check, when there may be room.
        Step::Done(if self.full {
            Outcome::Full
        } else if self.uploaded {
            Outcome::Uploaded
        } else {
            Outcome::Checked
        })
    }

    fn failed(&mut self, err: StoreError) -> Step {
        self.to_fetch.clear();
        self.bodies.clear();
        self.to_delete.clear();
        match err {
            StoreError::Refused {
                code, retry_after, ..
            } => match code {
                Code::WrongToken => {
                    self.removed = true;
                    Step::Removed
                }
                Code::NoGroup => {
                    // The store lost the group: make it again and start over with a snapshot.
                    self.exists = false;
                    self.engine.route_lost();
                    Step::Done(Outcome::Uploaded)
                }
                code if code.is_temporary() => {
                    Step::Done(retry_after.map_or(Outcome::Unreachable, Outcome::RetryAfter))
                }
                _ => Step::Done(Outcome::Unreachable),
            },
            StoreError::Unreachable | StoreError::Unexpected(_) => Step::Done(Outcome::Unreachable),
        }
    }
}

/// A new device's write token for the store, and its hash for its device record.
pub fn new_device_token(crypto: &dyn Crypto) -> (Key, String) {
    let token = store::new_token(crypto);
    let hash = store::token_hash(crypto, &token);
    (token, hash)
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::super::crypto::fake::FakeCrypto;
    use super::super::fake_store::{json_answer, refuse, FakeStore};
    use super::super::keys::{DeviceKey, EpochKeys};
    use super::super::records::Kind;
    use super::super::store::{b64, Method};
    use super::*;

    const T0: u64 = 1_700_000_000_000;

    /// Runs one whole check; answers the outcome.
    fn check(c: &FakeCrypto, store: &mut FakeStore, d: &mut Driver, now: u64) -> Step {
        d.start();
        let mut answer = None;
        for _ in 0..500 {
            match d.next(c, answer.take(), now) {
                Step::Send(request) => answer = Some(store.answer(&request)),
                done => return done,
            }
        }
        panic!("a check that doesn't end");
    }

    fn keys(c: &FakeCrypto) -> EpochKeys {
        EpochKeys::derive(c, 1, [3; 32])
    }

    /// A device of the group with id `[9; 16]` and its own token.
    fn device(c: &FakeCrypto, name: &str, token: u8, exists: bool) -> Driver {
        let mut engine = Engine::new(name, DeviceKey::generate(c), keys(c));
        engine.register(name, "macos", &store::token_hash(c, &[token; 32]), T0);
        let group = Group {
            id: [9; 16],
            token: [token; 32],
        };
        Driver::new(engine, group, exists)
    }

    fn pair(c: &FakeCrypto, store: &mut FakeStore) -> (Driver, Driver) {
        let mut a = device(c, "a", 1, false);
        assert_eq!(check(c, store, &mut a, T0), Step::Done(Outcome::Uploaded));
        assert!(a.exists());
        let b = device(c, "b", 2, true);
        store.add_token(b.group(), &b.group().token.clone());
        (a, b)
    }

    fn edit(d: &mut Driver, id: &str, value: i64, now: u64) {
        d.engine_mut()
            .edit(id, Kind::Setting, "value", json!(value), now);
    }

    fn value(d: &Driver, id: &str) -> Option<Value> {
        d.engine().records().get(id)?.value("value").cloned()
    }

    #[test]
    fn two_devices_sync_through_the_store() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        assert_eq!(store.requests[..3].len(), 3);
        assert!(store.requests[0].starts_with("GET v1/challenge"));
        assert_eq!(store.requests[1], "POST v1/groups");

        edit(&mut a, "x", 1, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        assert_eq!(
            check(&c, &mut store, &mut b, T0 + 2),
            Step::Done(Outcome::Uploaded)
        );
        assert_eq!(value(&b, "x"), Some(json!(1)));
        assert!(b.take_changed());
        assert!(!b.take_changed());

        edit(&mut b, "y", 2, T0 + 3);
        check(&c, &mut store, &mut b, T0 + 3);
        check(&c, &mut store, &mut a, T0 + 4);
        assert_eq!(value(&a, "y"), Some(json!(2)));

        // Nothing new: one head and done.
        store.requests.clear();
        assert_eq!(
            check(&c, &mut store, &mut a, T0 + 5),
            Step::Done(Outcome::Checked)
        );
        assert_eq!(store.requests.len(), 1);
        assert!(store.requests[0].ends_with("/head"));
        // Outside a check, nothing to do.
        assert_eq!(a.next(&c, None, T0), Step::Done(Outcome::Checked));
    }

    #[test]
    fn downloads_follow_redirects_and_lists_come_in_pages() {
        let c = FakeCrypto::default();
        let mut store = FakeStore {
            redirect: true,
            page: 1,
            ..FakeStore::default()
        };
        let (mut a, mut b) = pair(&c, &mut store);
        for i in 0..3 {
            edit(&mut a, &format!("k{i}"), i, T0 + 1);
            check(&c, &mut store, &mut a, T0 + 1);
        }
        check(&c, &mut store, &mut b, T0 + 2);
        for i in 0..3 {
            assert_eq!(value(&b, &format!("k{i}")), Some(json!(i)));
        }
        assert!(store.requests.iter().any(|r| r.starts_with("GET blobs/")));
    }

    #[test]
    fn files_whose_contents_come_with_the_list_need_no_download() {
        let c = FakeCrypto::default();
        let mut store = FakeStore {
            bodies: true,
            page: 2,
            ..FakeStore::default()
        };
        let (mut a, mut b) = pair(&c, &mut store);
        for i in 0..5 {
            edit(&mut a, &format!("k{i}"), i, T0 + 1);
            check(&c, &mut store, &mut a, T0 + 1);
        }
        store.requests.clear();
        check(&c, &mut store, &mut b, T0 + 2);
        for i in 0..5 {
            assert_eq!(value(&b, &format!("k{i}")), Some(json!(i)));
        }
        let lists = store
            .requests
            .iter()
            .filter(|r| r.contains("/files?"))
            .count();
        let downloads = store
            .requests
            .iter()
            .filter(|r| r.starts_with("GET") && r.contains("/files/"))
            .count();
        assert!(lists >= 3, "{:?}", store.requests);
        assert_eq!(downloads, 0, "{:?}", store.requests);
    }

    #[test]
    fn a_listed_body_that_isnt_the_listed_size_is_downloaded() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        edit(&mut a, "x", 1, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        b.start();
        let mut answer = None;
        let mut downloads = 0;
        for _ in 0..500 {
            match b.next(&c, answer.take(), T0 + 2) {
                Step::Send(request) => {
                    let mut reply = store.answer(&request);
                    if request.path.contains("/files?") {
                        // Each listed file comes with a body one byte short.
                        let mut list: Value = serde_json::from_slice(&reply.body).unwrap();
                        for f in list["files"].as_array_mut().unwrap() {
                            f["body"] = json!(store::b64(&[0; 1]));
                        }
                        reply.body = serde_json::to_vec(&list).unwrap();
                    }
                    if request.method == store::Method::Get && request.path.contains("/files/") {
                        downloads += 1;
                    }
                    answer = Some(reply);
                }
                done => {
                    assert_eq!(done, Step::Done(Outcome::Uploaded));
                    break;
                }
            }
        }
        assert_eq!(value(&b, "x"), Some(json!(1)));
        assert!(downloads > 0);
    }

    #[test]
    fn a_store_that_refuses_large_files_inline_gets_them_through_an_address() {
        let c = FakeCrypto::default();
        let mut store = FakeStore {
            inline_max: 100,
            ..FakeStore::default()
        };
        let (mut a, mut b) = pair(&c, &mut store);
        edit(&mut a, "x", 1, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        assert!(store.requests.iter().any(|r| r.ends_with("/upload")));
        assert!(store.requests.iter().any(|r| r.ends_with("/commit")));
        check(&c, &mut store, &mut b, T0 + 2);
        assert_eq!(value(&b, "x"), Some(json!(1)));
    }

    #[test]
    fn a_removed_device_is_told() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (_a, mut b) = pair(&c, &mut store);
        let mut stranger = device(&c, "s", 5, true);
        assert_eq!(check(&c, &mut store, &mut stranger, T0), Step::Removed);
        assert_eq!(stranger.next(&c, None, T0), Step::Removed);
        // b, with its token, is fine.
        assert_ne!(check(&c, &mut store, &mut b, T0), Step::Removed);
    }

    #[test]
    fn a_device_left_out_of_a_new_epoch_is_told() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        check(&c, &mut store, &mut b, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 2);
        // a removes b, but its token stays (as on own storage, or with a token it hid).
        a.engine_mut().remove("b", T0 + 3);
        check(&c, &mut store, &mut a, T0 + 3);
        store.add_token(b.group(), &b.group().token.clone());
        assert_eq!(a.engine().current_keys().epoch, 2);
        assert_eq!(check(&c, &mut store, &mut b, T0 + 4), Step::Removed);
    }

    /// a, b and c, each knowing the others' records; b has let in a token no record names.
    fn three_with_a_hidden_token(c: &FakeCrypto, store: &mut FakeStore) -> [Driver; 3] {
        let (mut a, mut b) = pair(c, store);
        let mut third = device(c, "c", 3, true);
        store.add_token(third.group(), &[3; 32]);
        check(c, store, &mut b, T0 + 1);
        check(c, store, &mut third, T0 + 2);
        check(c, store, &mut a, T0 + 3);
        check(c, store, &mut b, T0 + 4);
        check(c, store, &mut third, T0 + 5);
        store.add_token(b.group(), &[8; 32]);
        [a, b, third]
    }

    fn keeps(store: &FakeStore, from: usize) -> usize {
        store.requests[from..]
            .iter()
            .filter(|r| r.starts_with("POST") && r.ends_with("/tokens/keep"))
            .count()
    }

    #[test]
    fn removing_a_device_takes_every_token_it_let_in_off_the_store() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let [mut a, b, third] = three_with_a_hidden_token(&c, &mut store);
        let hash = a.engine_mut().remove("b", T0 + 10);
        assert_eq!(hash, Some(store::token_hash(&c, &[2; 32])));
        let from = store.requests.len();
        assert_eq!(
            check(&c, &mut store, &mut a, T0 + 10),
            Step::Done(Outcome::Uploaded)
        );
        assert_eq!(keeps(&store, from), 1);
        for (token, kept) in [
            ([1; 32], true),
            ([3; 32], true),
            ([2; 32], false),
            ([8; 32], false),
        ] {
            assert_eq!(store.has_token(a.group(), &token), kept);
        }
        // Once.
        let from = store.requests.len();
        check(&c, &mut store, &mut a, T0 + 11);
        assert_eq!(keeps(&store, from), 0);
        drop((b, third));
    }

    #[test]
    fn a_device_keeps_the_groups_tokens_after_reading_that_another_removed_one() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let [mut a, _b, mut third] = three_with_a_hidden_token(&c, &mut store);
        // a's store can't keep tokens (or a is a version that doesn't): b's stay there.
        store.no_keep = true;
        a.engine_mut().remove("b", T0 + 10);
        check(&c, &mut store, &mut a, T0 + 10);
        assert!(store.has_token(a.group(), &[8; 32]));
        // Asked once, it isn't asked again.
        let from = store.requests.len();
        check(&c, &mut store, &mut a, T0 + 11);
        assert_eq!(keeps(&store, from), 0);
        // c, reading the removal, has a store that can.
        store.no_keep = false;
        check(&c, &mut store, &mut third, T0 + 12);
        assert!(!store.has_token(a.group(), &[8; 32]));
        assert!(!store.has_token(a.group(), &[2; 32]));
        assert!(store.has_token(a.group(), &[1; 32]));
    }

    #[test]
    fn tokens_kept_for_being_new_are_kept_again_once_they_are_old() {
        let c = FakeCrypto::default();
        let mut store = FakeStore {
            keep_again_after: Some(60),
            ..FakeStore::default()
        };
        let [mut a, _b, _c] = three_with_a_hidden_token(&c, &mut store);
        a.engine_mut().remove("b", T0 + 10);
        check(&c, &mut store, &mut a, T0 + 10);
        store.keep_again_after = None;
        let from = store.requests.len();
        check(&c, &mut store, &mut a, T0 + 10 + 59_999);
        assert_eq!(keeps(&store, from), 0);
        check(&c, &mut store, &mut a, T0 + 10 + 60_000);
        assert_eq!(keeps(&store, from), 1);
        check(&c, &mut store, &mut a, T0 + 10 + 120_000);
        assert_eq!(keeps(&store, from), 1);
    }

    #[test]
    fn keeping_tokens_that_fails_is_tried_again_next_check() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let [mut a, _b, _c] = three_with_a_hidden_token(&c, &mut store);
        a.engine_mut().remove("b", T0 + 10);
        a.start();
        let mut answer = None;
        let outcome = loop {
            match a.next(&c, answer.take(), T0 + 10) {
                Step::Send(r) if r.path.ends_with("/tokens/keep") => {
                    answer = Some(refuse(503, "busy"));
                }
                Step::Send(r) => answer = Some(store.answer(&r)),
                done => break done,
            }
        };
        assert_eq!(outcome, Step::Done(Outcome::Unreachable));
        assert!(store.has_token(a.group(), &[8; 32]));
        check(&c, &mut store, &mut a, T0 + 11);
        assert!(!store.has_token(a.group(), &[8; 32]));
    }

    #[test]
    fn a_device_whose_record_another_wrote_over_keeps_its_token() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let [mut a, mut b, mut third] = three_with_a_hidden_token(&c, &mut store);
        // b, stolen, writes over c's token hash before it is removed; c puts it back.
        b.engine_mut().edit(
            "c",
            Kind::Device,
            super::super::engine::DEVICE_TOKEN_HASH,
            json!("x"),
            T0 + 6,
        );
        check(&c, &mut store, &mut b, T0 + 6);
        check(&c, &mut store, &mut third, T0 + 7);
        check(&c, &mut store, &mut a, T0 + 8);
        a.engine_mut().remove("b", T0 + 10);
        check(&c, &mut store, &mut a, T0 + 10);
        assert!(store.has_token(a.group(), &[3; 32]));
        assert_ne!(check(&c, &mut store, &mut third, T0 + 11), Step::Removed);
    }

    #[test]
    fn a_store_that_lost_the_group_gets_it_back_with_a_snapshot() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, _b) = pair(&c, &mut store);
        edit(&mut a, "x", 1, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        store.groups.clear();
        assert_eq!(
            check(&c, &mut store, &mut a, T0 + 2),
            Step::Done(Outcome::Uploaded)
        );
        assert!(!a.exists());
        check(&c, &mut store, &mut a, T0 + 3);
        assert!(a.exists());
        assert!(store.files(a.group()) > 0);
        let mut fresh = device(&c, "f", 7, true);
        store.add_token(fresh.group(), &[7; 32]);
        check(&c, &mut store, &mut fresh, T0 + 4);
        assert_eq!(value(&fresh, "x"), Some(json!(1)));
    }

    #[test]
    fn a_group_made_already_is_fine() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (_a, _b) = pair(&c, &mut store);
        // Another device of the group that believes the group isn't there yet.
        let mut again = device(&c, "a2", 1, false);
        assert_eq!(
            check(&c, &mut store, &mut again, T0),
            Step::Done(Outcome::Uploaded)
        );
        assert!(again.exists());
    }

    #[test]
    fn refusals_and_silence_end_the_check_with_the_right_outcome() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, _b) = pair(&c, &mut store);
        let mut with = |inject: Response| {
            store.inject = Some(inject);
            check(&c, &mut store, &mut a, T0 + 9)
        };
        let mut limited = refuse(429, "rate_limited");
        limited.headers.push(("Retry-After".into(), "120".into()));
        assert_eq!(with(limited), Step::Done(Outcome::RetryAfter(120)));
        assert_eq!(with(refuse(503, "busy")), Step::Done(Outcome::Unreachable));
        assert_eq!(
            with(refuse(400, "bad_request")),
            Step::Done(Outcome::Unreachable)
        );
        assert_eq!(with(Response::default()), Step::Done(Outcome::Unreachable));
        assert_eq!(
            with(json_answer(200, json!("odd"))),
            Step::Done(Outcome::Unreachable)
        );
        // A step that wanted an answer and got none.
        a.start();
        let Step::Send(_) = a.next(&c, None, T0) else {
            panic!("a request");
        };
        assert_eq!(a.next(&c, None, T0), Step::Done(Outcome::Unreachable));
    }

    #[test]
    fn a_file_gone_before_it_was_fetched_is_skipped() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        edit(&mut a, "x", 1, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        // b lists, then the file goes before b fetches it.
        b.start();
        let mut answer = None;
        loop {
            match b.next(&c, answer.take(), T0 + 2) {
                Step::Send(r) if r.method == Method::Get && r.path.contains("/files/") => {
                    answer = Some(refuse(404, "no_file"));
                }
                Step::Send(r) => answer = Some(store.answer(&r)),
                _ => break,
            }
        }
        assert_eq!(value(&b, "x"), None);
        assert!(b.engine().cursor() >= 2);
    }

    #[test]
    fn a_driver_saves_and_loads_without_its_secrets() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, _b) = pair(&c, &mut store);
        edit(&mut a, "x", 1, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        let saved = a.save();
        assert!(!saved.contains(&b64(&a.group().token)));
        let key = a.engine().device_key().clone();
        let mut loaded = Driver::load(&saved, key.clone(), a.engine().all_keys(), [1; 32]).unwrap();
        assert_eq!(loaded.group(), a.group());
        assert!(loaded.exists());
        assert_eq!(loaded.save(), saved);
        assert_eq!(
            check(&c, &mut store, &mut loaded, T0 + 2),
            Step::Done(Outcome::Checked)
        );
        for (bad, why) in [
            ("nope", "not JSON"),
            (r#"{"group": "short"}"#, "group"),
            (r#"{"group": "CQkJCQkJCQkJCQkJCQkJCQ"}"#, "exists"),
            (
                r#"{"group": "CQkJCQkJCQkJCQkJCQkJCQ", "exists": true}"#,
                "engine",
            ),
        ] {
            let err = Driver::load(bad, key.clone(), vec![keys(&c)], [1; 32]).unwrap_err();
            assert_eq!(err, LoadError(why.into()), "{bad}");
        }
    }

    #[test]
    fn a_device_has_read_the_group_once_a_check_got_through_reading() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        assert!(a.has_read());
        edit(&mut a, "x", 1, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        // A joined device hasn't, and a check the store didn't answer doesn't change that.
        assert!(!b.has_read());
        b.start();
        assert!(matches!(b.next(&c, None, T0 + 2), Step::Send(_)));
        assert_eq!(b.next(&c, None, T0 + 2), Step::Done(Outcome::Unreachable));
        assert!(!b.has_read());
        check(&c, &mut store, &mut b, T0 + 3);
        assert!(b.has_read());
        assert_eq!(value(&b, "x"), Some(json!(1)));
        // Saved and loaded with it; a state saved without it hasn't read.
        let key = b.engine().device_key().clone();
        let loaded = Driver::load(&b.save(), key.clone(), b.engine().all_keys(), [2; 32]).unwrap();
        assert!(loaded.has_read());
        let mut saved: Value = serde_json::from_str(&b.save()).unwrap();
        saved.as_object_mut().unwrap().remove("read");
        let loaded = Driver::load(&saved.to_string(), key, b.engine().all_keys(), [2; 32]).unwrap();
        assert!(!loaded.has_read());
    }

    /// Runs one whole check, each request answered by `answer` (which can ask the store).
    fn check_with(
        c: &FakeCrypto,
        store: &mut FakeStore,
        d: &mut Driver,
        now: u64,
        mut answer: impl FnMut(&mut FakeStore, &Request) -> Response,
    ) -> Step {
        d.start();
        let mut last = None;
        for _ in 0..500 {
            match d.next(c, last.take(), now) {
                Step::Send(request) => last = Some(answer(store, &request)),
                done => return done,
            }
        }
        panic!("a check that doesn't end");
    }

    fn is_file_get(r: &Request) -> bool {
        r.method == Method::Get && r.path.contains("/files/")
    }

    #[test]
    fn upload_addresses_lose_the_headers_the_network_stack_sets() {
        let c = FakeCrypto::default();
        let mut store = FakeStore {
            inline_max: 100,
            address_headers: vec![
                ("Content-Length".into(), "999".into()),
                ("host".into(), "s3.example".into()),
                ("x-amz-acl".into(), "private".into()),
            ],
            ..FakeStore::default()
        };
        let (mut a, mut b) = pair(&c, &mut store);
        edit(&mut a, "x", 1, T0 + 1);
        let mut sent = Vec::new();
        let step = check_with(&c, &mut store, &mut a, T0 + 1, |s, r| {
            if r.path.starts_with("uploads/") {
                sent.push(r.headers.clone());
            }
            s.answer(r)
        });
        assert_eq!(step, Step::Done(Outcome::Uploaded));
        assert!(!sent.is_empty());
        for headers in sent {
            assert_eq!(headers, [("x-amz-acl".to_string(), "private".to_string())]);
        }
        check(&c, &mut store, &mut b, T0 + 2);
        assert_eq!(value(&b, "x"), Some(json!(1)));
    }

    #[test]
    fn a_known_file_listed_after_one_not_yet_read_waits_for_it() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        check(&c, &mut store, &mut b, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        // b's file lands while a's check is between reading and writing, so a's own file comes
        // after one a hasn't read.
        edit(&mut a, "mine", 1, T0 + 2);
        edit(&mut b, "theirs", 2, T0 + 2);
        let mut b_checked = false;
        check_with(&c, &mut store, &mut a, T0 + 2, |s, r| {
            if r.method == Method::Put && !b_checked {
                b_checked = true;
                check(&c, s, &mut b, T0 + 2);
            }
            s.answer(r)
        });
        assert!(b_checked);
        assert_eq!(value(&a, "theirs"), None);
        // The next check lists b's file, then a's own; fetching b's fails once.
        let mut failed = false;
        let step = check_with(&c, &mut store, &mut a, T0 + 3, |s, r| {
            if is_file_get(r) && !failed {
                failed = true;
                return Response::default();
            }
            s.answer(r)
        });
        assert!(failed);
        assert_eq!(step, Step::Done(Outcome::Unreachable));
        check(&c, &mut store, &mut a, T0 + 4);
        assert_eq!(value(&a, "theirs"), Some(json!(2)));
    }

    #[test]
    fn a_download_cut_short_is_read_again() {
        for redirect in [false, true] {
            let c = FakeCrypto::default();
            let mut store = FakeStore {
                redirect,
                ..FakeStore::default()
            };
            let (mut a, mut b) = pair(&c, &mut store);
            edit(&mut a, "x", 1, T0 + 1);
            check(&c, &mut store, &mut a, T0 + 1);
            // Headers came, then the connection dropped: a 200 with what arrived.
            for cut in [0, 5] {
                let step = check_with(&c, &mut store, &mut b, T0 + 2, |s, r| {
                    let mut answer = s.answer(r);
                    if answer.status == 200 && (r.path.starts_with("blobs/") || is_file_get(r)) {
                        answer.body.truncate(cut);
                    }
                    answer
                });
                assert_eq!(step, Step::Done(Outcome::Unreachable), "{redirect} {cut}");
            }
            check(&c, &mut store, &mut b, T0 + 3);
            assert_eq!(value(&b, "x"), Some(json!(1)), "{redirect}");
        }
    }

    /// The bytes the store holds, for every group.
    fn stored(store: &FakeStore) -> usize {
        store
            .groups
            .values()
            .flat_map(|g| &g.files)
            .map(|f| f.2.len())
            .sum()
    }

    #[test]
    fn a_full_group_deletes_what_it_can_and_tries_again() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, _b) = pair(&c, &mut store);
        // A new read marker a day later, whose older one a failed to delete.
        let day = 24 * 60 * 60 * 1000;
        check_with(&c, &mut store, &mut a, T0 + day, |s, r| {
            if r.method == Method::Delete {
                return Response::default();
            }
            s.answer(r)
        });
        let files = store.files(a.group());
        store.max_bytes = stored(&store);
        edit(&mut a, "x", 1, T0 + day + 1);
        store.requests.clear();
        // Refused, the old marker deleted, and then the edit fits.
        let step = check(&c, &mut store, &mut a, T0 + day + 1);
        assert_eq!(step, Step::Done(Outcome::Uploaded));
        let puts: Vec<_> = store
            .requests
            .iter()
            .filter(|r| r.starts_with("PUT"))
            .collect();
        // The refused file went back to waiting and was sealed again.
        assert_eq!(puts.len(), 2, "{:?}", store.requests);
        assert!(store.requests.iter().any(|r| r.starts_with("DELETE")));
        assert!(!a.engine().has_pending());
        assert_eq!(store.files(a.group()), files);
    }

    #[test]
    fn a_full_group_with_nothing_to_delete_keeps_the_changes_waiting() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, _b) = pair(&c, &mut store);
        let files = store.files(a.group());
        store.max_bytes = stored(&store);
        edit(&mut a, "x", 1, T0 + 1);
        store.requests.clear();
        assert_eq!(
            check(&c, &mut store, &mut a, T0 + 1),
            Step::Done(Outcome::Full)
        );
        // Tried once: nothing could go, so nothing freed room for a second try.
        let puts = store
            .requests
            .iter()
            .filter(|r| r.starts_with("PUT"))
            .count();
        assert_eq!(puts, 1, "{:?}", store.requests);
        assert_eq!(store.files(a.group()), files);
        // The refused file wasn't kept: its edit waits with the ones made since, and they go up
        // together once there is room.
        assert!(a.engine().has_pending());
        edit(&mut a, "y", 2, T0 + 2);
        store.max_bytes = 0;
        store.requests.clear();
        check(&c, &mut store, &mut a, T0 + 3);
        let puts = store
            .requests
            .iter()
            .filter(|r| r.starts_with("PUT"))
            .count();
        assert_eq!(puts, 1, "{:?}", store.requests);
        assert!(!a.engine().has_pending());
        let mut b = device(&c, "b", 2, true);
        store.add_token(b.group(), &b.group().token.clone());
        check(&c, &mut store, &mut b, T0 + 4);
        assert_eq!(value(&b, "x"), Some(json!(1)));
        assert_eq!(value(&b, "y"), Some(json!(2)));
    }

    #[test]
    fn a_file_bigger_than_a_whole_group_counts_as_a_full_group() {
        let c = FakeCrypto::default();
        let mut store = FakeStore {
            inline_max: 1,
            ..FakeStore::default()
        };
        let (mut a, _b) = pair(&c, &mut store);
        edit(&mut a, "x", 1, T0 + 1);
        let step = check_with(&c, &mut store, &mut a, T0 + 1, |s, r| {
            if r.path.ends_with("/upload") {
                return refuse(413, "too_large");
            }
            s.answer(r)
        });
        assert_eq!(step, Step::Done(Outcome::Full));
        assert!(a.engine().has_pending());
    }

    #[test]
    fn a_file_gone_from_its_address_is_moved_past() {
        let c = FakeCrypto::default();
        let mut store = FakeStore {
            redirect: true,
            ..FakeStore::default()
        };
        let (mut a, mut b) = pair(&c, &mut store);
        edit(&mut a, "x", 1, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        // b is sent to each file's address; the first one answers that it isn't there.
        let mut gone = 0;
        let step = check_with(&c, &mut store, &mut b, T0 + 2, |s, r| {
            if r.path.starts_with("blobs/") && gone == 0 {
                gone += 1;
                return Response {
                    status: 404,
                    headers: vec![],
                    body: b"<Error><Code>NoSuchKey</Code></Error>".to_vec(),
                };
            }
            s.answer(r)
        });
        assert_eq!(gone, 1);
        assert!(
            matches!(step, Step::Done(Outcome::Checked | Outcome::Uploaded)),
            "{step:?}"
        );
        assert_eq!(value(&b, "x"), Some(json!(1)));
    }

    #[test]
    fn an_upload_whose_answer_was_lost_counts_as_uploaded() {
        for inline_max in [0, 1] {
            let c = FakeCrypto::default();
            let mut store = FakeStore {
                inline_max,
                ..FakeStore::default()
            };
            let (mut a, mut b) = pair(&c, &mut store);
            edit(&mut a, "x", 1, T0 + 1);
            // The upload lands; its answer doesn't come.
            let step = check_with(&c, &mut store, &mut a, T0 + 1, |s, r| {
                let answer = s.answer(r);
                if r.path.ends_with("/commit")
                    || (r.method == Method::Put && r.path.contains("/files/"))
                {
                    return Response::default();
                }
                answer
            });
            assert_eq!(step, Step::Done(Outcome::Unreachable));
            let files = store.files(a.group());
            assert_ne!(
                check(&c, &mut store, &mut a, T0 + 2),
                Step::Done(Outcome::Unreachable),
                "{inline_max}"
            );
            // Not sent twice, and what comes next goes up.
            assert_eq!(store.files(a.group()), files);
            edit(&mut a, "y", 2, T0 + 3);
            assert_eq!(
                check(&c, &mut store, &mut a, T0 + 3),
                Step::Done(Outcome::Uploaded)
            );
            check(&c, &mut store, &mut b, T0 + 4);
            assert_eq!(value(&b, "x"), Some(json!(1)));
            assert_eq!(value(&b, "y"), Some(json!(2)));
        }
    }

    #[test]
    fn a_removed_device_stays_removed_after_loading() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        check(&c, &mut store, &mut b, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 2);
        a.engine_mut().remove("b", T0 + 3);
        check(&c, &mut store, &mut a, T0 + 3);
        assert_eq!(check(&c, &mut store, &mut b, T0 + 4), Step::Removed);
        let key = b.engine().device_key().clone();
        let mut loaded = Driver::load(&b.save(), key, b.engine().all_keys(), [2; 32]).unwrap();
        assert_eq!(check(&c, &mut store, &mut loaded, T0 + 5), Step::Removed);
    }

    /// Runs one whole check, noting the progress after each step.
    fn check_noting(
        c: &FakeCrypto,
        store: &mut FakeStore,
        d: &mut Driver,
        now: u64,
    ) -> Vec<Progress> {
        d.start();
        let mut seen = vec![d.progress()];
        let mut answer = None;
        for _ in 0..500 {
            let step = d.next(c, answer.take(), now);
            seen.push(d.progress());
            match step {
                Step::Send(request) => answer = Some(store.answer(&request)),
                _ => return seen,
            }
        }
        panic!("a check that doesn't end");
    }

    fn stages(seen: &[Progress]) -> Vec<Stage> {
        let mut stages: Vec<Stage> = seen.iter().map(|p| p.stage).collect();
        stages.dedup();
        stages
    }

    #[test]
    fn a_check_reports_its_progress_as_it_goes() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        assert_eq!(b.progress(), Progress::default());
        for i in 0..3 {
            edit(&mut a, &format!("k{i}"), i, T0 + 1);
            check(&c, &mut store, &mut a, T0 + 1);
        }
        let seen = check_noting(&c, &mut store, &mut b, T0 + 2);
        assert_eq!(
            stages(&seen),
            [
                Stage::Connecting,
                Stage::Receiving,
                Stage::Sending,
                Stage::Idle
            ]
        );
        // The group's files: the first device's register, snapshot and three changes, each
        // counted as read once its download is over.
        let receiving: Vec<(u32, u32)> = seen
            .iter()
            .filter(|p| p.stage == Stage::Receiving)
            .map(|p| (p.done, p.total))
            .collect();
        let total = receiving[0].1;
        assert!(total >= 3);
        assert_eq!(
            receiving,
            (0..total).map(|done| (done, total)).collect::<Vec<_>>()
        );
        // Outside a check: idle, with no count.
        assert_eq!(b.progress(), Progress::default());

        // Nothing new and nothing to send: only connecting.
        check(&c, &mut store, &mut a, T0 + 3);
        check(&c, &mut store, &mut b, T0 + 3);
        let seen = check_noting(&c, &mut store, &mut a, T0 + 3);
        assert_eq!(stages(&seen), [Stage::Connecting, Stage::Idle]);
    }

    #[test]
    fn files_that_come_with_the_list_count_as_read_at_once() {
        let c = FakeCrypto::default();
        let mut store = FakeStore {
            bodies: true,
            ..FakeStore::default()
        };
        let (mut a, mut b) = pair(&c, &mut store);
        for i in 0..3 {
            edit(&mut a, &format!("k{i}"), i, T0 + 1);
            check(&c, &mut store, &mut a, T0 + 1);
        }
        let seen = check_noting(&c, &mut store, &mut b, T0 + 2);
        // Nothing to download: no step receives.
        assert!(!seen.iter().any(|p| p.stage == Stage::Receiving));
        assert_eq!(value(&b, "k2"), Some(json!(2)));
    }

    #[test]
    fn a_check_that_fails_or_starts_over_counts_again() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        for i in 0..2 {
            edit(&mut a, &format!("k{i}"), i, T0 + 1);
            check(&c, &mut store, &mut a, T0 + 1);
        }
        b.start();
        let mut answer = None;
        loop {
            match b.next(&c, answer.take(), T0 + 2) {
                Step::Send(request) => answer = Some(store.answer(&request)),
                step => panic!("ended before receiving: {step:?}"),
            }
            if b.progress().stage == Stage::Receiving {
                break;
            }
        }
        let total = b.progress().total;
        // No answer: the check ends, idle.
        assert!(matches!(b.next(&c, None, T0 + 2), Step::Done(_)));
        assert_eq!(b.progress(), Progress::default());
        // The next check lists the same files again, not on top of the last count.
        let seen = check_noting(&c, &mut store, &mut b, T0 + 3);
        let first = seen.iter().find(|p| p.stage == Stage::Receiving).unwrap();
        assert_eq!((first.done, first.total), (0, total));
    }

    #[test]
    fn making_the_group_and_tidying_report_their_stages() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = device(&c, "a", 1, false);
        let seen = check_noting(&c, &mut store, &mut a, T0);
        assert_eq!(
            stages(&seen),
            [Stage::Connecting, Stage::Sending, Stage::Idle]
        );
        // Deleting a file no device needs any more: finishing.
        let mut d = a.clone();
        d.start();
        d.waiting = Waiting::Delete("old".to_string());
        assert_eq!(d.progress().stage, Stage::Finishing);
        d.waiting = Waiting::Keep;
        assert_eq!(d.progress().stage, Stage::Finishing);
    }

    #[test]
    fn a_new_device_token_and_its_hash() {
        let c = FakeCrypto::default();
        let (token, hash) = new_device_token(&c);
        assert_eq!(hash, store::token_hash(&c, &token));
    }
}

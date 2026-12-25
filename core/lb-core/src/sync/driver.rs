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
//!         Step::GroupGone => break,       // "... and its sync group is gone"
//!     }
//! }
//! ```
//!
//! A check: make the group if the store doesn't have it yet (solving its proof of work),
//! `head`, and when it moved, list and fetch the new files; then upload what the engine has
//! (in the request, or through an upload address for large files and stores that refuse them
//! inline), and delete what it no longer needs. A removal's tokens go off the store before its
//! epoch's key file goes up, so that the removed device can't delete it, and a device that leaves
//! reads the route once more at the end. The group is made again when the store lost it.
//! A refusal that only time fixes, or no answer, ends the check with the right
//! [`Outcome`], keeping everything for the next one.

use std::collections::{BTreeMap, VecDeque};

use serde_json::{json, Value};

use super::crypto::{Crypto, Key};
use super::engine::{Engine, LoadError, Received, Upload};
use super::keys::{DeviceKey, EpochKeys};
use super::records::TOMBSTONE_MILLIS;
use super::schedule::Outcome;
use super::store::{
    self, Code, Download, FileEntry, Group, Purpose, Request, Response, StoreError, UploadAddress,
};

/// What the shell does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Step {
    /// Send this request and pass the answer to the next [`Driver::next`] (a `Response` with
    /// status 0 when there was none).
    Send(Request),
    /// The check is over.
    Done(Outcome),
    /// Another device removed this one: the store refuses its token, or a new epoch's key went to
    /// the others alone.
    Removed,
    /// The store has no group, and this device hasn't reached it for more than a year (the
    /// store deletes a group no device used for a year): sync stops, the data stays, and Settings
    /// → Sync asks for sync to be set up again (docs/design.md §8.4).
    GroupGone,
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

/// How often a device that leaves lists the route again at the end of a check, at most: another
/// that keeps writing can't hold it.
const LEAVING_READS: u32 = 3;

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
    /// The smallest file the store refused in the request (`too_large`): one as large goes
    /// through an address. Smaller ones, read markers and most change files, still go in the
    /// request, in one round trip rather than three.
    refused_inline: Option<usize>,
    uploaded: bool,
    /// The store refused an upload for want of room: this check deletes what can go, then tries
    /// once more if that freed anything (`retried`), and otherwise ends.
    full: bool,
    /// A file was deleted since the refusal.
    freed: bool,
    retried: bool,
    changed: bool,
    removed: bool,
    /// The store lost the group and this device hadn't reached it for over a year
    /// ([`Step::GroupGone`]).
    gone: bool,
    /// When this device last reached the group on the store (wall clock, milliseconds): a
    /// device that did within the last year makes a lost group again. One back after longer
    /// hasn't until it has read the group.
    reached: Option<u64>,
    /// The group's incarnation this device read (`head`'s): another one means it was made
    /// again, to be read from the start. `Some(None)`: the store gave none, as for a group made
    /// before incarnations; `None`: this device doesn't know (state saved before they were kept).
    incarnation: Option<Option<String>>,
    running: bool,
    /// This check read everything the route has ([`Engine::has_read_all`]).
    read_all: bool,
    /// This check kept the group's store tokens already.
    kept: bool,
    /// It asked for that before writing ([`Driver::after_reading`]), and what that was.
    swept_first: bool,
    sweeping_first: bool,
    /// The cursor of the last file this check listed or uploaded: where it lists from when it reads
    /// again before it ends.
    listed_to: u64,
    /// This device leaves, and uploaded since it last listed; and how often it listed again.
    left_since: bool,
    left_again: u32,
}

impl Driver {
    /// A device that another let in, whose welcome said that the group was in its making
    /// `incarnation` ([`Driver::incarnation`]).
    pub(super) fn let_in(engine: Engine, group: Group, incarnation: Option<String>) -> Self {
        Driver {
            incarnation: incarnation.map(Some),
            ..Driver::new(engine, group, true)
        }
    }

    /// The group's incarnation that this device read, if it knows and the store has them.
    pub(super) fn incarnation(&self) -> Option<String> {
        self.incarnation.clone().flatten()
    }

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
            refused_inline: None,
            uploaded: false,
            full: false,
            freed: false,
            retried: false,
            changed: false,
            removed: false,
            gone: false,
            reached: None,
            incarnation: None,
            running: false,
            read_all: false,
            kept: false,
            swept_first: false,
            sweeping_first: false,
            listed_to: 0,
            left_since: false,
            left_again: 0,
        }
    }

    pub fn engine(&self) -> &Engine {
        &self.engine
    }

    /// The state to save, without secrets: the engine's (see [`Engine::save`]), the group's id,
    /// whether the store has it, whether this device has read it, whether it was removed or the
    /// group is gone, when it last reached the group and which incarnation it read. The device
    /// key, the epoch keys and the write token go in the keychain.
    pub fn save(&self) -> String {
        let mut state = json!({"engine": self.engine.save(), "group": store::b64(&self.group.id),
               "exists": self.exists, "read": self.read, "removed": self.removed,
               "gone": self.gone, "reached": self.reached});
        if let Some(incarnation) = &self.incarnation {
            state["incarnation"] = json!(incarnation);
        }
        state.to_string()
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
        // Missing in state saved before they were kept: not gone, and reached when it last read
        // the group through, as far as its engine knows.
        driver.gone = match v.get("gone") {
            None => false,
            Some(g) => g.as_bool().ok_or_else(|| bad("gone"))?,
        };
        driver.reached = match v.get("reached") {
            None => driver.engine.read_at(),
            Some(Value::Null) => None,
            Some(r) => Some(r.as_u64().ok_or_else(|| bad("reached"))?),
        };
        driver.incarnation = match v.get("incarnation") {
            None => None,
            Some(Value::Null) => Some(None),
            Some(i) => Some(Some(
                i.as_str().ok_or_else(|| bad("incarnation"))?.to_string(),
            )),
        };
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

    /// Whether the store lost the group after this device hadn't reached it for over a year:
    /// sync stopped ([`Step::GroupGone`]), and Settings → Sync asks for it to be set up again.
    pub fn group_gone(&self) -> bool {
        self.gone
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
        self.swept_first = false;
        self.sweeping_first = false;
        self.listed_to = 0;
        self.left_since = false;
        self.left_again = 0;
        self.read_all = false;
        self.running = true;
        self.engine.start_reading();
    }

    /// The next step, given the answer to the last request (`None` right after
    /// [`Driver::start`]), at wall-clock `now` in milliseconds.
    pub fn next(&mut self, crypto: &dyn Crypto, answer: Option<Response>, now: u64) -> Step {
        if self.removed {
            self.running = false;
            return Step::Removed;
        }
        if self.gone {
            self.running = false;
            return Step::GroupGone;
        }
        if !self.running {
            return Step::Done(Outcome::Checked);
        }
        if let Some(time) = answer.as_ref().and_then(store::read_time) {
            self.engine.store_says(time);
        }
        let step = self.step(crypto, answer, now);
        if !matches!(step, Step::Send(_)) {
            self.running = false;
        }
        // Not after a check that ended before it had read everything: what this device then
        // knows of the group, its devices among it, may be only a part.
        if matches!(step, Step::Done(_)) && self.read_all {
            self.changed |= self.engine.after_merge(now);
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
            Err(err) => self.failed(err, now),
        }
    }

    fn send(&mut self, waiting: Waiting, request: Request) -> Option<Step> {
        self.waiting = waiting;
        Some(Step::Send(request))
    }

    /// Asks for the files after `cursor`, and for the small ones' contents with them unless most
    /// were read in an earlier check: while a file waits for its key, each check lists the same
    /// ones, and their contents would use up what the store sends the group in a day.
    fn list(&self, cursor: u64) -> Request {
        self.group.list(cursor, None, !self.engine.reads_again())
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
                // Made again after the store lost it: with every other token of the group, so
                // its devices and recovery phrase keep their access. None for a new group.
                let own = store::token_hash(crypto, &self.group.token);
                let others: Vec<String> = self
                    .engine
                    .group_token_hashes(usize::MAX, now)
                    .into_iter()
                    .filter(|h| *h != own)
                    .take(store::GROUP_TOKENS_MAX - 1)
                    .collect();
                let create = self
                    .group
                    .create(crypto, &challenge.challenge, nonce, &others);
                Ok(self.send(Waiting::Create, create))
            }
            Waiting::Create => {
                match store::read_created(answer) {
                    Ok(incarnation) => self.incarnation = Some(incarnation),
                    // Made already: by this device, when the answer got lost, or by another
                    // device of the group making it again. Its head says which incarnation.
                    Err(err) if err.code() == Some(&Code::GroupExists) => {}
                    Err(err) => return Err(err),
                }
                self.exists = true;
                Ok(self.send(Waiting::Head, self.group.head()))
            }
            Waiting::Head => {
                let head = store::read_head(answer)?;
                // Another incarnation (a group never gets its first one later, so one where there
                // was none counts), or a group whose newest file comes before what this device
                // read (a store from before incarnations made it again, or one put back from a
                // copy): what it has isn't what this device read.
                let made_again = match (&self.incarnation, &head.incarnation) {
                    (Some(read), Some(now)) if read.as_ref() != Some(now) => true,
                    _ => head.cursor < self.engine.cursor(),
                };
                if made_again {
                    self.engine.route_lost();
                }
                // Away for longer than the group keeps deletes: read it all again, in place of
                // what this device has.
                self.engine.came_back(now);
                self.incarnation = Some(head.incarnation);
                self.reached_group(now);
                if head.cursor == self.engine.cursor() {
                    return Ok(None);
                }
                Ok(self.send(Waiting::List, self.list(self.engine.cursor())))
            }
            Waiting::List => {
                let list = store::read_list(answer)?;
                let last = list.files.last().map(|f| f.cursor);
                self.listed_to = self.listed_to.max(last.unwrap_or(0));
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
                        return Ok(self.send(Waiting::List, self.list(after)));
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
                    let size = upload.bytes.len();
                    self.refused_inline = Some(self.refused_inline.map_or(size, |s| s.min(size)));
                    Ok(self.upload(crypto, upload))
                }
                Err(err) => self.upload_refused(crypto, err, answer, now),
            },
            Waiting::Address(upload) => match store::read_upload_address(answer) {
                Ok(address) => {
                    let request = store::upload(&address, upload.bytes.clone());
                    Ok(self.send(Waiting::Upload(upload, address), request))
                }
                Err(err) => self.upload_refused(crypto, err, answer, now),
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
                Err(err) => self.upload_refused(crypto, err, answer, now),
            },
            Waiting::Delete(name) => {
                store::read_done(answer)?;
                self.engine.deleted(&name);
                self.freed |= self.full;
                Ok(self.delete_next(crypto, now))
            }
            Waiting::Keep if std::mem::take(&mut self.sweeping_first) => {
                match store::read_kept(answer) {
                    Ok(again) => {
                        let again_ms = again.map(|seconds| seconds.saturating_mul(1000));
                        self.engine.tokens_kept(again_ms, now);
                    }
                    Err(err) if matches!(err.code(), Some(Code::WrongToken | Code::NoGroup)) => {
                        return Err(err);
                    }
                    // The epoch doesn't wait for it: asked again once that is up.
                    Err(_) => {
                        self.kept = false;
                        return Ok(None);
                    }
                }
                // What the removed device wrote until then.
                Ok(self.list_again())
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
        answer: &Response,
        now: u64,
    ) -> Result<Option<Step>, StoreError> {
        match err.code() {
            // Its name is listed already: file names are random, so it is this very file, sent
            // before when the answer got lost. The store says where; one from before that says
            // nothing, and then the file is no later than what this device has read (it read
            // the file itself, unknown, since), or than its last upload.
            Some(Code::FileExists) => {
                let cursor = store::existing_cursor(answer).unwrap_or(self.engine.cursor());
                self.confirmed(cursor);
                Ok(self.write(crypto, now))
            }
            // No room: the file wasn't kept, so it goes back to waiting (changes made since go up
            // first next time, rather than behind it). Deleting what can go is the only way the
            // group gets room again. `too_large` here is a file bigger than a whole group.
            Some(Code::GroupFull | Code::TooLarge) => {
                self.engine.upload_failed();
                self.full = true;
                self.to_delete = self.engine.deletions(now).into();
                self.to_delete.extend(self.engine.junk());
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

    /// The group is on the store and this device is up to date enough to make it again if the
    /// store loses it: not one back after over a year, until it has read the group.
    fn reached_group(&mut self, now: u64) {
        if !self.engine.is_away() {
            // Never back: a clock set back for a while doesn't make it look away later.
            let now = self.engine.age_from(now);
            self.reached = Some(self.reached.map_or(now, |at| at.max(now)));
        }
    }

    /// Reading is done: write.
    fn after_reading(&mut self, crypto: &dyn Crypto, now: u64) -> Step {
        // Before anything is written: a device back after over a year goes by the group's
        // records from here on, which may say that it was removed.
        self.changed |= self.engine.read_through(now);
        if self.engine.is_left_out(now) {
            self.removed = true;
            return Step::Removed;
        }
        self.reached_group(now);
        self.read_all = self.engine.has_read_all();
        self.read |= self.read_all;
        let own = store::token_hash(crypto, &self.group.token);
        self.engine.keep_token_hash(&own, now);
        // After a removal, its tokens go before the epoch's key file comes: it could write a key
        // file of its own just before that one, or delete that one, before the others read it.
        if self.engine.removal_open() && !std::mem::replace(&mut self.swept_first, true) {
            if let Some(hashes) = self.engine.tokens_to_keep(now) {
                self.kept = true;
                self.sweeping_first = true;
                self.waiting = Waiting::Keep;
                return Step::Send(self.group.keep_tokens(crypto, &hashes));
            }
        }
        self.write(crypto, now)
            .unwrap_or(Step::Done(Outcome::Checked))
    }

    /// Lists what came on the route since this check last listed it.
    fn list_again(&mut self) -> Option<Step> {
        let request = self.list(self.listed_to.max(self.engine.cursor()));
        self.send(Waiting::List, request)
    }

    fn write(&mut self, crypto: &dyn Crypto, now: u64) -> Option<Step> {
        if self.engine.is_removed() {
            self.removed = true;
            return Some(Step::Removed);
        }
        match self.engine.next_upload(crypto, now) {
            Some(upload) => self.upload(crypto, upload),
            // A device that leaves forgets the group after this check: another's key file may have
            // come before what says that it left, which the others then refuse. It reads that, and
            // says so again under the new key.
            None if std::mem::take(&mut self.left_since) && self.left_again < LEAVING_READS => {
                self.left_again += 1;
                self.list_again()
            }
            None => {
                self.to_delete = self.engine.deletions(now).into();
                self.delete_next(crypto, now)
            }
        }
    }

    fn upload(&mut self, crypto: &dyn Crypto, upload: Upload) -> Option<Step> {
        let size = upload.bytes.len();
        if size > store::INLINE_MAX || self.refused_inline.is_some_and(|s| size >= s) {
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
        self.left_since = self.engine.is_leaving();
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

    fn failed(&mut self, err: StoreError, now: u64) -> Step {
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
                // Let in by another device, and it hasn't read the group yet: made again by this
                // one, the group would let none of its other devices in. One of them makes it.
                Code::NoGroup if !self.read && self.engine.was_let_in() => {
                    Step::Done(Outcome::Unreachable)
                }
                Code::NoGroup
                    if self.reached.is_some_and(|at| {
                        self.engine.age_from(now).saturating_sub(at) > TOMBSTONE_MILLIS
                    }) =>
                {
                    // Gone for longer than the group's deletes are kept: making it again would
                    // bring back what the others forgot. Sync stops; the data stays.
                    self.gone = true;
                    Step::GroupGone
                }
                // It turned sync off as the group's last device, and stopped before it forgot it.
                Code::NoGroup if self.engine.is_leaving() => {
                    self.gone = true;
                    Step::GroupGone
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

    use super::super::clock::Stamp;
    use super::super::crypto::fake::FakeCrypto;
    use super::super::fake_store::{json_answer, refuse, FakeStore};
    use super::super::file::{self, Content, SyncFile};
    use super::super::keys::{self, DeviceKey, EpochKeys};
    use super::super::records::{Kind, RecordSet};
    use super::super::store::{b64, Method};
    use super::*;

    const T0: u64 = 1_700_000_000_000;
    const DAY: u64 = 86_400_000;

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

    /// So many letters that don't compress.
    fn letters(count: usize) -> String {
        let mut n: u64 = 1;
        (0..count)
            .map(|_| {
                n = n.wrapping_mul(6_364_136_223_846_793_005).wrapping_add(1);
                char::from(b'a' + (n >> 59) as u8)
            })
            .collect()
    }

    #[test]
    fn only_files_as_large_as_one_refused_inline_go_through_an_address() {
        let c = FakeCrypto::default();
        let mut store = FakeStore {
            inline_max: 5000,
            ..FakeStore::default()
        };
        let (mut a, mut b) = pair(&c, &mut store);
        // For a file larger than the store takes in the request.
        let big = letters(12_000);
        a.engine_mut()
            .edit("big", Kind::Setting, "value", json!(big), T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        assert!(store.requests.iter().any(|r| r.ends_with("/upload")));
        // A small file after it goes in the request again.
        store.requests.clear();
        edit(&mut a, "small", 1, T0 + 2);
        check(&c, &mut store, &mut a, T0 + 2);
        assert!(store
            .requests
            .iter()
            .any(|r| r.starts_with("PUT v1/groups")));
        assert!(!store.requests.iter().any(|r| r.ends_with("/upload")));
        check(&c, &mut store, &mut b, T0 + 3);
        assert_eq!(value(&b, "big"), Some(json!(big)));
        assert_eq!(value(&b, "small"), Some(json!(1)));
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
        let (mut a, mut b) = pair(&c, &mut store);
        edit(&mut a, "x", 1, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        check(&c, &mut store, &mut b, T0 + 1);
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
        // Made again with the other devices' tokens, not its own twice.
        let made = store.requests.iter().position(|r| r == "POST v1/groups");
        assert!(made.is_some());
        let tokens = &store.created.last().unwrap()["tokens"];
        assert_eq!(tokens, &json!([store::token_hash(&c, &[2; 32])]));
        // b is let in, sees another incarnation and reads it from the start, though its
        // cursor is past the new group's newest file.
        assert!(b.engine().cursor() > store.groups[&b64(&b.group().id)].cursor);
        edit(&mut b, "y", 2, T0 + 4);
        assert_eq!(
            check(&c, &mut store, &mut b, T0 + 4),
            Step::Done(Outcome::Uploaded)
        );
        check(&c, &mut store, &mut a, T0 + 5);
        assert_eq!(value(&a, "y"), Some(json!(2)));
        assert_eq!(value(&b, "x"), Some(json!(1)));
        let mut fresh = device(&c, "f", 7, true);
        store.add_token(fresh.group(), &[7; 32]);
        check(&c, &mut store, &mut fresh, T0 + 6);
        assert_eq!(value(&fresh, "x"), Some(json!(1)));
        assert_eq!(value(&fresh, "y"), Some(json!(2)));
    }

    #[test]
    fn a_device_that_leaves_doesnt_make_its_group_again() {
        // Turning sync off deleted the group, and the browser stopped before it forgot it.
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, _b) = pair(&c, &mut store);
        a.engine_mut().leave(T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        store.groups.clear();
        store.created.clear();
        for now in [T0 + 2, T0 + 3] {
            assert_eq!(check(&c, &mut store, &mut a, now), Step::GroupGone);
        }
        assert!(store.groups.is_empty() && store.created.is_empty());
    }

    #[test]
    fn another_incarnation_is_read_from_the_start_whatever_its_cursor() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        edit(&mut a, "x", 1, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        check(&c, &mut store, &mut b, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        // The group is made again by a, which writes z early and then as many files as b had
        // read: the cursor alone wouldn't tell b to read z.
        let seen = b.engine().cursor();
        store.groups.clear();
        check(&c, &mut store, &mut a, T0 + 2);
        check(&c, &mut store, &mut a, T0 + 3);
        edit(&mut a, "z", 1, T0 + 3);
        check(&c, &mut store, &mut a, T0 + 3);
        let id = b64(&b.group().id);
        assert!(store.groups[&id].cursor < seen);
        let mut i = 0;
        while store.groups[&id].cursor < seen {
            edit(&mut a, &format!("w{i}"), 1, T0 + 4);
            check(&c, &mut store, &mut a, T0 + 4);
            i += 1;
        }
        check(&c, &mut store, &mut b, T0 + 5);
        assert_eq!(value(&b, "z"), Some(json!(1)));
        // A store from before incarnations: the cursor rule alone.
        store.old = true;
        assert_eq!(read_head_of(&mut store, &b).incarnation, None);
    }

    #[test]
    fn a_group_put_back_from_a_copy_is_read_from_the_start() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        let id = b64(&b.group().id);
        let copy = |store: &FakeStore| {
            let g = &store.groups[&id];
            (g.files.clone(), g.cursor)
        };
        let earlier = copy(&store);
        for (i, at) in (1..4).map(|i| (i, T0 + i)) {
            edit(&mut a, &format!("x{i}"), 1, at);
            check(&c, &mut store, &mut a, at);
        }
        check(&c, &mut store, &mut b, T0 + 5);
        // The store is put back as it was earlier: the same incarnation, an older cursor.
        let g = store.groups.get_mut(&id).unwrap();
        (g.files, g.cursor) = earlier;
        edit(&mut a, "after", 1, T0 + 6);
        check(&c, &mut store, &mut a, T0 + 6);
        check(&c, &mut store, &mut b, T0 + 7);
        assert_eq!(value(&b, "after"), Some(json!(1)));
        assert_eq!(value(&b, "x2"), Some(json!(1)));
    }

    #[test]
    fn a_clock_set_back_for_a_while_doesnt_make_a_lost_group_look_gone() {
        use crate::sync::records::TOMBSTONE_MILLIS;
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, _b) = pair(&c, &mut store);
        check(&c, &mut store, &mut a, T0 + 1);
        // A check while the clock is years behind, then the clock is put right.
        check(&c, &mut store, &mut a, T0 - 3 * TOMBSTONE_MILLIS);
        assert_eq!(a.reached, Some(T0 + 1));
        store.groups.clear();
        assert_eq!(
            check(&c, &mut store, &mut a, T0 + 2),
            Step::Done(Outcome::Uploaded)
        );
        assert!(!a.group_gone());
    }

    fn read_head_of(store: &mut FakeStore, d: &Driver) -> store::Head {
        store::read_head(&store.answer(&d.group().head())).unwrap()
    }

    #[test]
    fn a_device_that_hasnt_reached_its_group_for_a_year_doesnt_make_it_again() {
        use crate::sync::records::TOMBSTONE_MILLIS;
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, _b) = pair(&c, &mut store);
        edit(&mut a, "x", 1, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        store.groups.clear();
        let later = T0 + 1 + TOMBSTONE_MILLIS + 1;
        assert_eq!(check(&c, &mut store, &mut a, later), Step::GroupGone);
        assert!(a.group_gone());
        // It stays so, without asking the store, across a restart, and keeps its data.
        let mut a = Driver::load(
            &a.save(),
            a.engine().device_key().clone(),
            a.engine().all_keys(),
            a.group().token,
        )
        .unwrap();
        assert!(a.group_gone());
        store.requests.clear();
        assert_eq!(check(&c, &mut store, &mut a, later + 1), Step::GroupGone);
        assert!(store.requests.is_empty());
        assert!(!store.groups.contains_key(&b64(&a.group().id)));
        assert_eq!(value(&a, "x"), Some(json!(1)));
        // Within the year it is made again, as by a device that reached it a moment ago.
        let (mut d, _) = pair(&c, &mut FakeStore::default());
        let mut store = FakeStore::default();
        assert_eq!(
            check(&c, &mut store, &mut d, T0 + TOMBSTONE_MILLIS),
            Step::Done(Outcome::Uploaded)
        );
        assert!(!d.group_gone());
    }

    #[test]
    fn a_device_back_after_a_year_takes_the_groups_records() {
        use crate::sync::records::TOMBSTONE_MILLIS;
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        edit(&mut a, "x", 1, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        check(&c, &mut store, &mut b, T0 + 2);
        // b goes on syncing a year and more; a doesn't.
        let later = T0 + TOMBSTONE_MILLIS + DAY;
        check(&c, &mut store, &mut b, later);
        assert!(!a.engine().replaced_after_away());
        check(&c, &mut store, &mut a, later + 1);
        assert!(a.engine().replaced_after_away());
        assert_eq!(value(&a, "x"), Some(json!(1)));
    }

    #[test]
    fn state_saved_before_reaching_was_kept_goes_by_when_it_last_read() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, _b) = pair(&c, &mut store);
        let mut v: Value = serde_json::from_str(&a.save()).unwrap();
        for field in ["reached", "incarnation", "gone"] {
            v.as_object_mut().unwrap().remove(field);
        }
        a = Driver::load(
            &v.to_string(),
            a.engine().device_key().clone(),
            a.engine().all_keys(),
            a.group().token,
        )
        .unwrap();
        assert!(a.reached.is_some());
        assert_eq!(a.reached, a.engine().read_at());
        store.groups.clear();
        assert_eq!(
            check(&c, &mut store, &mut a, T0 + 1000 * DAY),
            Step::GroupGone
        );
        for (field, bad) in [
            ("reached", json!("x")),
            ("incarnation", json!(4)),
            ("gone", json!(1)),
        ] {
            let mut v: Value = serde_json::from_str(&a.save()).unwrap();
            v[field] = bad;
            let loaded = Driver::load(
                &v.to_string(),
                a.engine().device_key().clone(),
                a.engine().all_keys(),
                a.group().token,
            );
            assert_eq!(loaded.err(), Some(LoadError(field.into())));
        }
    }

    #[test]
    fn a_device_away_holds_no_snapshot_back_and_reads_it_when_it_comes_back() {
        use crate::sync::engine::{SNAPSHOT_AFTER_FILES, SNAPSHOT_GRACE_MILLIS};
        const MIN: u64 = 60 * 1000;
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        let mut away = device(&c, "c", 3, true);
        store.add_token(away.group(), &[3; 32]);
        for d in [&mut b, &mut away] {
            check(&c, &mut store, d, T0 + 1);
        }
        check(&c, &mut store, &mut a, T0 + 2);
        // `away` checks no more; a and b go on.
        for i in 0..SNAPSHOT_AFTER_FILES {
            edit(&mut a, &format!("k{i}"), i as i64, T0 + 3);
            check(&c, &mut store, &mut a, T0 + 3);
        }
        check(&c, &mut store, &mut b, T0 + 11 * MIN);
        check(&c, &mut store, &mut a, T0 + 12 * MIN);
        let snapshots = |d: &Driver| {
            d.engine()
                .files()
                .values()
                .filter(|k| matches!(k, crate::sync::engine::Known::Snapshot { .. }))
                .count()
        };
        assert!(snapshots(&a) > 0, "a snapshot while one device is away");
        // An hour on, the change files it covers go, though `away` never merged them.
        let later = T0 + 13 * MIN + SNAPSHOT_GRACE_MILLIS;
        check(&c, &mut store, &mut a, later);
        check(&c, &mut store, &mut b, later);
        let changes_left = a
            .engine()
            .files()
            .values()
            .filter(
                |k| matches!(k, crate::sync::engine::Known::Change { device, .. } if device == "a"),
            )
            .count();
        assert!(changes_left < SNAPSHOT_AFTER_FILES, "{changes_left}");
        // `away` comes back, reads the snapshot instead, and ends with the same records.
        check(&c, &mut store, &mut away, later + MIN);
        for i in 0..SNAPSHOT_AFTER_FILES {
            assert_eq!(value(&away, &format!("k{i}")), Some(json!(i)), "k{i}");
        }
        assert_eq!(away.engine().records(), a.engine().records());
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

    #[test]
    fn an_upload_that_landed_after_a_new_key_goes_up_again_under_it() {
        for (inline_max, old) in [(0, false), (1, false), (1, true)] {
            let c = FakeCrypto::default();
            let mut store = FakeStore {
                inline_max,
                old,
                ..FakeStore::default()
            };
            let [mut a, mut b, _third] = three_with_a_hidden_token(&c, &mut store);
            edit(&mut b, "x", 1, T0 + 10);
            a.engine_mut().remove("c", T0 + 10);
            // As b's upload goes out, a starts a new epoch without c; b's file lands after a's
            // key file, under the key it replaced, and b doesn't hear back.
            let mut raced = false;
            check_with(&c, &mut store, &mut b, T0 + 10, |s, r| {
                let uploading = r.path.ends_with("/commit")
                    || (r.method == Method::Put && r.path.contains("/files/"));
                if uploading && !raced {
                    raced = true;
                    check(&c, s, &mut a, T0 + 10);
                    s.answer(r);
                    return Response::default();
                }
                s.answer(r)
            });
            assert!(raced);
            check(&c, &mut store, &mut b, T0 + 11);
            check(&c, &mut store, &mut b, T0 + 12);
            check(&c, &mut store, &mut a, T0 + 13);
            assert_eq!(value(&a, "x"), Some(json!(1)), "{inline_max} {old}");
        }
    }

    #[test]
    fn a_download_changed_on_the_way_is_read_again_at_the_next_check() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        for (i, id) in ["x", "y"].into_iter().enumerate() {
            edit(&mut a, id, i as i64, T0 + 1);
            check(&c, &mut store, &mut a, T0 + 1);
        }
        // The file with x: a's change file before its last.
        let files = &store.groups.values().next().unwrap().files;
        let changes: Vec<&String> = files
            .iter()
            .filter(|f| {
                let known = a.engine().files().get(&f.0);
                matches!(known, Some(super::super::engine::Known::Change { device, .. }) if device == "a")
            })
            .map(|f| &f.0)
            .collect();
        let first = changes[changes.len() - 2].clone();
        check_with(&c, &mut store, &mut b, T0 + 2, |s, r| {
            let mut answer = s.answer(r);
            if is_file_get(r) && r.path.ends_with(&first) {
                *answer.body.last_mut().unwrap() ^= 1;
            }
            answer
        });
        assert_eq!(value(&b, "x"), None);
        assert_eq!(value(&b, "y"), Some(json!(1)), "what comes after is read");
        // Its profiles wait: they would meet a group that may have more than this device read.
        assert!(!b.has_read());
        store.requests.clear();
        check(&c, &mut store, &mut b, T0 + 3);
        assert_eq!(value(&b, "x"), Some(json!(0)));
        assert!(b.has_read());
        // Most of what is listed is known: only what isn't is sent again.
        let sent = |r: &String| r.contains("files") && r.starts_with("GET");
        let asked: Vec<&String> = store.requests.iter().filter(|r| sent(r)).collect();
        assert_eq!(asked.len(), 2, "{asked:?}");
        assert!(!asked[0].contains("bodies"), "{asked:?}");
        assert!(asked[1].ends_with(&first), "{asked:?}");
        edit(&mut a, "z", 2, T0 + 4);
        check(&c, &mut store, &mut a, T0 + 4);
        store.requests.clear();
        check(&c, &mut store, &mut b, T0 + 5);
        assert!(store.requests.iter().any(|r| r.contains("bodies=1")));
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

    /// `by` lets a device in, whose first check is still to come.
    fn let_in(c: &FakeCrypto, store: &mut FakeStore, by: &mut Driver, now: u64) -> Driver {
        let key = DeviceKey::generate(c);
        let hello = crate::sync::pairing::Hello {
            device: "new".into(),
            name: "Phone".into(),
            platform: "android".into(),
            public_key: key.public,
            token: Some([5; 32]),
            reads: Some(crate::sync::file::READS_FILE_VERSION),
        };
        store.add_token(by.group(), &[5; 32]);
        by.engine_mut().admit(c, &hello, now);
        let given = by.engine_mut().give_keys(&key.public);
        let admitter = Some(by.engine().device_key().public);
        let mut engine = Engine::welcomed("new", key, given, admitter).unwrap();
        engine.register("Phone", "android", &store::token_hash(c, &[5; 32]), now);
        let group = Group {
            id: [9; 16],
            token: [5; 32],
        };
        Driver::let_in(engine, group, by.incarnation())
    }

    // Made again by it, the group would let in none of the devices it never heard of.
    #[test]
    fn a_device_that_never_read_its_group_doesnt_make_it_again() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        edit(&mut a, "x", 1, T0 + 1);
        for d in [&mut a, &mut b] {
            check(&c, &mut store, d, T0 + 1);
        }
        check(&c, &mut store, &mut a, T0 + 2);
        let mut new = let_in(&c, &mut store, &mut a, T0 + 3);
        store.groups.clear();
        for _ in 0..3 {
            let end = check(&c, &mut store, &mut new, T0 + 3);
            assert_eq!(end, Step::Done(Outcome::Unreachable));
        }
        assert!(store.groups.is_empty());
        // The device that let it in makes the group again, with its token and b's.
        for i in 0..2 {
            for d in [&mut a, &mut new, &mut b] {
                assert_ne!(check(&c, &mut store, d, T0 + 4 + i), Step::Removed);
            }
        }
        assert_eq!(value(&new, "x"), Some(json!(1)));
        assert_eq!(value(&b, "x"), Some(json!(1)));
    }

    /// The profiles the platform is told the group has.
    fn profiles(d: &Driver) -> Vec<String> {
        let live = d.engine().records().live();
        let profiles = live.filter(|r| r.kind == Kind::Profile);
        profiles.map(|r| r.id.clone()).collect()
    }

    /// Two devices with two profiles, `a` away since for over a year, `b` just before `later`.
    fn away_for_a_year(c: &FakeCrypto, store: &mut FakeStore) -> (Driver, Driver, u64) {
        let (mut a, mut b) = pair(c, store);
        for id in ["p1", "p2"] {
            let engine = a.engine_mut();
            engine.edit(id, Kind::Profile, "name", json!(id), T0);
            check(c, store, &mut a, T0);
        }
        check(c, store, &mut b, T0 + 1);
        let later = T0 + TOMBSTONE_MILLIS + DAY;
        check(c, store, &mut b, later - 3_600_000);
        (a, b, later)
    }

    #[test]
    fn a_check_after_a_year_away_shows_no_part_of_the_group_whenever_it_stops() {
        let c = FakeCrypto::default();
        let mut whole = 0;
        for stops_at in 0..30 {
            let mut store = FakeStore {
                bodies: false,
                ..FakeStore::default()
            };
            let (mut a, _, later) = away_for_a_year(&c, &mut store);
            let mut sent = 0;
            let end = check_with(&c, &mut store, &mut a, later, |store, r| {
                sent += 1;
                if sent > stops_at {
                    return Response::default();
                }
                store.answer(r)
            });
            assert_eq!(profiles(&a), ["p1", "p2"], "stopped after {stops_at}");
            if end == Step::Done(Outcome::Unreachable) {
                assert!(!a.engine().replaced_after_away() || sent > 4);
            } else {
                whole += 1;
            }
            // The next check gets there.
            check(&c, &mut store, &mut a, later + 1);
            assert!(a.engine().replaced_after_away(), "stopped after {stops_at}");
            assert_eq!(profiles(&a), ["p1", "p2"]);
        }
        assert!(whole > 0);
    }

    // The store lost the group, and b makes it again: a's first check after the year comes
    // before each of b's files in turn.
    #[test]
    fn a_group_not_whole_on_the_store_yet_replaces_nothing_after_a_year_away() {
        let c = FakeCrypto::default();
        for files in 0..2 {
            for removes in [false, true] {
                let mut store = FakeStore::default();
                let (mut a, mut b, later) = away_for_a_year(&c, &mut store);
                store.groups.clear();
                check(&c, &mut store, &mut b, later);
                if removes {
                    // Then b's first file is a key file.
                    b.engine_mut()
                        .edit("x", Kind::Setting, "value", json!(1), later);
                    b.engine_mut().admit(
                        &c,
                        &crate::sync::pairing::Hello {
                            device: "y".into(),
                            name: "Y".into(),
                            platform: "macos".into(),
                            public_key: DeviceKey::generate(&c).public,
                            token: Some([8; 32]),
                            reads: Some(crate::sync::file::READS_FILE_VERSION),
                        },
                        later,
                    );
                    b.engine_mut().remove("y", later);
                }
                let mut puts = 0;
                let mut between = None;
                check_with(&c, &mut store, &mut b, later + 1, |store, r| {
                    if r.method == Method::Put {
                        if puts == files && between.is_none() {
                            check(&c, store, &mut a, later + 2);
                            between = Some(profiles(&a));
                        }
                        puts += 1;
                    }
                    store.answer(r)
                });
                let context = format!("{files} files, removes {removes}");
                assert_eq!(between.unwrap(), ["p1", "p2"], "{context}");
                for i in 1..4 {
                    check(&c, &mut store, &mut a, later + i * 60_000);
                    check(&c, &mut store, &mut b, later + i * 60_000 + 1);
                }
                for d in [&a, &b] {
                    assert_eq!(profiles(d), ["p1", "p2"], "{context}");
                }
            }
        }
    }

    // The tidying up at the end of a check: here, a delete older than a year.
    #[test]
    fn a_check_tidies_up_only_once_it_read_everything() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, _b) = pair(&c, &mut store);
        edit(&mut a, "x", 1, T0);
        check(&c, &mut store, &mut a, T0);
        a.engine_mut().delete("x", Kind::Setting, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 300 * DAY);
        assert!(a.engine().records().get("x").is_some());
        a.take_changed();
        let later = T0 + TOMBSTONE_MILLIS + DAY;
        let cut = check_with(&c, &mut store, &mut a, later, |_, _| Response::default());
        assert_eq!(cut, Step::Done(Outcome::Unreachable));
        assert!(a.engine().records().get("x").is_some());
        check(&c, &mut store, &mut a, later);
        assert!(a.engine().records().get("x").is_none());
        assert!(a.take_changed());
    }

    // By its own clock it was away for over a year; the store's says an hour.
    #[test]
    fn a_device_whose_clock_ran_ahead_goes_by_the_stores_time() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, _b) = pair(&c, &mut store);
        edit(&mut a, "x", 1, T0);
        check(&c, &mut store, &mut a, T0);
        let ahead = T0 + TOMBSTONE_MILLIS + DAY;
        // T0 is Tue, 14 Nov 2023 22:13:20 GMT.
        let dated = |store: &mut FakeStore, r: &Request| {
            let mut answer = store.answer(r);
            let date = "Tue, 14 Nov 2023 23:13:20 GMT";
            answer.headers.push(("date".into(), date.into()));
            answer
        };
        check_with(&c, &mut store, &mut a, ahead, dated);
        assert!(!a.engine().replaced_after_away());
        assert_eq!(a.engine().read_at(), Some(T0 + 3_600_000));
        // That time counts for its own check only.
        check(&c, &mut store, &mut a, ahead + DAY);
        assert!(a.engine().replaced_after_away());
    }

    #[test]
    fn a_check_that_got_only_the_head_has_reached_the_group() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        check(&c, &mut store, &mut b, T0 + 1);
        edit(&mut b, "x", 1, T0 + 1);
        check(&c, &mut store, &mut b, T0 + 1);
        let end = check_with(&c, &mut store, &mut a, T0 + 5 * DAY, |store, r| {
            if r.path.ends_with("/head") {
                return store.answer(r);
            }
            Response::default()
        });
        assert_eq!(end, Step::Done(Outcome::Unreachable));
        assert_eq!(a.reached, Some(T0 + 5 * DAY));
        assert_eq!(a.engine().read_at(), Some(T0));
    }

    #[test]
    fn a_device_left_out_of_an_epoch_asks_the_store_nothing_more() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        check(&c, &mut store, &mut b, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 2);
        a.engine_mut().remove("b", T0 + 3);
        check(&c, &mut store, &mut a, T0 + 3);
        // Its token is back, as if nobody had taken it off.
        store.add_token(b.group(), &b.group().token.clone());
        assert_eq!(check(&c, &mut store, &mut b, T0 + 4), Step::Removed);
        store.requests.clear();
        assert_eq!(check(&c, &mut store, &mut b, T0 + 5), Step::Removed);
        assert!(store.requests.is_empty(), "{:?}", store.requests);
    }

    #[test]
    fn a_large_file_isnt_tried_inline_first() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let (mut a, mut b) = pair(&c, &mut store);
        let large = letters(2 * store::INLINE_MAX);
        a.engine_mut()
            .edit("x", Kind::Setting, "value", json!(large), T0 + 1);
        let mut inline = 0;
        check_with(&c, &mut store, &mut a, T0 + 1, |store, r| {
            let to_store = r.path.starts_with("v1/");
            inline = inline.max(if to_store { r.body.len() } else { 0 });
            store.answer(r)
        });
        assert!(inline <= store::INLINE_MAX, "{inline}");
        check(&c, &mut store, &mut b, T0 + 2);
        assert_eq!(value(&b, "x"), Some(json!(large)));
    }

    /// b was removed, and goes on with a token that it let in itself, which no record names. It
    /// uploads a forged key file every other check.
    #[test]
    fn a_removed_devices_other_token_goes_though_it_sends_forged_key_files() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let [mut a, b, mut third] = three_with_a_hidden_token(&c, &mut store);
        let removed = a.engine_mut().remove("b", T0 + 10);
        assert_eq!(removed, Some(store::token_hash(&c, &[2; 32])));
        // What the shell sends before the check.
        let request = a.group().remove_token(&removed.unwrap());
        store.answer(&request);
        assert!(!store.has_token(a.group(), &[2; 32]));
        let hidden = Group {
            id: a.group().id,
            token: [8; 32],
        };
        for i in 0..720u64 {
            if i % 2 == 0 {
                let theirs = EpochKeys::generate(&c, 2);
                let guessed = EpochKeys::generate(&c, 1);
                let to = [b.engine().device_key().public];
                let junk = super::super::keys::key_file_v3(
                    &c,
                    &guessed,
                    &theirs,
                    &DeviceKey::generate(&c),
                    &to,
                );
                let name = super::super::store::new_file_name(&c);
                store.answer(&hidden.put_file(&c, &name, junk));
            }
            let now = T0 + 20 + i * 120_000;
            check(&c, &mut store, &mut a, now);
            check(&c, &mut store, &mut third, now + 1);
        }
        let epoch = a.engine().current_keys().epoch;
        let stays = store.has_token(a.group(), &[8; 32]);
        assert!(epoch > 1 && !stays);
    }

    /// The stolen device filled the group with files that don't open.
    #[test]
    fn files_that_open_for_nobody_go_when_there_is_no_room() {
        let c = FakeCrypto::default();
        let mut store = FakeStore {
            max_bytes: 200_000,
            ..FakeStore::default()
        };
        let [mut a, b, mut third] = three_with_a_hidden_token(&c, &mut store);
        // Until the store has no room.
        let mut size = 65_536;
        while size > 256 {
            let name = super::super::store::new_file_name(&c);
            let request = b.group().put_file(&c, &name, vec![1; size]);
            if store.answer(&request).status == 507 {
                size /= 2;
            }
        }
        a.engine_mut().remove("b", T0 + 10);
        for i in 0..60u64 {
            let now = T0 + DAY + i * 6 * 3_600_000;
            edit(&mut a, "x", i as i64, now);
            check(&c, &mut store, &mut a, now);
            check(&c, &mut store, &mut third, now + 1);
        }
        assert_eq!(value(&third, "x"), Some(json!(59)));
    }

    /// It tries to, with a token it let in, as soon as that lands.
    #[test]
    fn a_removed_device_cannot_delete_the_new_key_file() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let [mut a, _b, mut third] = three_with_a_hidden_token(&c, &mut store);
        let hidden = Group {
            id: a.group().id,
            token: [8; 32],
        };
        let removed = a.engine_mut().remove("b", T0 + 10).unwrap();
        store.answer(&a.group().remove_token(&removed));
        a.start();
        let (mut answer, mut seen, mut deleted) = (None, Vec::new(), 0);
        while let Step::Send(request) = a.next(&c, answer.take(), T0 + 10) {
            answer = Some(store.answer(&request));
            let group = store.groups.values().next().unwrap();
            let is_new = |name: &String, body: &Vec<u8>| {
                super::super::keys::is_key_file(body) && !seen.contains(name)
            };
            let new: Vec<String> = group
                .files
                .iter()
                .filter(|(name, _, body)| is_new(name, body))
                .map(|(name, ..)| name.clone())
                .collect();
            for name in new {
                let gone = store.answer(&hidden.delete_file(&name));
                deleted += u32::from(gone.status == 204);
                seen.push(name);
            }
        }
        assert_eq!((seen.len(), deleted), (1, 0));
        assert!(!store.has_token(a.group(), &[8; 32]));
        for day in 1..60u64 {
            let now = T0 + day * DAY;
            edit(&mut a, "of a", day as i64, now);
            edit(&mut third, "of c", day as i64, now);
            for round in 0..3 {
                check(&c, &mut store, &mut a, now + round * 1_200_000);
                check(&c, &mut store, &mut third, now + round * 1_200_000);
            }
        }
        assert_eq!(value(&third, "of a"), Some(json!(59)));
        assert_eq!(value(&a, "of c"), Some(json!(59)));
    }

    #[test]
    fn a_device_that_leaves_says_so_again_under_a_key_that_came_meanwhile() {
        // Another device's key file lands between its last read and what says that it left, which
        // the others refuse. It forgets the group right after this check.
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let [mut a, mut b, mut third] = three_with_a_hidden_token(&c, &mut store);
        let phrase = DeviceKey::generate(&c);
        let hash = store::token_hash(&c, &[9; 32]);
        a.engine_mut().set_recovery(&phrase, &hash, T0 + 10);
        b.engine_mut().leave(T0 + 10);
        b.start();
        let (mut answer, mut between) = (None, false);
        while let Step::Send(request) = b.next(&c, answer.take(), T0 + 11) {
            if !between && request.method == store::Method::Put {
                between = true;
                check(&c, &mut store, &mut a, T0 + 11);
            }
            answer = Some(store.answer(&request));
        }
        assert!(between);
        for round in 1..4 {
            check(&c, &mut store, &mut a, T0 + round * 1_200_000);
            check(&c, &mut store, &mut third, T0 + round * 1_200_000);
        }
        for d in [&a, &third] {
            let devices = d.engine().devices(T0 + 4_000_000);
            assert!(devices.iter().all(|d| d.id != "b"), "{devices:?}");
        }
        assert_eq!(a.engine().current_keys(), third.engine().current_keys());
        assert_ne!(a.engine().current_keys(), b.engine().current_keys());
    }

    #[test]
    fn a_removals_epoch_doesnt_wait_for_tokens_the_store_cant_take_off() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let [mut a, _b, _c] = three_with_a_hidden_token(&c, &mut store);
        a.engine_mut().remove("b", T0 + 10);
        a.start();
        let (mut answer, mut asked) = (None, 0);
        while let Step::Send(request) = a.next(&c, answer.take(), T0 + 10) {
            let keep = request.path.ends_with("/tokens/keep");
            asked += u32::from(keep);
            answer = Some(if keep {
                refuse(503, "busy")
            } else {
                store.answer(&request)
            });
        }
        // Before the key file, and once more at the end.
        assert_eq!((asked, a.engine().current_keys().epoch), (2, 2));
        // A group that is gone, or a token that was taken off, ends the check there.
        a.engine_mut().remove("c", T0 + 20);
        a.start();
        let (mut answer, mut requests) = (None, Vec::new());
        let end = loop {
            match a.next(&c, answer.take(), T0 + 20) {
                Step::Send(request) => {
                    let keep = request.path.ends_with("/tokens/keep");
                    requests.push(keep);
                    answer = Some(if keep {
                        refuse(403, "wrong_token")
                    } else {
                        store.answer(&request)
                    });
                }
                end => break end,
            }
        };
        assert_eq!((end, requests.last()), (Step::Removed, Some(&true)));
    }

    #[test]
    fn a_removals_epoch_comes_after_what_landed_before_the_tokens_went() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let [mut a, _b, mut third] = three_with_a_hidden_token(&c, &mut store);
        a.engine_mut().remove("b", T0 + 10);
        a.start();
        let (mut answer, mut at) = (None, None);
        while let Step::Send(request) = a.next(&c, answer.take(), T0 + 10) {
            if at.is_none() && request.path.ends_with("/tokens/keep") {
                edit(&mut third, "y", 7, T0 + 10);
                check(&c, &mut store, &mut third, T0 + 10);
                at = Some(a.engine().current_keys().epoch);
            }
            answer = Some(store.answer(&request));
        }
        // Read in this very check.
        assert_eq!((at, value(&a, "y")), (Some(1), Some(json!(7))));
        assert_eq!(a.engine().current_keys().epoch, 2);
    }

    fn put(store: &mut FakeStore, name: &str, bytes: Vec<u8>) {
        let g = store.groups.values_mut().next().unwrap();
        g.cursor += 1;
        g.files.push((name.into(), g.cursor, bytes));
    }

    // It would be gone from the list, so that nobody can remove it, and keep its place there.
    #[test]
    fn a_device_that_says_it_left_loses_its_tokens() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let [mut a, mut b, mut third] = three_with_a_hidden_token(&c, &mut store);
        // It doesn't take its token off itself.
        b.engine_mut().leave(T0 + 10);
        check(&c, &mut store, &mut b, T0 + 10);
        assert!(store.has_token(a.group(), &[2; 32]));
        let from = store.requests.len();
        check(&c, &mut store, &mut a, T0 + 11);
        check(&c, &mut store, &mut third, T0 + 12);
        assert_eq!(a.engine().devices(T0 + 12).len(), 2);
        for (token, kept) in [(1, true), (3, true), (2, false), (8, false)] {
            assert_eq!(store.has_token(a.group(), &[token; 32]), kept, "{token}");
        }
        // Once each.
        assert_eq!(keeps(&store, from), 2);
        check(&c, &mut store, &mut a, T0 + DAY);
        assert_eq!(keeps(&store, from), 2);
    }

    // The stolen device starts an epoch just before its removal and never tells of it, or names a
    // device in it that nobody knows.
    #[test]
    fn a_removal_takes_the_tokens_off_before_its_epoch_whatever_the_current_one_lacks() {
        for made_up in [false, true] {
            let c = FakeCrypto::default();
            let mut store = FakeStore::default();
            let [mut a, b, third] = three_with_a_hidden_token(&c, &mut store);
            let by = b.engine().device_key().clone();
            let current = a.engine().current_keys().clone();
            let next = EpochKeys::generate(&c, current.epoch + 1);
            let mut to = vec![by.public];
            to.extend([&a, &third].map(|d| d.engine().device_key().public));
            to.extend(made_up.then_some([77; 32]));
            put(
                &mut store,
                "theirs",
                keys::key_file(&c, &current, &next, &by, &to, 100),
            );
            check(&c, &mut store, &mut a, T0 + 9);
            assert_eq!(a.engine().current_keys(), &next);
            a.engine_mut().remove("b", T0 + 10);
            let from = store.requests.len();
            check(&c, &mut store, &mut a, T0 + 10);
            assert!(!store.has_token(a.group(), &[8; 32]));
            let place = |what: &dyn Fn(&str) -> bool| {
                store.requests[from..].iter().position(|r| what(r)).unwrap()
            };
            let swept = place(&|r| r.ends_with("/tokens/keep"));
            assert!(swept < place(&|r| r.starts_with("PUT")), "{made_up}");
        }
    }

    // Each check finds another key file that may still open in a later one.
    #[test]
    fn files_that_dont_open_cant_hold_a_removal_up() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let [mut a, b, _third] = three_with_a_hidden_token(&c, &mut store);
        a.engine_mut().remove("b", T0 + 10);
        let by = b.engine().device_key().clone();
        let mut checks = 0;
        // For as long as one of its tokens is there.
        while store.has_token(a.group(), &[2; 32]) || store.has_token(a.group(), &[8; 32]) {
            let epoch = a.engine().current_keys().epoch;
            let [before, next] = [epoch, epoch + 1].map(|e| EpochKeys::generate(&c, e));
            let junk = keys::key_file(&c, &before, &next, &by, &[by.public], 0);
            put(&mut store, &format!("junk{checks}"), junk);
            checks += 1;
            check(&c, &mut store, &mut a, T0 + 10 + checks * 600_000);
            assert!(checks < 10, "its removal never ends");
        }
        for i in 1..5 {
            check(&c, &mut store, &mut a, T0 + 10 + (checks + i) * 600_000);
        }
        assert_eq!(a.engine().current_keys().epoch, 2);
        assert!(!a.engine().removal_open());
    }

    // Its welcome says from where on the old one each older key is refused; on the new one, a device
    // that hadn't heard of the removal let the removed one in again.
    #[test]
    fn a_new_device_whose_group_was_made_again_before_its_first_check_takes_no_older_keys_file() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let [mut a, mut b, _third] = three_with_a_hidden_token(&c, &mut store);
        let older = a.engine().current_keys().clone();
        for n in 0..20 {
            edit(&mut a, "x", n, T0 + 10 + n as u64);
            check(&c, &mut store, &mut a, T0 + 10 + n as u64);
        }
        a.engine_mut().remove("c", T0 + 40);
        check(&c, &mut store, &mut a, T0 + 41);
        assert_ne!(a.engine().current_keys(), &older);
        let mut new = let_in(&c, &mut store, &mut a, T0 + 42);
        store.groups.clear();
        for now in [T0 + 43, T0 + 44] {
            check(&c, &mut store, &mut b, now);
        }
        store.add_token(new.group(), &[5; 32]);
        let mut records = RecordSet::new();
        let stamp = Stamp::new(T0 + 45, 0, "c");
        records.set("y", Kind::Setting, "value", json!(1), stamp);
        let file = SyncFile {
            device: "c".into(),
            seq: 1000,
            time: T0 + 45,
            content: Content::Change,
            records,
        };
        put(&mut store, "older", file::seal_file(&c, &older, &file));
        store.add_token(a.group(), &[1; 32]);
        for d in [&mut new, &mut a] {
            check(&c, &mut store, d, T0 + 46);
            assert_eq!(value(d, "y"), None);
        }
        check(&c, &mut store, &mut new, T0 + 47);
        assert_eq!(value(&new, "x"), Some(json!(19)));
    }
}

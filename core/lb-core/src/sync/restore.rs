// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A new device's side of restoring a group from its recovery phrase (docs/design.md §8.7),
//! sans-IO, through Little Browser's sync store: with the phrase's own token it lets in a write
//! token of its own, reads the group's files, opens the key files sealed to the phrase's key and
//! becomes a device of the group with what it read. No other device takes part, so it works
//! after every device is lost. Like [`Joining`](super::join::Joining), the shell sends the
//! requests one at a time and hands back each answer:
//!
//! ```text
//! let mut restoring = Restoring::new(crypto, &words, &route, &device_id, name, platform)?;
//! let mut answer = None;
//! loop {
//!     match restoring.next(crypto, answer.take(), now) {
//!         JoinStep::Send(request) => answer = Some(send(request)),
//!         JoinStep::Joined(driver) => break,   // save it and check
//!         JoinStep::Failed(why) => break,      // Refused or Unreachable
//!         JoinStep::Wait(_) => unreachable!(), // restoring never waits
//!     }
//! }
//! ```
//!
//! A phrase that was replaced by a newer one, or removed, opens nothing: its token is off the
//! store, and the newer epochs aren't sealed to its key.

use std::collections::{BTreeMap, VecDeque};

use super::crypto::{Crypto, Key};
use super::driver::{self, Driver};
use super::engine::{Engine, Received, READ_TRIES};
use super::join::{JoinFailure, JoinStep};
use super::keys::{self, DeviceKey, KeyFile};
use super::recovery::{PhraseError, RecoveryPhrase};
use super::store::{self, Code, Download, FileEntry, Group, Request, Response, StoreError};

#[derive(Debug, Clone, PartialEq, Eq)]
enum Waiting {
    Nothing,
    /// Letting this device's token in with the phrase's.
    Token,
    List,
    File(FileEntry),
    Fetch(FileEntry),
    /// Taking this device's token off again, then failing so.
    Remove(JoinFailure),
}

/// A new device restoring a group from its recovery phrase.
#[derive(Debug)]
pub struct Restoring {
    phrase: RecoveryPhrase,
    route: String,
    device: String,
    name: String,
    platform: String,
    device_key: DeviceKey,
    /// This device's own write token and its hash.
    token: (Key, String),
    /// The token may be on the store: restoring that fails takes it off again, so retries
    /// don't fill the group's tokens.
    added: bool,
    waiting: Waiting,
    to_fetch: VecDeque<FileEntry>,
    /// The listed files whose contents came with the list, by name: read without a download.
    bodies: BTreeMap<String, Vec<u8>>,
    /// Every file of the group, in cursor order.
    fetched: Vec<(FileEntry, Vec<u8>)>,
}

impl Restoring {
    /// Starts restoring the group of the phrase the user typed (`text`, see
    /// [`RecoveryPhrase::parse`]) from the sync store at `route`, as device `device` named
    /// `name` on `platform`.
    pub fn new(
        crypto: &dyn Crypto,
        text: &str,
        route: &str,
        device: &str,
        name: &str,
        platform: &str,
    ) -> Result<Self, PhraseError> {
        let phrase = RecoveryPhrase::parse(crypto, text)?;
        Ok(Restoring {
            phrase,
            route: route.to_string(),
            device: device.to_string(),
            name: name.to_string(),
            platform: platform.to_string(),
            device_key: DeviceKey::generate(crypto),
            token: driver::new_device_token(crypto),
            added: false,
            waiting: Waiting::Nothing,
            to_fetch: VecDeque::new(),
            bodies: BTreeMap::new(),
            fetched: Vec::new(),
        })
    }

    /// The sync store's address: where the requests go, and the group's route once restored.
    pub fn route(&self) -> &str {
        &self.route
    }

    /// The group as the phrase's token reaches it.
    fn with_phrase(&self, crypto: &dyn Crypto) -> Group {
        Group {
            id: self.phrase.group,
            token: self.phrase.token(crypto),
        }
    }

    /// The group as this device's own token reaches it.
    fn own(&self) -> Group {
        Group {
            id: self.phrase.group,
            token: self.token.0,
        }
    }

    /// The next step, given the answer to the last request (`None` before the first, or when
    /// none came), at `now` (Unix milliseconds).
    pub fn next(&mut self, crypto: &dyn Crypto, answer: Option<Response>, now: u64) -> JoinStep {
        let waiting = std::mem::replace(&mut self.waiting, Waiting::Nothing);
        if let Waiting::Remove(why) = waiting {
            // Best effort, whatever the answer.
            return JoinStep::Failed(why);
        }
        let answer = match (waiting == Waiting::Nothing, answer) {
            (true, _) => {
                let add = self.with_phrase(crypto).add_token(crypto, &self.token.0);
                return self.send(Waiting::Token, add);
            }
            (false, Some(answer)) if answer.status != 0 => answer,
            (false, _) => {
                // No answer to letting the token in: it may have gone in all the same.
                self.added |= waiting == Waiting::Token;
                return self.fail(crypto, JoinFailure::Unreachable);
            }
        };
        match self.answered(crypto, waiting, &answer, now) {
            Ok(step) => step,
            Err(err) => self.fail(crypto, failure(&err)),
        }
    }

    /// What takes this device's token off the store when the user cancels restoring, for the
    /// shell to send without waiting for its answer; `None` when it never went in.
    pub fn cancel(&self, crypto: &dyn Crypto) -> Option<Request> {
        (self.added || self.waiting == Waiting::Token).then(|| self.remove_token(crypto))
    }

    fn remove_token(&self, crypto: &dyn Crypto) -> Request {
        self.with_phrase(crypto).remove_token(&self.token.1)
    }

    /// Ends restoring with `why`, taking this device's token off first if it may have gone in.
    fn fail(&mut self, crypto: &dyn Crypto, why: JoinFailure) -> JoinStep {
        if !std::mem::take(&mut self.added) {
            return JoinStep::Failed(why);
        }
        let remove = self.remove_token(crypto);
        self.send(Waiting::Remove(why), remove)
    }

    fn send(&mut self, waiting: Waiting, request: Request) -> JoinStep {
        self.waiting = waiting;
        JoinStep::Send(request)
    }

    fn answered(
        &mut self,
        crypto: &dyn Crypto,
        waiting: Waiting,
        answer: &Response,
        now: u64,
    ) -> Result<JoinStep, StoreError> {
        match waiting {
            Waiting::Nothing | Waiting::Remove(_) => unreachable!("handled by next"),
            Waiting::Token => {
                if let Err(err) = store::read_done(answer) {
                    // Only the store's own refusal says the token surely didn't go in.
                    self.added = err.code().is_none();
                    return Err(err);
                }
                self.added = true;
                Ok(self.send(Waiting::List, self.own().list(0, None, true)))
            }
            Waiting::List => {
                let list = store::read_list(answer)?;
                let last = list.files.last().map(|f| f.cursor);
                self.to_fetch.extend(list.files);
                self.bodies.extend(list.bodies);
                match (list.more, last) {
                    (true, Some(after)) => {
                        Ok(self.send(Waiting::List, self.own().list(after, None, true)))
                    }
                    _ => Ok(self.fetch_next(crypto, now)),
                }
            }
            Waiting::File(entry) => match store::read_download(answer) {
                Ok(Download::File(bytes)) => {
                    let bytes = store::whole(bytes, entry.size)?;
                    self.fetched.push((entry, bytes));
                    Ok(self.fetch_next(crypto, now))
                }
                Ok(Download::Fetch(location)) => {
                    Ok(self.send(Waiting::Fetch(entry), store::fetch(&location)))
                }
                // Deleted since it was listed (a snapshot replaced it).
                Err(err) if err.code() == Some(&Code::NoFile) => Ok(self.fetch_next(crypto, now)),
                Err(err) => Err(err),
            },
            // Deleted between the redirect and the download (a snapshot replaced it).
            Waiting::Fetch(_) if store::is_gone(answer) => Ok(self.fetch_next(crypto, now)),
            Waiting::Fetch(entry) => {
                let bytes = store::read_bytes(answer).map_err(|_| StoreError::Unreachable)?;
                let bytes = store::whole(bytes, entry.size)?;
                self.fetched.push((entry, bytes));
                Ok(self.fetch_next(crypto, now))
            }
        }
    }

    fn fetch_next(&mut self, crypto: &dyn Crypto, now: u64) -> JoinStep {
        // A file whose contents came with the list, at its listed size, needs no download.
        while let Some(entry) = self.to_fetch.front() {
            let came = self.bodies.remove(&entry.name);
            match came.map(|b| store::whole(b, entry.size)) {
                Some(Ok(bytes)) => {
                    let entry = self.to_fetch.pop_front().expect("the front one");
                    self.fetched.push((entry, bytes));
                }
                _ => break,
            }
        }
        match self.to_fetch.pop_front() {
            Some(entry) => {
                let get = self.own().get_file(&entry.name);
                self.send(Waiting::File(entry), get)
            }
            None => match self.driver(crypto, now) {
                Ok(driver) => JoinStep::Joined(Box::new(driver)),
                Err(why) => self.fail(crypto, why),
            },
        }
    }

    /// The device of the group the files make, with its own record to upload. Refused when the
    /// phrase opens no key file, or the group's newest epoch isn't sealed to it. When it opens
    /// keys but nothing written under them, the group's devices haven't put a copy of everything
    /// under the newest key yet: joining then would look like an empty group, so it is to be
    /// tried again, as when the store can't be reached.
    ///
    /// It reads the group's files as a device holding the recovery key would, by every rule a
    /// device reads key files with (`Engine::received`), from the epoch whose key file the
    /// phrase's own key wrote ([`Engine::keep_phrase`]): nobody without the phrase could
    /// have. Another key file of that epoch counts after it, when it is from one of the devices
    /// that one went to. A phrase made before such key files has none; then its oldest epoch is
    /// trusted, which a device that held the group's keys could fake.
    fn driver(&self, crypto: &dyn Crypto, now: u64) -> Result<Driver, JoinFailure> {
        let recovery = self.phrase.key(crypto);
        let opened: Vec<(KeyFile, u64)> = self
            .fetched
            .iter()
            .filter(|(_, bytes)| keys::is_key_file(bytes))
            .filter_map(|(entry, bytes)| {
                let file = keys::read_key_file(crypto, &recovery, None, bytes).ok()?;
                file.keys.is_some().then_some((file, entry.cursor))
            })
            .collect();
        let oldest = opened.iter().map(|(file, _)| file.epoch).min();
        let oldest = oldest.ok_or(JoinFailure::Refused)?;
        let own = |file: &KeyFile| file.proven && file.writer == Some(recovery.public);
        let anchored = opened.iter().any(|(file, _)| own(file));
        let trusted = |(file, at): &&(KeyFile, u64)| {
            let after_own = opened
                .iter()
                .any(|(first, from)| own(first) && first.epoch == file.epoch && from <= at);
            after_own || (!anchored && file.epoch == oldest)
        };
        let start = opened.iter().filter(trusted).cloned().collect();
        let mut engine =
            Engine::restored(&self.device, recovery.clone(), start).ok_or(JoinFailure::Refused)?;
        let mut removed = false;
        // A key file that doesn't open may do so in a later check, and what comes after it waits
        // for that: here the later checks are the same files again.
        for _ in 0..READ_TRIES {
            engine.start_reading();
            let after = engine.cursor();
            for (entry, bytes) in self.fetched.iter().filter(|(e, _)| e.cursor > after) {
                if engine.listed(entry) {
                    // A newer epoch isn't sealed to the phrase: it was replaced, or removed.
                    removed |= engine.received(crypto, entry, bytes, now) == Received::Removed;
                }
            }
            if engine.has_read_all() {
                break;
            }
        }
        if removed {
            return Err(JoinFailure::Refused);
        }
        // The newest key file names the phrase and doesn't give it the key: another device does.
        if engine.lacks_a_key() || engine.records().records().next().is_none() {
            return Err(JoinFailure::Unreachable);
        }
        engine.use_device_key(self.device_key.clone());
        engine.register(&self.name, &self.platform, &self.token.1, now);
        engine.say_restored(now);
        Ok(Driver::new(engine, self.own(), true))
    }
}

/// How a store's answer ends restoring: refused for good (the phrase opens nothing there), or
/// not reached.
fn failure(err: &StoreError) -> JoinFailure {
    match err.code() {
        Some(code) if code.is_temporary() => JoinFailure::Unreachable,
        Some(_) => JoinFailure::Refused,
        None => JoinFailure::Unreachable,
    }
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::super::clock::Stamp;
    use super::super::crypto::fake::FakeCrypto;
    use super::super::driver::Step;
    use super::super::engine::DeviceInfo;
    use super::super::fake_store::{refuse, FakeStore};
    use super::super::file::{seal_file, Content, SyncFile};
    use super::super::keys::EpochKeys;
    use super::super::records::{Kind, RecordSet};
    use super::super::recovery;
    use super::super::schedule::Outcome;
    use super::super::told::{Maker, News};
    use super::*;

    const T0: u64 = 1_700_000_000_000;
    const ROUTE: &str = "https://sync.example/";
    const HOUR: u64 = 3_600_000;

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

    /// The group's first device, its group made on the store, with a bookmark.
    fn group(c: &FakeCrypto, store: &mut FakeStore) -> Driver {
        let mut engine = Engine::new(
            "a",
            DeviceKey::generate(c),
            EpochKeys::derive(c, 1, [3; 32]),
        );
        engine.register("Laptop", "macos", &store::token_hash(c, &[1; 32]), T0);
        engine.edit("b1", Kind::Bookmark, "title", json!("Kept"), T0);
        let mut a = Driver::new(
            engine,
            Group {
                id: [9; 16],
                token: [1; 32],
            },
            false,
        );
        assert_eq!(check(c, store, &mut a, T0), Step::Done(Outcome::Uploaded));
        a
    }

    /// Makes a phrase on `a` as the shell does: its token goes in, then the group is sealed to
    /// it, and what takes the old phrase's token off goes out.
    fn make_phrase(
        c: &FakeCrypto,
        store: &mut FakeStore,
        a: &mut Driver,
        now: u64,
    ) -> RecoveryPhrase {
        let (phrase, add) = recovery::new_phrase(c, a);
        assert_eq!(store.answer(&add).status, 204);
        let used = recovery::use_phrase(c, a, &phrase, now);
        assert!(used.is_the_groups);
        if let Some(remove) = used.remove_token {
            assert_eq!(store.answer(&remove).status, 204);
        }
        check(c, store, a, now);
        phrase
    }

    fn words(c: &FakeCrypto, phrase: &RecoveryPhrase) -> String {
        phrase.words(c).join(" ")
    }

    /// Runs restoring to its end, the store answering.
    fn restore(c: &FakeCrypto, store: &mut FakeStore, text: &str, now: u64) -> JoinStep {
        let mut r = Restoring::new(c, text, ROUTE, "new", "Phone", "android").unwrap();
        assert_eq!(r.route(), ROUTE);
        let mut answer = None;
        for _ in 0..500 {
            match r.next(c, answer.take(), now) {
                JoinStep::Send(request) => answer = Some(store.answer(&request)),
                done => return done,
            }
        }
        panic!("restoring that doesn't end");
    }

    fn title(d: &Driver, id: &str) -> Option<String> {
        d.engine()
            .records()
            .get(id)?
            .text("title")
            .map(str::to_string)
    }

    fn names(devices: &[DeviceInfo]) -> Vec<&str> {
        devices.iter().map(|d| d.name.as_str()).collect()
    }

    #[test]
    fn a_new_device_gets_the_group_back_with_the_phrase_alone() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        assert!(!a.engine().has_recovery());
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        assert!(a.engine().has_recovery());

        let JoinStep::Joined(mut back) = restore(&c, &mut store, &words(&c, &phrase), T0 + HOUR)
        else {
            panic!("not restored");
        };
        // It has the group's records before it even checks.
        assert_eq!(title(&back, "b1").as_deref(), Some("Kept"));
        assert_eq!(back.group().id, [9; 16]);
        assert_ne!(back.group().token, phrase.token(&c));
        // Its first check reads nothing new and sends its own record up.
        assert_eq!(
            check(&c, &mut store, &mut back, T0 + HOUR),
            Step::Done(Outcome::Uploaded)
        );
        assert!(back.has_read());
        // The lost device sees it, and it sees the lost device.
        check(&c, &mut store, &mut a, T0 + HOUR + 1);
        assert_eq!(names(&a.engine().devices(T0 + HOUR)), ["Laptop", "Phone"]);
        assert_eq!(
            names(&back.engine().devices(T0 + HOUR)),
            ["Phone", "Laptop"]
        );
        // Edits flow both ways.
        back.engine_mut()
            .edit("b2", Kind::Bookmark, "title", json!("New"), T0 + HOUR + 2);
        check(&c, &mut store, &mut back, T0 + HOUR + 2);
        check(&c, &mut store, &mut a, T0 + HOUR + 3);
        assert_eq!(title(&a, "b2").as_deref(), Some("New"));
    }

    #[test]
    fn a_phrase_is_the_groups_until_a_newer_one_or_a_removal_ends_it() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        // Made, but not in use yet: its token goes in first.
        let (unused, _) = recovery::new_phrase(&c, &a);
        assert!(!recovery::is_the_groups(&c, &a, &unused));
        let first = make_phrase(&c, &mut store, &mut a, T0 + 1);
        assert!(recovery::is_the_groups(&c, &a, &first));
        let second = make_phrase(&c, &mut store, &mut a, T0 + 2);
        assert!(!recovery::is_the_groups(&c, &a, &first));
        assert!(recovery::is_the_groups(&c, &a, &second));
        // It still is one when a device leaves, and none once one is removed.
        rotate(&c, &mut store, &mut a, "t1", T0 + HOUR);
        assert!(recovery::is_the_groups(&c, &a, &second));
        a.engine_mut().remove("t1", T0 + 2 * HOUR);
        assert!(!recovery::is_the_groups(&c, &a, &second));
        let third = make_phrase(&c, &mut store, &mut a, T0 + 3 * HOUR);
        assert!(recovery::is_the_groups(&c, &a, &third));
        recovery::remove_phrase(&mut a, None, T0 + 4 * HOUR);
        assert!(!recovery::is_the_groups(&c, &a, &third));
    }

    #[test]
    fn a_phrase_that_doesnt_become_the_groups_leaves_no_token() {
        // A stolen device wrote the group's record of its phrase with the last stamp there is.
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let last = Stamp::new(u64::MAX, u32::MAX, "lost");
        let mut records = RecordSet::new();
        for (field, byte) in [("public_key", 7), ("token_hash", 8)] {
            let value = json!(store::b64(&[byte; 32]));
            records.set("recovery", Kind::Recovery, field, value, last.clone());
        }
        let file = SyncFile {
            device: "lost".into(),
            seq: 1,
            time: T0 + 1,
            content: Content::Change,
            records,
        };
        let sealed = seal_file(&c, a.engine().current_keys(), &file);
        upload(&mut store, "theirs", sealed);
        check(&c, &mut store, &mut a, T0 + 1);

        let tokens = |store: &FakeStore| store.groups.values().next().unwrap().tokens.clone();
        let before = tokens(&store);
        let (phrase, add) = recovery::new_phrase(&c, &a);
        assert_eq!(store.answer(&add).status, 204);
        assert_ne!(tokens(&store), before);
        let used = recovery::use_phrase(&c, &mut a, &phrase, T0 + 2);
        assert!(!used.is_the_groups && !recovery::is_the_groups(&c, &a, &phrase));
        assert_eq!(store.answer(&used.remove_token.unwrap()).status, 204);
        assert_eq!(tokens(&store), before);
    }

    /// A new epoch on `a`: a device it let in leaves again.
    fn rotate(c: &FakeCrypto, store: &mut FakeStore, a: &mut Driver, who: &str, now: u64) {
        let hello = crate::sync::pairing::Hello {
            device: who.into(),
            name: "Tablet".into(),
            platform: "android".into(),
            public_key: DeviceKey::generate(c).public,
            token: None,
            reads: None,
        };
        let before = a.engine().current_keys().epoch;
        a.engine_mut().admit(c, &hello, now);
        let engine = a.engine_mut();
        engine.edit(who, Kind::Device, "left", json!(true), now);
        check(c, store, a, now);
        assert_eq!(a.engine().current_keys().epoch, before + 1);
    }

    /// Puts `bytes` on the store as anyone with a write token can.
    fn upload(store: &mut FakeStore, name: &str, bytes: Vec<u8>) {
        let g = store.groups.values_mut().next().unwrap();
        g.cursor += 1;
        g.files.push((name.into(), g.cursor, bytes));
    }

    #[test]
    fn restoring_after_rotations_reads_the_newest_epoch() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        rotate(&c, &mut store, &mut a, "t1", T0 + 2);
        rotate(&c, &mut store, &mut a, "t2", T0 + 3);
        a.engine_mut()
            .edit("b2", Kind::Bookmark, "title", json!("Late"), T0 + 4);
        check(&c, &mut store, &mut a, T0 + 4);

        let JoinStep::Joined(mut back) = restore(&c, &mut store, &words(&c, &phrase), T0 + HOUR)
        else {
            panic!("not restored");
        };
        assert_eq!(back.engine().current_keys(), a.engine().current_keys());
        assert_eq!(back.engine().all_keys().len(), 3);
        assert_eq!(title(&back, "b2").as_deref(), Some("Late"));
        check(&c, &mut store, &mut back, T0 + HOUR);
        back.engine_mut()
            .edit("b3", Kind::Bookmark, "title", json!("Back"), T0 + HOUR + 1);
        check(&c, &mut store, &mut back, T0 + HOUR + 1);
        check(&c, &mut store, &mut a, T0 + HOUR + 2);
        assert_eq!(title(&a, "b3").as_deref(), Some("Back"));
    }

    #[test]
    fn forged_key_files_neither_stop_restoring_nor_give_it_their_key() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        let epoch = a.engine().current_keys().epoch;
        let guessed = EpochKeys::generate(&c, epoch);
        // The next epoch with random entries, as if the phrase had been replaced; and the next
        // epoch with a key of the forger's sealed to the recovery key.
        let stranger = DeviceKey::generate(&c).public;
        let theirs = EpochKeys::generate(&c, epoch + 1);
        let recovery = phrase.key(&c).public;
        upload(
            &mut store,
            "random",
            keys::key_file_v3(&c, &guessed, &theirs, &DeviceKey::generate(&c), &[stranger]),
        );
        upload(
            &mut store,
            "theirs",
            keys::key_file_v3(&c, &guessed, &theirs, &DeviceKey::generate(&c), &[recovery]),
        );
        let JoinStep::Joined(back) = restore(&c, &mut store, &words(&c, &phrase), T0 + HOUR) else {
            panic!("not restored");
        };
        assert_eq!(back.engine().current_keys(), a.engine().current_keys());
        assert!(!back.engine().all_keys().contains(&theirs));
        assert_eq!(title(&back, "b1").as_deref(), Some("Kept"));
    }

    #[test]
    fn a_key_file_sealed_to_the_phrase_by_another_device_isnt_trusted() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let mut lost = Driver::new(
            Engine::new(
                "lost",
                DeviceKey::generate(&c),
                EpochKeys::derive(&c, 1, [3; 32]),
            ),
            Group {
                id: [9; 16],
                token: [2; 32],
            },
            true,
        );
        lost.engine_mut()
            .register("Lost", "macos", &store::token_hash(&c, &[2; 32]), T0);
        store.add_token(lost.group(), &[2; 32]);
        check(&c, &mut store, &mut lost, T0 + 1);
        check(&c, &mut store, &mut a, T0 + 1);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 2);
        check(&c, &mut store, &mut lost, T0 + 3);
        // The stolen device knows the recovery key's public half: it seals a key of its own to
        // it, at an epoch older than the phrase's, and goes.
        let recovery = phrase.key(&c).public;
        let theirs = EpochKeys::generate(&c, 1);
        let forged = keys::key_file_v3(
            &c,
            &EpochKeys::generate(&c, 0),
            &theirs,
            lost.engine().device_key(),
            &[recovery],
        );
        upload(&mut store, "theirs", forged);
        lost.engine_mut().leave(T0 + 4);
        check(&c, &mut store, &mut lost, T0 + 4);
        check(&c, &mut store, &mut a, T0 + 5);
        assert_eq!(a.engine().current_keys().epoch, 3);

        let JoinStep::Joined(back) = restore(&c, &mut store, &words(&c, &phrase), T0 + HOUR) else {
            panic!("not restored");
        };
        assert_eq!(back.engine().current_keys(), a.engine().current_keys());
        assert!(!back.engine().all_keys().contains(&theirs));
        assert_eq!(title(&back, "b1").as_deref(), Some("Kept"));
    }

    #[test]
    fn a_phrase_made_while_a_device_read_only_older_key_files_trusts_its_oldest_epoch() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        // A device of the group whose version reads only key files that name no writer.
        a.engine_mut().edit(
            "old",
            Kind::Device,
            super::super::engine::DEVICE_READS,
            json!(2),
            T0 + 1,
        );
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        let JoinStep::Joined(back) = restore(&c, &mut store, &words(&c, &phrase), T0 + HOUR) else {
            panic!("not restored");
        };
        assert_eq!(back.engine().current_keys(), a.engine().current_keys());
        assert_eq!(title(&back, "b1").as_deref(), Some("Kept"));
    }

    #[test]
    fn restoring_reads_redirected_paged_and_vanished_files() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        store.redirect = true;
        store.page = 1;
        let mut r =
            Restoring::new(&c, &words(&c, &phrase), ROUTE, "new", "Phone", "android").unwrap();
        let mut answer = None;
        let mut gets = 0;
        let mut fetched = 0;
        let joined = loop {
            match r.next(&c, answer.take(), T0 + HOUR) {
                JoinStep::Send(request) => {
                    let is_get =
                        request.method == store::Method::Get && request.path.contains("/files/");
                    gets += usize::from(is_get);
                    answer = Some(if is_get && gets == 2 {
                        // The file after the key file was deleted after it was listed.
                        refuse(404, "no_file")
                    } else {
                        fetched += usize::from(request.path.starts_with("blobs/"));
                        store.answer(&request)
                    });
                }
                done => break done,
            }
        };
        assert!(gets >= 3);
        assert_eq!(fetched, gets - 1);
        assert!(
            store
                .requests
                .iter()
                .filter(|r| r.contains("files?after="))
                .count()
                >= 2
        );
        // The vanished file is skipped; on a real store a later snapshot holds what it had.
        assert!(matches!(joined, JoinStep::Joined(_)), "{joined:?}");
    }

    #[test]
    fn restoring_reads_files_that_came_with_the_list_without_downloading_them() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        store.bodies = true;
        store.page = 1;
        store.requests.clear();
        let mut r =
            Restoring::new(&c, &words(&c, &phrase), ROUTE, "new", "Phone", "android").unwrap();
        let mut answer = None;
        let joined = loop {
            match r.next(&c, answer.take(), T0 + HOUR) {
                JoinStep::Send(request) => answer = Some(store.answer(&request)),
                done => break done,
            }
        };
        assert!(matches!(joined, JoinStep::Joined(_)), "{joined:?}");
        let downloads = store
            .requests
            .iter()
            .filter(|r| r.starts_with("GET") && r.contains("/files/"))
            .count();
        assert_eq!(downloads, 0, "{:?}", store.requests);
    }

    #[test]
    fn restoring_skips_a_file_gone_from_its_address() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        store.redirect = true;
        let mut r =
            Restoring::new(&c, &words(&c, &phrase), ROUTE, "new", "Phone", "android").unwrap();
        let mut answer = None;
        let mut blobs = 0;
        let joined = loop {
            match r.next(&c, answer.take(), T0 + HOUR) {
                JoinStep::Send(request) => {
                    let blob = request.path.starts_with("blobs/");
                    blobs += usize::from(blob);
                    // The second file was deleted between its redirect and its download.
                    answer = Some(if blob && blobs == 2 {
                        Response {
                            status: 404,
                            headers: vec![],
                            body: b"<Error><Code>NoSuchKey</Code></Error>".to_vec(),
                        }
                    } else {
                        store.answer(&request)
                    });
                }
                done => break done,
            }
        };
        assert!(blobs >= 3, "{blobs}");
        assert!(matches!(joined, JoinStep::Joined(_)), "{joined:?}");
    }

    #[test]
    fn without_its_key_file_the_phrase_opens_nothing() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        for g in store.groups.values_mut() {
            g.files.retain(|(_, _, bytes)| !keys::is_key_file(bytes));
        }
        assert!(matches!(
            restore(&c, &mut store, &words(&c, &phrase), T0 + HOUR),
            JoinStep::Failed(JoinFailure::Refused)
        ));
    }

    #[test]
    fn words_that_arent_a_phrase_dont_start() {
        let c = FakeCrypto::default();
        assert!(matches!(
            Restoring::new(&c, "abandon ability", ROUTE, "n", "P", "android"),
            Err(PhraseError::WordCount(2))
        ));
        let typo = std::iter::repeat_n("zzzz", 24)
            .collect::<Vec<_>>()
            .join(" ");
        assert!(matches!(
            Restoring::new(&c, &typo, ROUTE, "n", "P", "android"),
            Err(PhraseError::UnknownWord(1))
        ));
    }

    #[test]
    fn a_phrase_for_no_group_on_this_store_is_refused() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let stranger = RecoveryPhrase::generate(&c, [5; 16]);
        assert!(matches!(
            restore(&c, &mut store, &words(&c, &stranger), T0),
            JoinStep::Failed(JoinFailure::Refused)
        ));
    }

    #[test]
    fn a_replaced_or_removed_phrase_opens_nothing() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let old = make_phrase(&c, &mut store, &mut a, T0 + 1);
        let newer = make_phrase(&c, &mut store, &mut a, T0 + 2);
        assert!(matches!(
            restore(&c, &mut store, &words(&c, &old), T0 + HOUR),
            JoinStep::Failed(JoinFailure::Refused)
        ));
        assert!(matches!(
            restore(&c, &mut store, &words(&c, &newer), T0 + HOUR),
            JoinStep::Joined(_)
        ));

        // By name, only the one the group has: the other was replaced meanwhile.
        let key = |phrase: &RecoveryPhrase| store::b64(&phrase.key(&c).public);
        let had = a.engine().phrase_info(T0 + 3).unwrap().key;
        assert_eq!(had, key(&newer));
        assert_eq!(
            recovery::remove_phrase(&mut a, Some(&key(&old)), T0 + 3),
            None
        );
        assert_eq!(a.engine().phrase_info(T0 + 3).unwrap().key, had);

        let remove = recovery::remove_phrase(&mut a, Some(&had), T0 + 3).unwrap();
        assert_eq!(store.answer(&remove).status, 204);
        assert_eq!(recovery::remove_phrase(&mut a, None, T0 + 3), None);
        assert!(!a.engine().has_recovery());
        check(&c, &mut store, &mut a, T0 + 3);
        assert!(matches!(
            restore(&c, &mut store, &words(&c, &newer), T0 + HOUR),
            JoinStep::Failed(JoinFailure::Refused)
        ));
    }

    // The others are told that it came with the phrase; its own user knows what is there.
    #[test]
    fn a_restored_device_says_so() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        let now = T0 + HOUR;
        let JoinStep::Joined(mut new) = restore(&c, &mut store, &words(&c, &phrase), now) else {
            panic!("refused");
        };
        check(&c, &mut store, &mut new, now);
        check(&c, &mut store, &mut a, now);
        check(&c, &mut store, &mut new, now);
        assert_eq!(new.engine().devices(now).len(), 2);
        assert_eq!(new.engine().news(now), News::default());
        let news = a.engine().news(now);
        let added: Vec<_> = news.devices.iter().map(|d| d.added.by.clone()).collect();
        assert_eq!((news.phrase, added), (None, vec![Maker::Phrase]));
    }

    #[test]
    fn a_phrase_whose_token_stayed_but_not_its_epochs_is_refused() {
        // The group moved on without the phrase, but its token didn't come off the store.
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        assert!(recovery::remove_phrase(&mut a, None, T0 + 2).is_some());
        check(&c, &mut store, &mut a, T0 + 2);
        assert!(matches!(
            restore(&c, &mut store, &words(&c, &phrase), T0 + HOUR),
            JoinStep::Failed(JoinFailure::Refused)
        ));
    }

    /// Whether `step` takes token `hash` off the store.
    fn removes(step: &JoinStep, hash: &str) -> bool {
        matches!(step, JoinStep::Send(r)
            if r.method == store::Method::Delete && r.path.ends_with(&format!("/tokens/{hash}")))
    }

    #[test]
    fn a_store_that_doesnt_answer_or_is_busy_is_unreachable() {
        let c = FakeCrypto::default();
        let phrase = RecoveryPhrase::generate(&c, [5; 16]);
        let mut r = Restoring::new(&c, &words(&c, &phrase), ROUTE, "n", "P", "android").unwrap();
        let hash = r.token.1.clone();
        assert!(matches!(r.next(&c, None, T0), JoinStep::Send(_)));
        // The token may have gone in: take it off again, whatever the answer.
        assert!(removes(&r.next(&c, None, T0), &hash));
        assert!(matches!(
            r.next(&c, None, T0),
            JoinStep::Failed(JoinFailure::Unreachable)
        ));

        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        let mut r = Restoring::new(&c, &words(&c, &phrase), ROUTE, "n", "P", "android").unwrap();
        let JoinStep::Send(add) = r.next(&c, None, T0) else {
            panic!()
        };
        let JoinStep::Send(_) = r.next(&c, Some(store.answer(&add)), T0) else {
            panic!()
        };
        let hash = r.token.1.clone();
        assert!(removes(&r.next(&c, Some(refuse(503, "busy")), T0), &hash));
        assert!(matches!(
            r.next(&c, Some(refuse(503, "busy")), T0),
            JoinStep::Failed(JoinFailure::Unreachable)
        ));

        // A redirected download that doesn't come.
        let mut r = Restoring::new(&c, &words(&c, &phrase), ROUTE, "n", "P", "android").unwrap();
        store.redirect = true;
        let mut answer = None;
        let end = loop {
            match r.next(&c, answer.take(), T0) {
                JoinStep::Send(request) if request.path.starts_with("blobs/") => {
                    answer = Some(Response {
                        status: 500,
                        ..Response::default()
                    });
                }
                JoinStep::Send(request) => answer = Some(store.answer(&request)),
                done => break done,
            }
        };
        assert!(matches!(end, JoinStep::Failed(JoinFailure::Unreachable)));
    }

    #[test]
    fn restoring_that_fails_or_is_cancelled_takes_its_token_off_again() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        let tokens = store.tokens(a.group());
        // Refused after its token went in: the phrase opens no key file.
        let mut no_keys = FakeStore {
            groups: std::mem::take(&mut store.groups),
            ..FakeStore::default()
        };
        for g in no_keys.groups.values_mut() {
            g.files.retain(|(_, _, bytes)| !keys::is_key_file(bytes));
        }
        assert!(matches!(
            restore(&c, &mut no_keys, &words(&c, &phrase), T0 + HOUR),
            JoinStep::Failed(JoinFailure::Refused)
        ));
        assert_eq!(no_keys.tokens(a.group()), tokens);
        assert!(no_keys.requests.iter().any(|r| r.starts_with("DELETE")));
        store.groups = no_keys.groups;

        // Cancelled: nothing to take off before its token was sent, then its token.
        let mut r = Restoring::new(&c, &words(&c, &phrase), ROUTE, "n", "P", "android").unwrap();
        assert_eq!(r.cancel(&c), None);
        let JoinStep::Send(add) = r.next(&c, None, T0) else {
            panic!()
        };
        assert_eq!(store.answer(&add).status, 204);
        assert_eq!(store.tokens(a.group()), tokens + 1);
        let remove = r.cancel(&c).unwrap();
        assert!(removes(&JoinStep::Send(remove.clone()), &r.token.1));
        assert_eq!(store.answer(&remove).status, 204);
        assert_eq!(store.tokens(a.group()), tokens);
    }

    #[test]
    fn a_refused_token_isnt_taken_off() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let stranger = RecoveryPhrase::generate(&c, [5; 16]);
        restore(&c, &mut store, &words(&c, &stranger), T0);
        assert!(!store.requests.iter().any(|r| r.starts_with("DELETE")));
    }

    #[test]
    fn a_download_cut_short_is_no_answer() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        for redirect in [false, true] {
            store.redirect = redirect;
            let mut r =
                Restoring::new(&c, &words(&c, &phrase), ROUTE, "n", "P", "android").unwrap();
            let mut answer = None;
            let end = loop {
                match r.next(&c, answer.take(), T0 + HOUR) {
                    JoinStep::Send(request) => {
                        let mut got = store.answer(&request);
                        let file = request.path.starts_with("blobs/")
                            || (request.method == store::Method::Get
                                && request.path.contains("/files/"));
                        if file && got.status == 200 {
                            got.body.truncate(3);
                        }
                        answer = Some(got);
                    }
                    done => break done,
                }
            };
            assert!(
                matches!(end, JoinStep::Failed(JoinFailure::Unreachable)),
                "{redirect}: {end:?}"
            );
        }
    }

    // The phrase opens the group's keys, and nothing else of it can be read yet: what is there
    // may still be on its way, so the new device doesn't take the group for an empty one.
    #[test]
    fn a_group_with_no_records_to_read_isnt_restored() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + HOUR);
        let group = store.groups.values_mut().next().unwrap();
        group.files.retain(|(_, _, bytes)| keys::is_key_file(bytes));
        assert!(!group.files.is_empty());
        let end = restore(&c, &mut store, &words(&c, &phrase), T0 + 2 * HOUR);
        assert!(matches!(end, JoinStep::Failed(JoinFailure::Unreachable)));
    }

    // Which a device of the group reads again in the next checks, in case it opens then.
    #[test]
    fn a_key_file_that_says_nothing_doesnt_keep_the_phrase_from_restoring() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        let current = a.engine().current_keys().clone();
        let by = DeviceKey::generate(&c);
        let mut junk = Vec::new();
        for (i, ahead) in [1, 1, 2].into_iter().enumerate() {
            // On a key that nobody has.
            let before = EpochKeys::generate(&c, current.epoch + ahead - 1);
            let next = EpochKeys::generate(&c, current.epoch + ahead);
            junk.push((
                format!("junk{i}"),
                keys::key_file(&c, &before, &next, &by, &[by.public], 0),
            ));
        }
        // Before everything else and after it.
        let files = &mut store.groups.values_mut().next().unwrap().files;
        for (_, cursor, _) in files.iter_mut() {
            *cursor += 1;
        }
        files.insert(0, (junk[0].0.clone(), 1, junk[0].1.clone()));
        store.groups.values_mut().next().unwrap().cursor += 1;
        for (name, bytes) in &junk[1..] {
            upload(&mut store, name, bytes.clone());
        }
        let back = restore(&c, &mut store, &words(&c, &phrase), T0 + HOUR);
        let JoinStep::Joined(mut back) = back else {
            panic!("not restored");
        };
        assert_eq!(title(&back, "b1").as_deref(), Some("Kept"));
        check(&c, &mut store, &mut back, T0 + HOUR);
        // The laptop reads those that came since in as many checks.
        for i in 0..READ_TRIES {
            check(&c, &mut store, &mut a, T0 + HOUR + u64::from(i));
        }
        assert_eq!(names(&a.engine().devices(T0 + HOUR)), ["Laptop", "Phone"]);
    }

    #[test]
    fn a_phrase_given_a_wrong_key_restores_once_a_device_gives_it_the_right_one() {
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let lost = DeviceKey::generate(&c);
        let hello = crate::sync::pairing::Hello {
            device: "lost".into(),
            name: "Lost".into(),
            platform: "macos".into(),
            public_key: lost.public,
            token: None,
            reads: Some(keys::KEY_FILE_VERSION),
        };
        a.engine_mut().admit(&c, &hello, T0 + 1);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        // The stolen device starts the next epoch, and seals another key to the phrase.
        let before = a.engine().current_keys().clone();
        let next = EpochKeys::generate(&c, before.epoch + 1);
        let other = EpochKeys::generate(&c, next.epoch);
        let recovery = phrase.key(&c).public;
        let to = [a.engine().device_key().public, lost.public, recovery];
        let cursor = store.groups.values().next().unwrap().cursor;
        let file = keys::key_file_with(&c, &before, &next, &lost, &to, cursor, |header, to| {
            let keys = if *to == recovery { &other } else { &next };
            keys::entry_for(&c, keys, header, to)
        });
        upload(&mut store, "theirs", file);
        assert!(matches!(
            restore(&c, &mut store, &words(&c, &phrase), T0 + 2),
            JoinStep::Failed(JoinFailure::Unreachable)
        ));

        // The other device sees that the phrase was cheated, and gives it the key.
        check(&c, &mut store, &mut a, T0 + 3);
        assert_eq!(a.engine().current_keys(), &next);
        let JoinStep::Joined(back) = restore(&c, &mut store, &words(&c, &phrase), T0 + HOUR) else {
            panic!("not restored");
        };
        assert_eq!(back.engine().current_keys(), &next);
        assert_eq!(title(&back, "b1").as_deref(), Some("Kept"));
    }

    /// Anyone in the group can name the phrase as the writer of a key file: its public key is in
    /// the records. Only the phrase's own private key proves it.
    #[test]
    fn a_key_file_that_only_claims_to_be_the_phrases_isnt_trusted() {
        for epoch in [3, 50, u32::MAX] {
            let c = FakeCrypto::default();
            let mut store = FakeStore::default();
            let mut a = group(&c, &mut store);
            let phrase = make_phrase(&c, &mut store, &mut a, T0 + 2);
            let public = phrase.key(&c).public;
            let private = DeviceKey::generate(&c).private;
            let theirs = EpochKeys::generate(&c, epoch);
            let before = EpochKeys::generate(&c, epoch - 1);
            let claims = DeviceKey { public, private };
            let forged = keys::key_file(&c, &before, &theirs, &claims, &[public], 0);
            upload(&mut store, "theirs", forged);
            let JoinStep::Joined(back) = restore(&c, &mut store, &words(&c, &phrase), T0 + HOUR)
            else {
                panic!("not restored");
            };
            assert_eq!(
                back.engine().current_keys(),
                a.engine().current_keys(),
                "{epoch}"
            );
        }
    }
}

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

use std::collections::VecDeque;

use super::crypto::{Crypto, Key};
use super::driver::{self, Driver};
use super::engine::Engine;
use super::join::{JoinFailure, JoinStep};
use super::keys::{self, DeviceKey};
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
    waiting: Waiting,
    to_fetch: VecDeque<FileEntry>,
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
            waiting: Waiting::Nothing,
            to_fetch: VecDeque::new(),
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
        let answer = match (waiting == Waiting::Nothing, answer) {
            (true, _) => {
                let add = self.with_phrase(crypto).add_token(crypto, &self.token.0);
                return self.send(Waiting::Token, add);
            }
            (false, Some(answer)) if answer.status != 0 => answer,
            (false, _) => return JoinStep::Failed(JoinFailure::Unreachable),
        };
        match self.answered(crypto, waiting, &answer, now) {
            Ok(step) => step,
            Err(err) => JoinStep::Failed(failure(&err)),
        }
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
            Waiting::Nothing => unreachable!("handled by next"),
            Waiting::Token => {
                store::read_done(answer)?;
                Ok(self.send(Waiting::List, self.own().list(0, None)))
            }
            Waiting::List => {
                let list = store::read_list(answer)?;
                let last = list.files.last().map(|f| f.cursor);
                self.to_fetch.extend(list.files);
                match (list.more, last) {
                    (true, Some(after)) => {
                        Ok(self.send(Waiting::List, self.own().list(after, None)))
                    }
                    _ => Ok(self.fetch_next(crypto, now)),
                }
            }
            Waiting::File(entry) => match store::read_download(answer) {
                Ok(Download::File(bytes)) => {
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
            Waiting::Fetch(entry) => {
                let bytes = store::read_bytes(answer).map_err(|_| StoreError::Unreachable)?;
                self.fetched.push((entry, bytes));
                Ok(self.fetch_next(crypto, now))
            }
        }
    }

    fn fetch_next(&mut self, crypto: &dyn Crypto, now: u64) -> JoinStep {
        match self.to_fetch.pop_front() {
            Some(entry) => {
                let get = self.own().get_file(&entry.name);
                self.send(Waiting::File(entry), get)
            }
            None => match self.driver(crypto, now) {
                Some(driver) => JoinStep::Joined(Box::new(driver)),
                None => JoinStep::Failed(JoinFailure::Refused),
            },
        }
    }

    /// The device of the group the files make, with its own record to upload. `None` when the
    /// phrase opens no key file, or a newer epoch isn't sealed to it.
    fn driver(&self, crypto: &dyn Crypto, now: u64) -> Option<Driver> {
        let recovery = self.phrase.key(crypto);
        let key_files = || {
            self.fetched
                .iter()
                .filter(|(_, bytes)| keys::is_key_file(bytes))
        };
        let found: Vec<_> = key_files()
            .filter_map(|(_, bytes)| keys::open_key_file(crypto, &recovery, bytes).ok())
            .collect();
        let newest = found.iter().map(|k| k.epoch).max()?;
        let newer = key_files().any(|(_, b)| keys::key_file_epoch(b).is_ok_and(|e| e > newest));
        if newer {
            return None;
        }
        let mut engine = Engine::joined(&self.device, self.device_key.clone(), found)?;
        for (entry, bytes) in &self.fetched {
            if engine.listed(entry) {
                engine.received(crypto, entry, bytes, now);
            }
        }
        engine.register(&self.name, &self.platform, &self.token.1, now);
        Some(Driver::new(engine, self.own(), true))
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

    use super::super::crypto::fake::FakeCrypto;
    use super::super::driver::Step;
    use super::super::engine::DeviceInfo;
    use super::super::fake_store::{refuse, FakeStore};
    use super::super::keys::EpochKeys;
    use super::super::records::Kind;
    use super::super::recovery;
    use super::super::schedule::Outcome;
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
        if let Some(remove) = recovery::use_phrase(c, a, &phrase, now) {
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

        let remove = recovery::remove_phrase(&mut a, T0 + 3).unwrap();
        assert_eq!(store.answer(&remove).status, 204);
        assert_eq!(recovery::remove_phrase(&mut a, T0 + 3), None);
        assert!(!a.engine().has_recovery());
        check(&c, &mut store, &mut a, T0 + 3);
        assert!(matches!(
            restore(&c, &mut store, &words(&c, &newer), T0 + HOUR),
            JoinStep::Failed(JoinFailure::Refused)
        ));
    }

    #[test]
    fn a_phrase_whose_token_stayed_but_not_its_epochs_is_refused() {
        // The group moved on without the phrase, but its token didn't come off the store.
        let c = FakeCrypto::default();
        let mut store = FakeStore::default();
        let mut a = group(&c, &mut store);
        let phrase = make_phrase(&c, &mut store, &mut a, T0 + 1);
        assert!(recovery::remove_phrase(&mut a, T0 + 2).is_some());
        check(&c, &mut store, &mut a, T0 + 2);
        assert!(matches!(
            restore(&c, &mut store, &words(&c, &phrase), T0 + HOUR),
            JoinStep::Failed(JoinFailure::Refused)
        ));
    }

    #[test]
    fn a_store_that_doesnt_answer_or_is_busy_is_unreachable() {
        let c = FakeCrypto::default();
        let phrase = RecoveryPhrase::generate(&c, [5; 16]);
        let mut r = Restoring::new(&c, &words(&c, &phrase), ROUTE, "n", "P", "android").unwrap();
        assert!(matches!(r.next(&c, None, T0), JoinStep::Send(_)));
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
}

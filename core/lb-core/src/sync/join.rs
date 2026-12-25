// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The new device's side of adding a device (docs/design.md §8.6), sans-IO, through Little
//! Browser's sync store. Its user types the 8 digits a group device shows ([`Joining::typed`],
//! [`super::typed`]); it answers the group device's CPace message in the pairing slot with its
//! own and its [`Hello`], and waits for the group's device to say yes. It then reads the
//! [`Welcome`](super::pairing::Welcome) and becomes a device of the group. Like the [`Driver`],
//! the shell sends the requests one at a time and hands back each answer:
//!
//! ```text
//! let mut joining = Joining::typed(crypto, &digits, &route, &device_id, name, platform, now)?;
//! let mut answer = None;
//! loop {
//!     match joining.next(crypto, answer.take(), now) {
//!         JoinStep::Send(request) => answer = Some(send(request)),
//!         JoinStep::Wait(ms) => sleep(ms),     // then next(crypto, None, now)
//!         JoinStep::Joined(driver) => break,   // save it and check: everything arrives
//!         JoinStep::Failed(why) => break,
//!     }
//! }
//! ```
//!
//! The new device makes its own write token and sends it in the hello; the group's device lets it
//! in on the store before it answers. A store that can't be reached is asked again until the code
//! stops working.

use super::crypto::{Crypto, Key, Pake};
use super::driver::{self, Driver};
use super::engine::Engine;
use super::file::READS_FILE_VERSION;
use super::keys::DeviceKey;
use super::pairing::{Hello, PairError, Pairing, Welcome, CODE_SECONDS, OWN_STORAGE};
use super::store::{self, Code, Group, Request, Response, StoreError};
use super::typed::{self, TypedCode, WRONG_MARK};

/// How long the new device waits before reading the slot again.
pub const POLL_MS: u64 = 2_000;

/// What the shell does next.
#[derive(Debug)]
pub enum JoinStep {
    /// Send this request and pass the answer to the next [`Joining::next`] (a `Response` with
    /// status 0 when there was none).
    Send(Request),
    /// Call [`Joining::next`] again, with no answer, after this many milliseconds.
    Wait(u64),
    /// In the group: the driver's first check brings everything the group has.
    Joined(Box<Driver>),
    /// Joining is over without joining.
    Failed(JoinFailure),
}

/// Why joining ended without joining.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum JoinFailure {
    /// The code stopped working (10 minutes) before the group's device said yes, or its slot is
    /// gone: it said no, or cancelled.
    Expired,
    /// The sync store couldn't be reached until the code stopped working.
    Unreachable,
    /// The store refused the hello, or the welcome can't be read or brings nothing to join.
    Refused,
    /// A typed code that no device shows, or that isn't the one it shows.
    WrongCode,
    /// The new device's version can't read the group's key files (`Engine::can_let_in`): it must
    /// be updated first. Only the group's device says this.
    Outdated,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Waiting {
    Nothing,
    /// Reading the slot for the group device's CPace message.
    Offer,
    Hello,
    /// The answer to the write went missing: a look at the slot is due, before writing again.
    Look,
    Looking,
    /// The slot's next read is due.
    Due,
    Slot,
    /// Clearing the slot; the driver is ready.
    Clear,
}

/// A new device joining a group, from a typed code.
#[derive(Debug)]
pub struct Joining {
    /// The pairing's slot and when it stops; its secret comes from CPace.
    code: Pairing,
    /// The group, which the welcome names.
    group: Option<store::GroupId>,
    route: String,
    hello: Hello,
    device_key: DeviceKey,
    /// The write token this device made, and its hash.
    token: (Key, String),
    /// The CPace exchange, until the group device's message is read.
    pake: Option<Box<dyn Pake>>,
    /// What this device writes to the slot, sealed once and written the same every time: its
    /// CPace message and the hello.
    sent: Option<Vec<u8>>,
    waiting: Waiting,
    /// The store answered since the code was typed.
    reached: bool,
    joined: Option<Driver>,
}

impl Joining {
    /// Starts joining at `now` (Unix milliseconds) from the 8 digits a group device shows, as
    /// the user typed them, through the sync store at `route`, as device `device` named `name`
    /// on `platform`. Refuses text that isn't 8 digits, and a platform without CPace.
    pub fn typed(
        crypto: &dyn Crypto,
        text: &str,
        route: &str,
        device: &str,
        name: &str,
        platform: &str,
        now: u64,
    ) -> Result<Self, PairError> {
        let code = TypedCode::parse(text)?;
        let pake = code.pake(crypto, false).ok_or(PairError::NotACode)?;
        let device_key = DeviceKey::generate(crypto);
        let (token, token_hash) = driver::new_device_token(crypto);
        let hello = Hello {
            device: device.to_string(),
            name: name.to_string(),
            platform: platform.to_string(),
            public_key: device_key.public,
            token: Some(token),
            reads: Some(READS_FILE_VERSION),
        };
        // Its group comes in the welcome, and its secret from CPace once the group device's
        // message is read.
        let code = Pairing {
            secret: [0; 32],
            slot: code.slot(crypto),
            expires: now / 1000 + CODE_SECONDS,
        };
        Ok(Joining {
            code,
            group: None,
            route: route.to_string(),
            hello,
            device_key,
            token: (token, token_hash),
            pake: Some(pake),
            sent: None,
            waiting: Waiting::Nothing,
            reached: false,
            joined: None,
        })
    }

    /// The sync store's address the group uses: where the requests go. The store the code was
    /// typed for, until the welcome names the group's.
    pub fn route(&self) -> &str {
        &self.route
    }

    /// The next step, given the answer to the last request (`None` after a [`JoinStep::Wait`],
    /// or when no answer came) at `now` (Unix milliseconds).
    pub fn next(&mut self, crypto: &dyn Crypto, answer: Option<Response>, now: u64) -> JoinStep {
        let waiting = std::mem::replace(&mut self.waiting, Waiting::Nothing);
        if waiting == Waiting::Clear {
            // Whatever the answer: the slot goes by itself after 10 minutes.
            return match self.joined.take() {
                Some(driver) => JoinStep::Joined(Box::new(driver)),
                None => JoinStep::Failed(JoinFailure::Refused),
            };
        }
        if now / 1000 >= self.code.expires {
            return JoinStep::Failed(if self.reached {
                JoinFailure::Expired
            } else {
                JoinFailure::Unreachable
            });
        }
        match (waiting, answer) {
            (Waiting::Nothing, _) => self.write(crypto),
            (Waiting::Look, _) => self.send(Waiting::Looking, store::get_slot(&self.code.slot)),
            (Waiting::Due, _) => self.send(Waiting::Slot, store::get_slot(&self.code.slot)),
            (waiting, None) => self.retry(waiting),
            (waiting, Some(answer)) => self.answered(crypto, waiting, &answer, now),
        }
    }

    fn send(&mut self, waiting: Waiting, request: Request) -> JoinStep {
        self.waiting = waiting;
        JoinStep::Send(request)
    }

    /// Writing to the slot: the group device's message is read first, then this device's
    /// answer written.
    fn write(&mut self, crypto: &dyn Crypto) -> JoinStep {
        let slot = self.code.slot;
        match &self.sent {
            Some(body) => {
                let put = store::put_slot(crypto, &slot, body.clone(), None);
                self.send(Waiting::Hello, put)
            }
            None => self.send(Waiting::Offer, store::get_slot(&slot)),
        }
    }

    /// No answer, or one from something in front of the store: ask again in a moment, from the
    /// step that failed. A write may have landed without its answer, and the group's device may
    /// have answered it since: the slot is read before it is written again.
    fn retry(&mut self, waiting: Waiting) -> JoinStep {
        self.waiting = match waiting {
            Waiting::Offer => Waiting::Nothing,
            Waiting::Hello | Waiting::Looking => Waiting::Look,
            _ => Waiting::Due,
        };
        JoinStep::Wait(POLL_MS)
    }

    fn answered(
        &mut self,
        crypto: &dyn Crypto,
        waiting: Waiting,
        answer: &Response,
        now: u64,
    ) -> JoinStep {
        if answer.status == 0 {
            return self.retry(waiting);
        }
        match waiting {
            Waiting::Offer => {
                let Ok(bytes) = store::read_bytes(answer) else {
                    return self.failed(answer, waiting);
                };
                self.reached = true;
                let Some(body) = self.answer_offer(crypto, &bytes) else {
                    return JoinStep::Failed(JoinFailure::WrongCode);
                };
                self.sent = Some(body.clone());
                let put = store::put_slot(crypto, &self.code.slot, body, None);
                self.send(Waiting::Hello, put)
            }
            Waiting::Hello => match store::read_done(answer) {
                Ok(()) => {
                    self.waiting = Waiting::Due;
                    JoinStep::Wait(POLL_MS)
                }
                Err(_) => self.failed(answer, waiting),
            },
            Waiting::Looking => match store::read_bytes(answer) {
                Ok(bytes) => {
                    self.reached = true;
                    if self.sent.as_ref() == Some(&bytes) {
                        // It got there: wait for the yes.
                        self.waiting = Waiting::Due;
                        JoinStep::Wait(POLL_MS)
                    } else if bytes == WRONG_MARK
                        || self
                            .code
                            .open_welcome(crypto, &self.device_key, &bytes)
                            .is_ok()
                    {
                        // It got there, and the group's device answered.
                        self.read_slot(crypto, &bytes, now)
                    } else {
                        self.write(crypto)
                    }
                }
                // It never got there.
                Err(StoreError::Refused {
                    code: Code::NoSlot, ..
                }) => self.write(crypto),
                Err(_) => self.failed(answer, waiting),
            },
            Waiting::Slot => {
                let Ok(bytes) = store::read_bytes(answer) else {
                    return self.failed(answer, waiting);
                };
                self.reached = true;
                self.read_slot(crypto, &bytes, now)
            }
            Waiting::Nothing | Waiting::Look | Waiting::Due | Waiting::Clear => {
                unreachable!("handled by next")
            }
        }
    }

    /// The slot holds the welcome, or word that the code was wrong; anything else is still this
    /// device's own message: the group's device hasn't said yes yet.
    fn read_slot(&mut self, crypto: &dyn Crypto, bytes: &[u8], now: u64) -> JoinStep {
        if bytes == WRONG_MARK {
            return JoinStep::Failed(JoinFailure::WrongCode);
        }
        match self.code.open_welcome(crypto, &self.device_key, bytes) {
            Ok(welcome) if welcome.route == OWN_STORAGE => JoinStep::Failed(JoinFailure::Refused),
            Ok(welcome) => {
                self.route = welcome.route.clone();
                self.group = Some(welcome.group);
                let Some(driver) = self.driver(welcome, now) else {
                    return JoinStep::Failed(JoinFailure::Refused);
                };
                self.joined = Some(driver);
                self.send(Waiting::Clear, store::delete_slot(&self.code.slot))
            }
            // Still the hello: the group's device hasn't said yes yet.
            Err(_) => {
                self.waiting = Waiting::Due;
                JoinStep::Wait(POLL_MS)
            }
        }
    }

    /// The answer to the slot: this device's CPace message and its hello, sealed with the key the
    /// exchange gave. `None` when the slot holds no group device's message.
    fn answer_offer(&mut self, crypto: &dyn Crypto, bytes: &[u8]) -> Option<Vec<u8>> {
        let (message, rest) = typed::read_pake_message(bytes)?;
        if !rest.is_empty() {
            // Another device's answer: someone typed this code first.
            return None;
        }
        let pake = self.pake.take()?;
        let own = typed::pake_message(pake.as_ref(), &[]);
        let key = pake.finish(message)?;
        self.code = typed::pairing(crypto, &key, self.code.slot, self.code.expires);
        let mut body = own;
        body.extend(self.code.seal_hello(crypto, &self.hello));
        Some(body)
    }

    /// The store's refusal ends joining, but for one that only time or a new challenge fixes;
    /// anything else means it can't be reached right now.
    fn failed(&mut self, answer: &Response, waiting: Waiting) -> JoinStep {
        match store::read_done(answer) {
            // No device shows this code.
            Err(StoreError::Refused {
                code: Code::NoSlot, ..
            }) if waiting == Waiting::Offer => JoinStep::Failed(JoinFailure::WrongCode),
            // The slot ran out, or the group's device cleared it, before the answer.
            Err(StoreError::Refused {
                code: Code::ChallengeRequired,
                ..
            }) if waiting == Waiting::Hello => JoinStep::Failed(JoinFailure::Expired),
            // The slot is gone: the group's device said no or cancelled, or it ran out.
            Err(StoreError::Refused {
                code: Code::NoSlot, ..
            }) if waiting == Waiting::Slot => JoinStep::Failed(JoinFailure::Expired),
            // Refused, so not written: write again, no need to look.
            Err(StoreError::Refused { code, .. })
                if waiting == Waiting::Hello
                    && (code.is_temporary() || code.needs_new_challenge()) =>
            {
                self.waiting = Waiting::Nothing;
                JoinStep::Wait(POLL_MS)
            }
            Err(StoreError::Refused { code, .. })
                if code.is_temporary() || code.needs_new_challenge() =>
            {
                self.retry(waiting)
            }
            Err(StoreError::Refused { .. }) => JoinStep::Failed(JoinFailure::Refused),
            _ => self.retry(waiting),
        }
    }

    /// The device of the group the welcome makes, with its own record to upload.
    fn driver(&self, welcome: Welcome, now: u64) -> Option<Driver> {
        let (token, token_hash) = self.token.clone();
        let (device, key) = (&self.hello.device, self.device_key.clone());
        let mut engine = Engine::welcomed(device, key, welcome.keys, welcome.by)?;
        engine.take_known_devices(&welcome.devices);
        engine.register(&self.hello.name, &self.hello.platform, &token_hash, now);
        let id = self.group?;
        let group = Group { id, token };
        Some(Driver::let_in(engine, group, welcome.incarnation))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::super::crypto::fake::FakeCrypto;
    use super::super::keys::EpochKeys;
    use super::super::pairing::{GroupKey, CODE_SECONDS};
    use super::super::store::{b64, Method};
    use super::super::typed::{self, TypedCode};
    use super::*;

    const NOW: u64 = 1_700_000_000_000;
    const CODE_MS: u64 = CODE_SECONDS * 1000;
    const STORE: &str = "https://sync.example/";
    const GROUP: store::GroupId = [4; 16];
    const DIGITS: &str = "12345678";

    fn answer(status: u16, body: Vec<u8>) -> Response {
        Response {
            status,
            headers: vec![],
            body,
        }
    }

    fn json_answer(status: u16, v: Value) -> Response {
        answer(status, v.to_string().into_bytes())
    }

    fn refusal(status: u16, code: &str) -> Response {
        json_answer(status, json!({ "error": code }))
    }

    fn sent(step: JoinStep) -> Request {
        match step {
            JoinStep::Send(r) => r,
            other => panic!("expected a request, got {other:?}"),
        }
    }

    fn waits(step: JoinStep) {
        assert!(matches!(step, JoinStep::Wait(POLL_MS)), "{step:?}");
    }

    fn failed(step: JoinStep) -> JoinFailure {
        match step {
            JoinStep::Failed(why) => why,
            other => panic!("expected a failure, got {other:?}"),
        }
    }

    fn joined(step: JoinStep) -> Box<Driver> {
        match step {
            JoinStep::Joined(driver) => driver,
            other => panic!("expected to join, got {other:?}"),
        }
    }

    fn welcome(c: &FakeCrypto, group: store::GroupId) -> Welcome {
        Welcome {
            group,
            route: STORE.into(),
            incarnation: Some("AAEC".into()),
            keys: vec![
                GroupKey::new(EpochKeys::derive(c, 1, [1; 32])),
                GroupKey::new(EpochKeys::derive(c, 2, [2; 32])),
            ],
            by: None,
            devices: vec![],
        }
    }

    /// A computer typing the code `digits`.
    fn typing(c: &FakeCrypto, digits: &str) -> Joining {
        Joining::typed(c, digits, STORE, "linux", "ThinkPad", "linux", NOW).unwrap()
    }

    /// What a group device showing `digits` writes to their slot.
    fn offer(c: &FakeCrypto, digits: &str) -> Vec<u8> {
        let code = TypedCode::parse(digits).unwrap();
        typed::pake_message(code.pake(c, true).unwrap().as_ref(), &[])
    }

    /// Up to `j`'s answer in the slot, for a group device showing `digits`, and the first read of
    /// the slot after it; answers that read.
    fn typed_in(c: &FakeCrypto, j: &mut Joining, digits: &str) -> Request {
        sent(j.next(c, None, NOW));
        sent(j.next(c, Some(answer(200, offer(c, digits))), NOW));
        waits(j.next(c, Some(json_answer(204, json!({}))), NOW));
        sent(j.next(c, None, NOW))
    }

    /// The group's welcome to `j`, sealed as the group's device seals it.
    fn sealed(c: &FakeCrypto, j: &Joining, welcome: &Welcome) -> Vec<u8> {
        j.code
            .seal_welcome(c, &j.hello.public_key, welcome)
            .unwrap()
    }

    #[test]
    fn typing_a_group_devices_code_joins_its_group() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, "1234 5678");
        assert_eq!(j.route(), STORE);
        let slot = TypedCode::parse(DIGITS).unwrap().slot(&c);
        let get = sent(j.next(&c, None, NOW));
        assert_eq!(
            (get.method, get.path.as_str()),
            (Method::Get, format!("v1/pairing/{}", b64(&slot)).as_str())
        );
        let put = sent(j.next(&c, Some(answer(200, offer(&c, DIGITS))), NOW));
        assert_eq!((put.method, &put.path), (Method::Put, &get.path));
        // The answer carries the hello, sealed with the key CPace gave.
        let (_, sealed_hello) = typed::read_pake_message(&put.body).unwrap();
        let hello = j.code.open_hello(&c, sealed_hello).unwrap();
        assert_eq!(
            (
                hello.device.as_str(),
                hello.name.as_str(),
                hello.platform.as_str()
            ),
            ("linux", "ThinkPad", "linux")
        );
        let token = hello
            .token
            .expect("its own token, for the group's device to let in");
        waits(j.next(&c, Some(json_answer(204, json!({}))), NOW));

        // The group's device hasn't answered: the slot still holds the answer.
        assert_eq!(sent(j.next(&c, None, NOW + 2_000)), get);
        waits(j.next(&c, Some(answer(200, put.body.clone())), NOW + 2_000));

        // It says yes.
        sent(j.next(&c, None, NOW + 4_000));
        let welcome = sealed(&c, &j, &welcome(&c, GROUP));
        let clear = sent(j.next(&c, Some(answer(200, welcome)), NOW + 4_000));
        assert_eq!((clear.method, clear.path), (Method::Delete, get.path));
        // Clearing the slot can fail: it goes by itself.
        let driver = joined(j.next(&c, Some(answer(0, vec![])), NOW + 4_000));
        assert_eq!(driver.group().id, GROUP);
        assert_eq!(driver.group().token, token);
        assert!(driver.exists());
        let engine = driver.engine();
        assert_eq!(engine.device(), "linux");
        assert_eq!(engine.device_key().public, hello.public_key);
        assert_eq!(engine.current_keys().epoch, 2);
        assert_eq!(engine.all_keys().len(), 2);
        let me = engine.devices(NOW + 4_000);
        assert_eq!(me.len(), 1);
        assert_eq!(
            (
                me[0].name.as_str(),
                me[0].platform.as_str(),
                me[0].this_device
            ),
            ("ThinkPad", "linux", true)
        );
        assert!(
            engine.has_pending(),
            "its device record goes up on the first check"
        );
    }

    #[test]
    fn a_store_out_of_reach_is_asked_again_until_the_code_stops_working() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, DIGITS);
        let get = sent(j.next(&c, None, NOW));
        // No answer, then a page from something in front of the store: ask again.
        waits(j.next(&c, None, NOW));
        assert_eq!(sent(j.next(&c, None, NOW)), get);
        waits(j.next(&c, Some(answer(502, b"<html>".to_vec())), NOW));
        assert_eq!(sent(j.next(&c, None, NOW)), get);
        assert_eq!(
            failed(j.next(&c, None, NOW + CODE_MS)),
            JoinFailure::Unreachable
        );
    }

    #[test]
    fn a_code_that_runs_out_while_waiting_has_expired() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, DIGITS);
        typed_in(&c, &mut j, DIGITS);
        // The store can't be reached now, but it was: the code ran out waiting for a yes.
        waits(j.next(&c, Some(answer(0, vec![])), NOW));
        assert_eq!(
            failed(j.next(&c, None, NOW + CODE_MS)),
            JoinFailure::Expired
        );
    }

    #[test]
    fn a_slot_that_is_gone_means_the_group_device_said_no() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, DIGITS);
        typed_in(&c, &mut j, DIGITS);
        assert_eq!(
            failed(j.next(&c, Some(refusal(404, "no_slot")), NOW)),
            JoinFailure::Expired
        );
    }

    #[test]
    fn a_refused_answer_ends_joining_but_limits_are_tried_again_unchanged() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, DIGITS);
        sent(j.next(&c, None, NOW));
        let put = sent(j.next(&c, Some(answer(200, offer(&c, DIGITS))), NOW));
        // A limit: refused, so not written; the same answer again, no need to look.
        waits(j.next(&c, Some(refusal(429, "rate_limited")), NOW));
        assert_eq!(sent(j.next(&c, None, NOW)), put);
        assert_eq!(
            failed(j.next(&c, Some(refusal(400, "bad_slot")), NOW)),
            JoinFailure::Refused
        );
        // A refused read of the slot ends it too.
        let mut j = typing(&c, DIGITS);
        typed_in(&c, &mut j, DIGITS);
        assert_eq!(
            failed(j.next(&c, Some(refusal(400, "bad_slot")), NOW)),
            JoinFailure::Refused
        );
    }

    #[test]
    fn the_slot_is_read_again_after_no_answer() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, DIGITS);
        let get = typed_in(&c, &mut j, DIGITS);
        waits(j.next(&c, None, NOW));
        assert_eq!(sent(j.next(&c, None, NOW)), get);
        waits(j.next(&c, Some(answer(503, b"<html>".to_vec())), NOW));
        assert_eq!(sent(j.next(&c, None, NOW)), get);
    }

    #[test]
    fn a_typed_code_nobody_shows_is_wrong_and_so_is_one_already_answered() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, "1234 5678");
        sent(j.next(&c, None, NOW));
        assert_eq!(
            failed(j.next(&c, Some(refusal(404, "no_slot")), NOW)),
            JoinFailure::WrongCode
        );
        // Another device typed it first: the slot holds its answer.
        let mut j = typing(&c, DIGITS);
        sent(j.next(&c, None, NOW));
        let mut answered = offer(&c, DIGITS);
        answered.extend(b"hello");
        assert_eq!(
            failed(j.next(&c, Some(answer(200, answered)), NOW)),
            JoinFailure::WrongCode
        );
        let mut j = typing(&c, DIGITS);
        sent(j.next(&c, None, NOW));
        assert_eq!(
            failed(j.next(&c, Some(answer(200, b"W".to_vec())), NOW)),
            JoinFailure::WrongCode
        );
        assert_eq!(
            Joining::typed(&c, "1234", STORE, "l", "L", "linux", NOW).unwrap_err(),
            PairError::NotACode
        );
    }

    #[test]
    fn the_group_device_saying_the_code_was_wrong_ends_joining() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, DIGITS);
        typed_in(&c, &mut j, DIGITS);
        assert_eq!(
            failed(j.next(&c, Some(answer(200, WRONG_MARK.to_vec())), NOW)),
            JoinFailure::WrongCode
        );
    }

    #[test]
    fn a_typed_code_learns_the_group_and_its_store_from_the_welcome() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, DIGITS);
        typed_in(&c, &mut j, DIGITS);
        let mut sent_welcome = welcome(&c, GROUP);
        sent_welcome.route = "https://store.example/".into();
        let welcome = sealed(&c, &j, &sent_welcome);
        let clear = sent(j.next(&c, Some(answer(200, welcome)), NOW));
        assert_eq!(clear.method, Method::Delete);
        assert_eq!(j.route(), "https://store.example/");
        let driver = joined(j.next(&c, Some(json_answer(204, json!({}))), NOW));
        assert_eq!(driver.group().id, GROUP);
        assert_eq!(driver.group().token, j.token.0);
        assert_eq!(driver.engine().device(), "linux");
        assert_eq!(driver.incarnation(), Some("AAEC".into()));
    }

    #[test]
    fn a_welcome_to_own_storage_is_refused() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, DIGITS);
        typed_in(&c, &mut j, DIGITS);
        let mut folder = welcome(&c, GROUP);
        folder.route = OWN_STORAGE.into();
        let welcome_to_folder = sealed(&c, &j, &folder);
        assert_eq!(
            failed(j.next(&c, Some(answer(200, welcome_to_folder)), NOW)),
            JoinFailure::Refused
        );
    }

    #[test]
    fn a_typed_answer_is_sent_again_unchanged_and_a_slot_gone_meanwhile_has_expired() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, DIGITS);
        // No answer to the first read: read again.
        let get = sent(j.next(&c, None, NOW));
        waits(j.next(&c, None, NOW));
        assert_eq!(sent(j.next(&c, None, NOW)), get);
        let offered = offer(&c, DIGITS);
        let put = sent(j.next(&c, Some(answer(200, offered.clone())), NOW));
        // No answer to the answer: a look at the slot, which still holds only the group
        // device's message, then the same answer again, not a new exchange.
        waits(j.next(&c, None, NOW));
        assert_eq!(sent(j.next(&c, None, NOW)), get);
        assert_eq!(sent(j.next(&c, Some(answer(200, offered)), NOW)), put);
        // The slot ran out in between: writing it would need a challenge.
        assert_eq!(
            failed(j.next(&c, Some(refusal(403, "challenge_required")), NOW)),
            JoinFailure::Expired
        );
        // A typed code works for 10 minutes from typing it.
        let mut j = typing(&c, DIGITS);
        sent(j.next(&c, None, NOW));
        waits(j.next(&c, Some(refusal(429, "rate_limited")), NOW));
        assert_eq!(
            failed(j.next(&c, None, NOW + CODE_MS)),
            JoinFailure::Unreachable
        );
    }

    #[test]
    fn a_typed_answer_whose_answer_was_lost_is_looked_for_first() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, DIGITS);
        let get = sent(j.next(&c, None, NOW));
        let put = sent(j.next(&c, Some(answer(200, offer(&c, DIGITS))), NOW));
        waits(j.next(&c, None, NOW));
        assert_eq!(sent(j.next(&c, None, NOW)), get);
        // It is there: wait for the welcome.
        waits(j.next(&c, Some(answer(200, put.body.clone())), NOW));
        assert_eq!(sent(j.next(&c, None, NOW)), get);
        // The group device found the code wrong.
        waits(j.next(&c, None, NOW));
        sent(j.next(&c, None, NOW));
        assert_eq!(
            failed(j.next(&c, Some(answer(200, WRONG_MARK.to_vec())), NOW)),
            JoinFailure::WrongCode
        );

        // The group device answered before the lost answer was noticed: an answer written again
        // would erase the welcome. The look finds it.
        let mut j = typing(&c, DIGITS);
        sent(j.next(&c, None, NOW));
        sent(j.next(&c, Some(answer(200, offer(&c, DIGITS))), NOW));
        waits(j.next(&c, None, NOW));
        sent(j.next(&c, None, NOW));
        let welcome = sealed(&c, &j, &welcome(&c, GROUP));
        let clear = sent(j.next(&c, Some(answer(200, welcome)), NOW));
        assert_eq!(clear.method, Method::Delete);
        joined(j.next(&c, Some(answer(204, vec![])), NOW));

        // The group device's look found the code wrong before the lost answer was noticed.
        let mut j = typing(&c, DIGITS);
        sent(j.next(&c, None, NOW));
        sent(j.next(&c, Some(answer(200, offer(&c, DIGITS))), NOW));
        waits(j.next(&c, None, NOW));
        sent(j.next(&c, None, NOW));
        assert_eq!(
            failed(j.next(&c, Some(answer(200, WRONG_MARK.to_vec())), NOW)),
            JoinFailure::WrongCode
        );
    }

    #[test]
    fn an_answer_that_never_arrived_is_written_again_the_same() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, DIGITS);
        sent(j.next(&c, None, NOW));
        let put = sent(j.next(&c, Some(answer(200, offer(&c, DIGITS))), NOW));
        waits(j.next(&c, Some(answer(502, b"<html>".to_vec())), NOW));
        let get = sent(j.next(&c, None, NOW));
        // No slot: the answer never got there. The very same bytes again.
        assert_eq!(sent(j.next(&c, Some(refusal(404, "no_slot")), NOW)), put);
        // The look itself can go unanswered, or be refused for a while: look again.
        waits(j.next(&c, None, NOW));
        assert_eq!(sent(j.next(&c, None, NOW)), get);
        waits(j.next(&c, None, NOW));
        assert_eq!(sent(j.next(&c, None, NOW)), get);
        waits(j.next(&c, Some(refusal(429, "rate_limited")), NOW));
        assert_eq!(sent(j.next(&c, None, NOW)), get);
    }
}

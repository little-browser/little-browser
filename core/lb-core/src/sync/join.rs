// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The new device's side of adding a device (docs/design.md §8.6), sans-IO, through Little
//! Browser's sync store. Either it scanned a group device's code ([`Invite::Join`]), or its user
//! typed the 8 digits a group device shows ([`Joining::typed`], [`super::typed`]: a computer has
//! no camera); it writes its [`Hello`] to the pairing slot and waits for the group's device to say
//! yes. Either way it then reads the
//! [`Welcome`](super::pairing::Welcome) and becomes a device of the group. Like the
//! [`Driver`], the shell sends the requests one at a time and hands back each answer:
//!
//! ```text
//! let mut joining = Joining::new(crypto, &link, &device_id, name, platform, now)?;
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
use super::keys::{DeviceKey, EpochKeys};
use super::pairing::{Hello, Invite, PairError, PairingCode, CODE_SECONDS, OWN_STORAGE};
use super::store::{self, Code, Group, Purpose, Request, Response, StoreError};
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
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Waiting {
    Nothing,
    Challenge,
    /// Reading a typed code's slot for the group device's CPace message.
    Offer,
    Hello,
    /// The slot's next read is due.
    Due,
    Slot,
    /// Clearing the slot; the driver is ready.
    Clear,
}

/// A new device joining a group, from a scanned or typed code.
#[derive(Debug)]
pub struct Joining {
    code: PairingCode,
    /// The group the scanned code is for; a typed code learns it from the welcome.
    group: Option<store::GroupId>,
    route: String,
    hello: Hello,
    device_key: DeviceKey,
    /// The write token this device made, and its hash.
    token: (Key, String),
    /// A typed code's CPace exchange, until the group device's message is read.
    pake: Option<Box<dyn Pake>>,
    /// A typed code's answer for the slot (its CPace message and the hello), once made.
    typed_answer: Option<Vec<u8>>,
    /// The code was typed.
    typed: bool,
    waiting: Waiting,
    /// The store answered since the code was scanned.
    reached: bool,
    joined: Option<Driver>,
}

impl Joining {
    /// Starts joining from a scanned code (the link, or the code alone) at `now` (Unix
    /// milliseconds), as device `device` named `name` on `platform`. Refuses a code this device
    /// can't join with: not a code, too old, or one for own storage (which pairs through its
    /// folder).
    pub fn new(
        crypto: &dyn Crypto,
        text: &str,
        device: &str,
        name: &str,
        platform: &str,
        now: u64,
    ) -> Result<Self, PairError> {
        let code = PairingCode::decode(text, now / 1000)?;
        let Invite::Join { group, route } = &code.invite;
        if route == OWN_STORAGE {
            return Err(PairError::NotACode);
        }
        let (group, route) = (Some(*group), route.clone());
        let device_key = DeviceKey::generate(crypto);
        let (token, token_hash) = driver::new_device_token(crypto);
        let hello = Hello {
            device: device.to_string(),
            name: name.to_string(),
            platform: platform.to_string(),
            public_key: device_key.public,
            token: Some(token),
        };
        Ok(Joining {
            code,
            group,
            route,
            hello,
            device_key,
            token: (token, token_hash),
            pake: None,
            typed_answer: None,
            typed: false,
            waiting: Waiting::Nothing,
            reached: false,
            joined: None,
        })
    }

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
        };
        // Its group comes in the welcome, and its secret from CPace once the group device's
        // message is read.
        let invite = Invite::Join {
            group: [0; 16],
            route: route.to_string(),
        };
        let code = PairingCode::typed(
            [0; 32],
            code.slot(crypto),
            invite,
            now / 1000 + CODE_SECONDS,
        );
        Ok(Joining {
            code,
            group: None,
            route: route.to_string(),
            hello,
            device_key,
            token: (token, token_hash),
            pake: Some(pake),
            typed_answer: None,
            typed: true,
            waiting: Waiting::Nothing,
            reached: false,
            joined: None,
        })
    }

    /// The sync store's address the group uses: where the requests go. Joining from a typed
    /// code, the store it was typed for until the welcome names the group's.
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
            // A typed code: the group device's message first, then this device's answer.
            (Waiting::Nothing, _) if self.typed => match &self.typed_answer {
                None => self.send(Waiting::Offer, store::get_slot(&self.code.slot(crypto))),
                Some(body) => {
                    let put = store::put_slot(crypto, &self.code.slot(crypto), body.clone(), None);
                    self.send(Waiting::Hello, put)
                }
            },
            (Waiting::Nothing, _) => {
                self.send(Waiting::Challenge, store::challenge(Purpose::Pairing))
            }
            (Waiting::Due, _) => self.send(Waiting::Slot, store::get_slot(&self.code.slot(crypto))),
            (waiting, None) => self.retry(waiting),
            (waiting, Some(answer)) => self.answered(crypto, waiting, &answer, now),
        }
    }

    fn send(&mut self, waiting: Waiting, request: Request) -> JoinStep {
        self.waiting = waiting;
        JoinStep::Send(request)
    }

    /// No answer, or one from something in front of the store: ask again in a moment, from the
    /// step that failed.
    fn retry(&mut self, waiting: Waiting) -> JoinStep {
        self.waiting = match waiting {
            Waiting::Challenge | Waiting::Offer | Waiting::Hello => Waiting::Nothing,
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
            Waiting::Challenge => {
                let solved = store::read_challenge(answer)
                    .ok()
                    .and_then(|c| store::solve(crypto, &c).map(|nonce| (c.challenge, nonce)));
                let Some((challenge, nonce)) = solved else {
                    return self.failed(answer, waiting);
                };
                self.reached = true;
                let hello = self.code.seal_hello(crypto, &self.hello);
                let put = store::put_slot(
                    crypto,
                    &self.code.slot(crypto),
                    hello,
                    Some((&challenge, nonce)),
                );
                self.send(Waiting::Hello, put)
            }
            Waiting::Offer => {
                let Ok(bytes) = store::read_bytes(answer) else {
                    return self.failed(answer, waiting);
                };
                self.reached = true;
                let Some(body) = self.answer_offer(crypto, &bytes) else {
                    return JoinStep::Failed(JoinFailure::WrongCode);
                };
                self.typed_answer = Some(body.clone());
                let put = store::put_slot(crypto, &self.code.slot(crypto), body, None);
                self.send(Waiting::Hello, put)
            }
            Waiting::Hello => match store::read_done(answer) {
                Ok(()) => {
                    self.waiting = Waiting::Due;
                    JoinStep::Wait(POLL_MS)
                }
                Err(_) => self.failed(answer, waiting),
            },
            Waiting::Slot => {
                let Ok(bytes) = store::read_bytes(answer) else {
                    return self.failed(answer, waiting);
                };
                self.reached = true;
                if self.typed && bytes == WRONG_MARK {
                    return JoinStep::Failed(JoinFailure::WrongCode);
                }
                match self.code.open_welcome(crypto, &self.device_key, &bytes) {
                    Ok(welcome) if self.group.is_none_or(|g| g == welcome.group) => {
                        if self.group.is_none() {
                            if welcome.route == OWN_STORAGE {
                                return JoinStep::Failed(JoinFailure::Refused);
                            }
                            self.route = welcome.route.clone();
                        }
                        self.group = Some(welcome.group);
                        let driver = self.driver(welcome.keys, now);
                        let Some(driver) = driver else {
                            return JoinStep::Failed(JoinFailure::Refused);
                        };
                        self.joined = Some(driver);
                        self.send(Waiting::Clear, store::delete_slot(&self.code.slot(crypto)))
                    }
                    Ok(_) => JoinStep::Failed(JoinFailure::Refused),
                    // Still the hello: the group's device hasn't said yes yet.
                    Err(_) => {
                        self.waiting = Waiting::Due;
                        JoinStep::Wait(POLL_MS)
                    }
                }
            }
            Waiting::Nothing | Waiting::Due | Waiting::Clear => unreachable!("handled by next"),
        }
    }

    /// The answer to a typed code's slot: this device's CPace message and its hello, sealed with
    /// the key the exchange gave. `None` when the slot holds no group device's message.
    fn answer_offer(&mut self, crypto: &dyn Crypto, bytes: &[u8]) -> Option<Vec<u8>> {
        let (message, rest) = typed::read_pake_message(bytes)?;
        if !rest.is_empty() {
            // Another device's answer: someone typed this code first.
            return None;
        }
        let pake = self.pake.take()?;
        let own = typed::pake_message(pake.as_ref(), &[]);
        let key = pake.finish(message)?;
        self.code = typed::pairing_code(
            crypto,
            &key,
            self.code.slot(crypto),
            self.code.invite.clone(),
            self.code.expires,
        );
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
            // The typed code's slot ran out, or the group's device cleared it, before the answer.
            Err(StoreError::Refused {
                code: Code::ChallengeRequired,
                ..
            }) if waiting == Waiting::Hello && self.typed => JoinStep::Failed(JoinFailure::Expired),
            // The slot is gone: the group's device said no or cancelled, or it ran out.
            Err(StoreError::Refused {
                code: Code::NoSlot, ..
            }) if waiting == Waiting::Slot => JoinStep::Failed(JoinFailure::Expired),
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
    fn driver(&self, keys: Vec<EpochKeys>, now: u64) -> Option<Driver> {
        let (token, token_hash) = self.token.clone();
        let mut engine = Engine::joined(&self.hello.device, self.device_key.clone(), keys)?;
        engine.register(&self.hello.name, &self.hello.platform, &token_hash, now);
        Some(Driver::new(
            engine,
            Group {
                id: self.group?,
                token,
            },
            true,
        ))
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::super::crypto::fake::FakeCrypto;
    use super::super::pairing::{Welcome, CODE_SECONDS};
    use super::super::store::{b64, Method};
    use super::super::typed::{self, TypedCode};
    use super::*;

    const NOW: u64 = 1_700_000_000_000;
    const CODE_MS: u64 = CODE_SECONDS * 1000;
    const STORE: &str = "https://sync.example/";
    const GROUP: store::GroupId = [4; 16];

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

    fn challenge() -> Response {
        json_answer(
            200,
            json!({"challenge": b64(&[7; 43]), "difficulty": 2, "expires": 1}),
        )
    }

    /// A code a group device shows, now.
    fn shown(c: &FakeCrypto) -> PairingCode {
        PairingCode::new(
            c,
            Invite::Join {
                group: GROUP,
                route: STORE.into(),
            },
            NOW / 1000,
        )
    }

    fn joining(c: &FakeCrypto, code: &PairingCode) -> Joining {
        Joining::new(c, &code.link(), "phone", "Pixel 9", "android", NOW + 1_000).unwrap()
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

    /// Up to the hello in the slot; answers the hello the group's device reads there.
    fn say_hello(c: &FakeCrypto, j: &mut Joining, code: &PairingCode) -> Hello {
        let r = sent(j.next(c, None, NOW));
        assert_eq!(
            (r.method, r.path.as_str()),
            (Method::Get, "v1/challenge?for=pairing")
        );
        let put = sent(j.next(c, Some(challenge()), NOW));
        assert_eq!(put.method, Method::Put);
        assert_eq!(put.path, format!("v1/pairing/{}", b64(&code.slot(c))));
        assert!(put.headers.iter().any(|(n, _)| n == "x-sync-challenge"));
        let hello = code.open_hello(c, &put.body).unwrap();
        waits(j.next(c, Some(json_answer(201, json!({}))), NOW));
        hello
    }

    fn welcome(c: &FakeCrypto, group: store::GroupId) -> Welcome {
        Welcome {
            group,
            route: STORE.into(),
            keys: vec![
                EpochKeys::derive(c, 1, [1; 32]),
                EpochKeys::derive(c, 2, [2; 32]),
            ],
        }
    }

    #[test]
    fn scanning_a_group_devices_code_joins_its_group() {
        let c = FakeCrypto::default();
        let code = shown(&c);
        let mut j = joining(&c, &code);
        assert_eq!(j.route(), STORE);
        let hello = say_hello(&c, &mut j, &code);
        assert_eq!(
            (
                hello.device.as_str(),
                hello.name.as_str(),
                hello.platform.as_str()
            ),
            ("phone", "Pixel 9", "android")
        );
        let token = hello
            .token
            .expect("its own token, for the group's device to let in");

        // The group's device hasn't answered: the slot still holds the hello.
        let get = sent(j.next(&c, None, NOW + 2_000));
        assert_eq!(get.method, Method::Get);
        assert_eq!(get.path, format!("v1/pairing/{}", b64(&code.slot(&c))));
        let own = code.seal_hello(&c, &hello);
        waits(j.next(&c, Some(answer(200, own)), NOW + 2_000));

        // It says yes.
        sent(j.next(&c, None, NOW + 4_000));
        let sealed = code
            .seal_welcome(&c, &hello.public_key, &welcome(&c, GROUP))
            .unwrap();
        let clear = sent(j.next(&c, Some(answer(200, sealed)), NOW + 4_000));
        assert_eq!((clear.method, clear.path), (Method::Delete, get.path));
        // Clearing the slot can fail: it goes by itself.
        let driver = joined(j.next(&c, Some(answer(0, vec![])), NOW + 4_000));
        assert_eq!(driver.group().id, GROUP);
        assert_eq!(driver.group().token, token);
        assert!(driver.exists());
        let engine = driver.engine();
        assert_eq!(engine.device(), "phone");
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
            ("Pixel 9", "android", true)
        );
        assert!(
            engine.has_pending(),
            "its device record goes up on the first check"
        );
    }

    #[test]
    fn only_a_group_devices_code_for_a_sync_store_joins() {
        let c = FakeCrypto::default();
        let join = |text: &str, now| Joining::new(&c, text, "phone", "Pixel", "android", now);
        assert_eq!(
            join("https://example.com/", NOW).unwrap_err(),
            PairError::NotACode
        );
        let code = shown(&c);
        // The bare code works too.
        assert!(join(&code.encode(), NOW).is_ok());
        assert_eq!(
            join(&code.link(), NOW + CODE_MS).unwrap_err(),
            PairError::Expired
        );
        let folder = PairingCode::new(
            &c,
            Invite::Join {
                group: GROUP,
                route: OWN_STORAGE.into(),
            },
            NOW / 1000,
        );
        assert_eq!(join(&folder.link(), NOW).unwrap_err(), PairError::NotACode);
    }

    #[test]
    fn a_store_out_of_reach_is_asked_again_until_the_code_stops_working() {
        let c = FakeCrypto::default();
        let code = shown(&c);
        let mut j = joining(&c, &code);
        sent(j.next(&c, None, NOW));
        // No answer, then a page from something in front of the store: ask again.
        waits(j.next(&c, None, NOW));
        sent(j.next(&c, None, NOW));
        waits(j.next(&c, Some(answer(502, b"<html>".to_vec())), NOW));
        let r = sent(j.next(&c, None, NOW));
        assert_eq!(r.path, "v1/challenge?for=pairing");
        assert_eq!(
            failed(j.next(&c, None, NOW + CODE_MS)),
            JoinFailure::Unreachable
        );
    }

    #[test]
    fn a_code_that_runs_out_while_waiting_has_expired() {
        let c = FakeCrypto::default();
        let code = shown(&c);
        let mut j = joining(&c, &code);
        say_hello(&c, &mut j, &code);
        sent(j.next(&c, None, NOW));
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
        let code = shown(&c);
        let mut j = joining(&c, &code);
        say_hello(&c, &mut j, &code);
        sent(j.next(&c, None, NOW));
        assert_eq!(
            failed(j.next(&c, Some(refusal(404, "no_slot")), NOW)),
            JoinFailure::Expired
        );
    }

    #[test]
    fn a_refused_hello_ends_joining_but_limits_and_challenges_are_tried_again() {
        let c = FakeCrypto::default();
        let code = shown(&c);
        let mut j = joining(&c, &code);
        sent(j.next(&c, None, NOW));
        sent(j.next(&c, Some(challenge()), NOW));
        // A spent challenge or a limit: start over from a new challenge.
        waits(j.next(&c, Some(refusal(400, "challenge_spent")), NOW));
        assert_eq!(sent(j.next(&c, None, NOW)).path, "v1/challenge?for=pairing");
        waits(j.next(&c, Some(refusal(429, "rate_limited")), NOW));
        sent(j.next(&c, None, NOW));
        sent(j.next(&c, Some(challenge()), NOW));
        assert_eq!(
            failed(j.next(&c, Some(refusal(400, "bad_slot")), NOW)),
            JoinFailure::Refused
        );
    }

    #[test]
    fn a_challenge_that_cannot_be_read_is_asked_for_again() {
        let c = FakeCrypto::default();
        let code = shown(&c);
        let mut j = joining(&c, &code);
        sent(j.next(&c, None, NOW));
        waits(j.next(&c, Some(json_answer(200, json!({}))), NOW));
        assert_eq!(sent(j.next(&c, None, NOW)).path, "v1/challenge?for=pairing");
    }

    #[test]
    fn a_welcome_to_another_group_is_refused() {
        let c = FakeCrypto::default();
        let code = shown(&c);
        let mut j = joining(&c, &code);
        let hello = say_hello(&c, &mut j, &code);
        sent(j.next(&c, None, NOW));
        let sealed = code
            .seal_welcome(&c, &hello.public_key, &welcome(&c, [9; 16]))
            .unwrap();
        assert_eq!(
            failed(j.next(&c, Some(answer(200, sealed)), NOW)),
            JoinFailure::Refused
        );
    }

    #[test]
    fn the_slot_is_read_again_after_no_answer() {
        let c = FakeCrypto::default();
        let code = shown(&c);
        let mut j = joining(&c, &code);
        say_hello(&c, &mut j, &code);
        let get = sent(j.next(&c, None, NOW));
        waits(j.next(&c, None, NOW));
        assert_eq!(sent(j.next(&c, None, NOW)).path, get.path);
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

    #[test]
    fn a_typed_code_nobody_shows_is_wrong_and_so_is_one_already_answered() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, "1234 5678");
        let get = sent(j.next(&c, None, NOW));
        let slot = TypedCode::parse("12345678").unwrap().slot(&c);
        assert_eq!(
            (get.method, get.path),
            (Method::Get, format!("v1/pairing/{}", b64(&slot)))
        );
        assert_eq!(
            failed(j.next(&c, Some(refusal(404, "no_slot")), NOW)),
            JoinFailure::WrongCode
        );
        // Another device typed it first: the slot holds its answer.
        let mut j = typing(&c, "12345678");
        sent(j.next(&c, None, NOW));
        let mut answered = offer(&c, "12345678");
        answered.extend(b"hello");
        assert_eq!(
            failed(j.next(&c, Some(answer(200, answered)), NOW)),
            JoinFailure::WrongCode
        );
        let mut j = typing(&c, "12345678");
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

    /// Up to `j`'s answer in the slot, for a group device showing `digits`.
    fn typed_in(c: &FakeCrypto, j: &mut Joining, digits: &str) {
        sent(j.next(c, None, NOW));
        sent(j.next(c, Some(answer(200, offer(c, digits))), NOW));
        waits(j.next(c, Some(json_answer(204, json!({}))), NOW));
        sent(j.next(c, None, NOW));
    }

    #[test]
    fn a_typed_code_learns_the_group_and_its_store_from_the_welcome() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, "12345678");
        typed_in(&c, &mut j, "12345678");
        let mut sent_welcome = welcome(&c, GROUP);
        sent_welcome.route = "https://store.example/".into();
        let sealed = j
            .code
            .seal_welcome(&c, &j.hello.public_key, &sent_welcome)
            .unwrap();
        let clear = sent(j.next(&c, Some(answer(200, sealed)), NOW));
        assert_eq!(clear.method, Method::Delete);
        assert_eq!(j.route(), "https://store.example/");
        let driver = joined(j.next(&c, Some(json_answer(204, json!({}))), NOW));
        assert_eq!(driver.group().id, GROUP);
        assert_eq!(driver.group().token, j.token.0);
        assert_eq!(driver.engine().device(), "linux");
    }

    #[test]
    fn a_welcome_to_own_storage_is_refused() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, "12345678");
        typed_in(&c, &mut j, "12345678");
        let mut folder = welcome(&c, GROUP);
        folder.route = OWN_STORAGE.into();
        let sealed = j
            .code
            .seal_welcome(&c, &j.hello.public_key, &folder)
            .unwrap();
        assert_eq!(
            failed(j.next(&c, Some(answer(200, sealed)), NOW)),
            JoinFailure::Refused
        );
    }

    #[test]
    fn a_typed_answer_is_sent_again_unchanged_and_a_slot_gone_meanwhile_has_expired() {
        let c = FakeCrypto::default();
        let mut j = typing(&c, "12345678");
        // No answer to the first read: read again.
        let get = sent(j.next(&c, None, NOW));
        waits(j.next(&c, None, NOW));
        assert_eq!(sent(j.next(&c, None, NOW)), get);
        let put = sent(j.next(&c, Some(answer(200, offer(&c, "12345678"))), NOW));
        // No answer to the answer: the same one again, not a new exchange.
        waits(j.next(&c, None, NOW));
        assert_eq!(sent(j.next(&c, None, NOW)), put);
        // The slot ran out in between: writing it would need a challenge.
        assert_eq!(
            failed(j.next(&c, Some(refusal(403, "challenge_required")), NOW)),
            JoinFailure::Expired
        );
        // A typed code works for 10 minutes from typing it.
        let mut j = typing(&c, "12345678");
        sent(j.next(&c, None, NOW));
        waits(j.next(&c, Some(refusal(429, "rate_limited")), NOW));
        assert_eq!(
            failed(j.next(&c, None, NOW + CODE_MS)),
            JoinFailure::Unreachable
        );
    }
}

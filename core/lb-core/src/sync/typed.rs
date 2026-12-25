// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Pairing by a typed code (docs/design.md §8.6), sans-IO, through Little Browser's sync store:
//! the only way devices pair. A device of the group shows 8 digits ([`Offering`]);
//! the new device's user types them ([`super::join::Joining::typed`]).
//!
//! The first 3 digits pick the pairing slot; all 8 are the password of CPace
//! ([`Crypto::pake`]), a password-authenticated key exchange. The group's device writes its
//! CPace message to the slot; the new device reads it, answers with its own and its
//! [`Hello`](super::pairing::Hello), sealed with the key they now share. A wrong code gives the
//! two devices different keys: the hello can't be opened, the group's device says so in the slot
//! and stops, so each code allows one guess. With the key the pairing goes on
//! ([`super::pairing`]): "Add ‹device›?", then the welcome.
//!
//! Someone watching the store sees the slot and the messages, but can't get the key or test a
//! guess of the code against them: only taking part in an exchange tests one, and that ends it.
//! A slot already in use is never taken: the group's device picks other digits.
//!
//! ```text
//! let mut offering = Offering::new(crypto, &route, now)?;
//! let mut answer = None;
//! loop {
//!     match offering.next(crypto, &mut driver, answer.take(), now) {
//!         OfferStep::Send(request) => answer = Some(send(request)),
//!         OfferStep::Wait(ms) => sleep(ms),          // then next(crypto, driver, None, now)
//!         OfferStep::Show(digits) => show(digits),   // then wait POLL_MS and call next
//!         OfferStep::Ask => if ask(offering.name()) { offering.approve() } else { break },
//!         OfferStep::Admitted => break,              // save the driver; the new device is in
//!         OfferStep::Failed(why) => break,
//!     }
//! }
//! ```

use super::crypto::{Crypto, Key, Pake};
use super::driver::Driver;
use super::engine::{clean_device_name, clean_device_platform};
use super::join::{JoinFailure, POLL_MS};
use super::pairing::{AdmitStep, Hello, LettingIn, PairError, Pairing, CODE_SECONDS};
use super::store::{self, Code, Purpose, Request, Response, StoreError};

/// How many digits a typed code has.
pub const DIGITS: usize = 8;
/// How many of them pick the slot.
const SLOT_DIGITS: usize = 3;
/// How many codes the group's device tries before it gives up finding a free slot.
const TRIES: u32 = 10;

const SLOT_LABEL: &[u8] = b"little-browser typed code slot ";
const SECRET_INFO: &[u8] = b"little-browser typed code secret";
/// What a CPace message in the slot starts with; the hello and the welcome have their own.
const PAKE_MARK: u8 = b'K';
/// What the group's device leaves in the slot when the code was wrong.
pub(super) const WRONG_MARK: &[u8] = b"X";

/// 8 digits, the code one computer shows and the other's user types.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TypedCode {
    digits: String,
}

impl TypedCode {
    /// A new code, each of its 10^8 values as likely.
    pub fn random(crypto: &dyn Crypto) -> Self {
        // The largest multiple of 10^8 below 2^32: the values above it would favour some codes.
        const LIMIT: u32 = 42 * 100_000_000;
        loop {
            let mut bytes = [0; 4];
            crypto.random(&mut bytes);
            let n = u32::from_le_bytes(bytes);
            if n < LIMIT {
                return TypedCode {
                    digits: format!("{:08}", n % 100_000_000),
                };
            }
        }
    }

    /// Reads what the user typed: 8 digits, spaces and dashes between them allowed.
    pub fn parse(text: &str) -> Result<Self, PairError> {
        let digits: String = text
            .chars()
            .filter(|c| !c.is_whitespace() && *c != '-')
            .collect();
        if digits.len() != DIGITS || !digits.bytes().all(|b| b.is_ascii_digit()) {
            return Err(PairError::NotACode);
        }
        Ok(TypedCode { digits })
    }

    /// How it shows: "1234 5678".
    pub fn shown(&self) -> String {
        format!("{} {}", &self.digits[..4], &self.digits[4..])
    }

    /// The pairing slot its first digits pick.
    pub fn slot(&self, crypto: &dyn Crypto) -> Key {
        let mut label = SLOT_LABEL.to_vec();
        label.extend(&self.digits.as_bytes()[..SLOT_DIGITS]);
        crypto.sha256(&label)
    }

    /// This side's CPace exchange: the group's device starts it. `None` without CPace.
    pub(super) fn pake(&self, crypto: &dyn Crypto, initiator: bool) -> Option<Box<dyn Pake>> {
        crypto.pake(initiator, self.digits.as_bytes(), &self.slot(crypto))
    }
}

/// A CPace message for the slot, and after it what else goes there (the hello).
pub(super) fn pake_message(pake: &dyn Pake, rest: &[u8]) -> Vec<u8> {
    let message = pake.message();
    let mut out = vec![
        PAKE_MARK,
        u8::try_from(message.len()).expect("a short message"),
    ];
    out.extend(message);
    out.extend(rest);
    out
}

/// The CPace message in the slot, and what follows it.
pub(super) fn read_pake_message(bytes: &[u8]) -> Option<(&[u8], &[u8])> {
    let (&mark, rest) = bytes.split_first()?;
    let (&len, rest) = rest.split_first()?;
    (mark == PAKE_MARK && rest.len() >= usize::from(len)).then(|| rest.split_at(usize::from(len)))
}

/// The pairing both devices make from the key CPace gave them.
pub(super) fn pairing(crypto: &dyn Crypto, key: &[u8], slot: Key, expires: u64) -> Pairing {
    let mut secret = [0; 32];
    crypto.hkdf_sha256(key, &[], SECRET_INFO, &mut secret);
    Pairing {
        secret,
        slot,
        expires,
    }
}

/// What the shell does next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum OfferStep {
    /// Send this request and pass the answer to the next [`Offering::next`] (`None` when there
    /// was none).
    Send(Request),
    /// Call [`Offering::next`] again, with no answer, after this many milliseconds.
    Wait(u64),
    /// Show this code ("1234 5678"; a new one replaces the last), then call [`Offering::next`]
    /// again after [`POLL_MS`].
    Show(String),
    /// A device typed the code: ask "Add ‹[`Offering::name`]›?". On yes,
    /// [`Offering::approve`] and call [`Offering::next`] again; on no, stop
    /// ([`Offering::cancel`]).
    Ask,
    /// The new device is in: it reads the welcome within its next 2 seconds.
    Admitted,
    /// Over without letting it in.
    Failed(JoinFailure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Waiting {
    /// New digits and a look at their slot are next.
    Nothing,
    /// Is the slot free?
    Free,
    Challenge,
    /// Writing this device's CPace message to the slot.
    Offer,
    /// The slot's next read is due.
    Due,
    Slot,
    /// "Add ‹device›?" is asked.
    Asking,
    /// Approved: letting the new device in ([`LettingIn`]).
    Letting,
    /// Telling the new device the code was wrong, then failing.
    Wrong,
}

/// A device of a group showing a typed code, and letting in the device that types it.
#[derive(Debug)]
pub struct Offering {
    route: String,
    code: TypedCode,
    pake: Option<Box<dyn Pake>>,
    /// What this device wrote to the slot.
    offer: Vec<u8>,
    /// The pairing, once the new device answered and its hello opened.
    pairing: Option<(Pairing, Hello)>,
    waiting: Waiting,
    expires: u64,
    tries: u32,
    /// The slot is this device's: it was created, so it's this device's to clear.
    slot_made: bool,
    /// The store answered since the code was shown.
    reached: bool,
    /// Letting the new device in, once approved.
    letting: Option<LettingIn>,
}

impl Offering {
    /// Starts showing a typed code at `now` (Unix milliseconds), for a device of a group on the
    /// sync store at `route`. `None` where the platform has no CPace.
    pub fn new(crypto: &dyn Crypto, route: &str, now: u64) -> Option<Self> {
        let code = TypedCode::random(crypto);
        let pake = code.pake(crypto, true)?;
        Some(Offering {
            route: route.to_string(),
            offer: pake_message(pake.as_ref(), &[]),
            code,
            pake: Some(pake),
            pairing: None,
            waiting: Waiting::Nothing,
            expires: now / 1000 + CODE_SECONDS,
            tries: 0,
            slot_made: false,
            reached: false,
            letting: None,
        })
    }

    /// The new device's name, as it calls itself, once it typed the code: cleaned as it will be
    /// kept, since it is shown in "Add ‹device›?".
    pub fn name(&self) -> String {
        self.pairing
            .as_ref()
            .and_then(|(_, h)| clean_device_name(&h.name))
            .unwrap_or_default()
    }

    /// The new device's platform, once it typed the code, cleaned as it will be kept.
    pub fn platform(&self) -> &str {
        self.pairing
            .as_ref()
            .map_or("", |(_, h)| clean_device_platform(&h.platform))
    }

    /// The user said yes to "Add ‹device›?".
    pub fn approve(&mut self) {
        if self.waiting == Waiting::Asking {
            if let Some((code, hello)) = &self.pairing {
                self.letting = Some(LettingIn::new(
                    code.clone(),
                    hello.clone(),
                    self.route.clone(),
                ));
                self.waiting = Waiting::Letting;
            }
        }
    }

    /// Stopping: clears the slot this device made, so its digits are free again. The shell
    /// sends it and drops this, whatever the answer. A token this device sent stays: the new
    /// device has it and joins anyway, so once the welcome was sent, it is counted in.
    pub fn cancel(&self, crypto: &dyn Crypto, driver: &mut Driver, now: u64) -> Option<Request> {
        driver.engine_mut().stop_letting_in(now);
        self.slot_made
            .then(|| store::delete_slot(&self.code.slot(crypto)))
    }

    /// The next step, given the answer to the last request (`None` after a wait or a shown
    /// code, or when no answer came) at `now` (Unix milliseconds). `driver` is this device's, of
    /// the group.
    pub fn next(
        &mut self,
        crypto: &dyn Crypto,
        driver: &mut Driver,
        answer: Option<Response>,
        now: u64,
    ) -> OfferStep {
        let waiting = std::mem::replace(&mut self.waiting, Waiting::Nothing);
        match waiting {
            Waiting::Wrong => return OfferStep::Failed(JoinFailure::WrongCode),
            Waiting::Letting => return self.let_in(crypto, driver, answer, now),
            _ => {}
        }
        if now / 1000 >= self.expires {
            return OfferStep::Failed(if self.reached {
                JoinFailure::Expired
            } else {
                JoinFailure::Unreachable
            });
        }
        match (waiting, answer) {
            (Waiting::Nothing, _) => self.new_code(crypto),
            (Waiting::Due, _) => self.send(Waiting::Slot, store::get_slot(&self.code.slot(crypto))),
            (Waiting::Asking, _) => {
                // Still asking: nothing to do until the user answers.
                self.waiting = Waiting::Asking;
                OfferStep::Wait(POLL_MS)
            }
            (waiting, None) => self.retry(waiting),
            (waiting, Some(answer)) => self.answered(crypto, waiting, &answer),
        }
    }

    fn send(&mut self, waiting: Waiting, request: Request) -> OfferStep {
        self.waiting = waiting;
        OfferStep::Send(request)
    }

    /// New digits, unless this device has tried enough of them; then a look at their slot.
    fn new_code(&mut self, crypto: &dyn Crypto) -> OfferStep {
        if self.tries >= TRIES {
            return OfferStep::Failed(JoinFailure::Refused);
        }
        if self.tries > 0 {
            self.code = TypedCode::random(crypto);
            let Some(pake) = self.code.pake(crypto, true) else {
                return OfferStep::Failed(JoinFailure::Refused);
            };
            self.offer = pake_message(pake.as_ref(), &[]);
            self.pake = Some(pake);
        }
        self.tries += 1;
        self.send(Waiting::Free, store::get_slot(&self.code.slot(crypto)))
    }

    /// No answer, or one from something in front of the store: ask again in a moment, from the
    /// step that failed.
    fn retry(&mut self, waiting: Waiting) -> OfferStep {
        self.waiting = match waiting {
            // The same digits again: none of them were shown yet.
            Waiting::Free | Waiting::Challenge | Waiting::Offer => {
                self.tries -= 1;
                Waiting::Nothing
            }
            _ => Waiting::Due,
        };
        OfferStep::Wait(POLL_MS)
    }

    fn answered(&mut self, crypto: &dyn Crypto, waiting: Waiting, answer: &Response) -> OfferStep {
        if answer.status == 0 {
            return self.retry(waiting);
        }
        match waiting {
            Waiting::Free => match store::read_bytes(answer) {
                // In use by another pairing: other digits.
                Ok(_) => self.new_code(crypto),
                Err(StoreError::Refused {
                    code: Code::NoSlot, ..
                }) => self.send(Waiting::Challenge, store::challenge(Purpose::Pairing)),
                Err(e) => self.failed(waiting, e),
            },
            Waiting::Challenge => {
                let solved = store::read_challenge(answer)
                    .ok()
                    .and_then(|c| store::solve(crypto, &c).map(|nonce| (c.challenge, nonce)));
                let Some((challenge, nonce)) = solved else {
                    return match store::read_done(answer) {
                        Err(e @ StoreError::Refused { .. }) => self.failed(waiting, e),
                        _ => self.retry(waiting),
                    };
                };
                let put = store::put_slot(
                    crypto,
                    &self.code.slot(crypto),
                    self.offer.clone(),
                    Some((&challenge, nonce)),
                );
                self.send(Waiting::Offer, put)
            }
            Waiting::Offer => match store::read_done(answer) {
                Ok(()) => {
                    self.reached = true;
                    self.slot_made = true;
                    self.waiting = Waiting::Due;
                    OfferStep::Show(self.code.shown())
                }
                // Made by another pairing since this device looked: other digits.
                Err(StoreError::Refused {
                    code: Code::SlotTaken,
                    ..
                }) => self.new_code(crypto),
                Err(e) => self.failed(waiting, e),
            },
            Waiting::Slot => match store::read_bytes(answer) {
                Ok(bytes) => self.read_slot(crypto, &bytes),
                // The slot ran out, or someone cleared it.
                Err(StoreError::Refused {
                    code: Code::NoSlot, ..
                }) => OfferStep::Failed(JoinFailure::Expired),
                Err(e) => self.failed(waiting, e),
            },
            Waiting::Nothing
            | Waiting::Due
            | Waiting::Asking
            | Waiting::Letting
            | Waiting::Wrong => unreachable!("handled by next"),
        }
    }

    /// The slot holds this device's message (nobody typed the code yet), or the new device's
    /// answer.
    fn read_slot(&mut self, crypto: &dyn Crypto, bytes: &[u8]) -> OfferStep {
        if bytes == self.offer.as_slice() {
            self.waiting = Waiting::Due;
            return OfferStep::Wait(POLL_MS);
        }
        let slot = self.code.slot(crypto);
        let opened = read_pake_message(bytes)
            .filter(|(_, hello)| !hello.is_empty())
            .and_then(|(message, hello)| {
                let key = self.pake.take()?.finish(message)?;
                let code = pairing(crypto, &key, slot, self.expires);
                let hello = code.open_hello(crypto, hello).ok()?;
                Some((code, hello))
            });
        match opened {
            Some(pairing) if pairing.1.token.is_some() => {
                self.pairing = Some(pairing);
                self.waiting = Waiting::Asking;
                OfferStep::Ask
            }
            // A wrong code (or anything else): the new device learns it, and this code is spent.
            _ => self.send(
                Waiting::Wrong,
                store::put_slot(crypto, &slot, WRONG_MARK.to_vec(), None),
            ),
        }
    }

    /// Letting the new device in ([`LettingIn`]).
    fn let_in(
        &mut self,
        crypto: &dyn Crypto,
        driver: &mut Driver,
        answer: Option<Response>,
        now: u64,
    ) -> OfferStep {
        let Some(letting) = &mut self.letting else {
            return OfferStep::Failed(JoinFailure::Refused);
        };
        match letting.next(crypto, driver, answer, now) {
            AdmitStep::Send(r) => self.send(Waiting::Letting, r),
            AdmitStep::Wait(ms) => {
                self.waiting = Waiting::Letting;
                OfferStep::Wait(ms)
            }
            AdmitStep::Added => OfferStep::Admitted,
            AdmitStep::Failed(why) => OfferStep::Failed(why),
        }
    }

    /// The store's refusal ends it, but for one that only time or a new challenge fixes; anything
    /// else means it can't be reached right now.
    fn failed(&mut self, waiting: Waiting, e: StoreError) -> OfferStep {
        match e {
            // Asked to wait: each try costs a puzzle, so don't try before the store says, but
            // never longer than a code lasts.
            StoreError::Refused {
                code: Code::RateLimited,
                retry_after: Some(seconds),
                ..
            } => match self.retry(waiting) {
                OfferStep::Wait(ms) => {
                    OfferStep::Wait(seconds.saturating_mul(1000).clamp(ms, CODE_SECONDS * 1000))
                }
                step => step,
            },
            StoreError::Refused { code, .. }
                if code.is_temporary() || code.needs_new_challenge() =>
            {
                self.retry(waiting)
            }
            StoreError::Refused { .. } => OfferStep::Failed(JoinFailure::Refused),
            _ => self.retry(waiting),
        }
    }
}

#[cfg(test)]
mod tests {
    use serde_json::{json, Value};

    use super::super::crypto::fake::FakeCrypto;
    use super::super::engine::Engine;
    use super::super::join::{JoinStep, Joining};
    use super::super::keys::{DeviceKey, EpochKeys};
    use super::super::records::Kind;
    use super::super::store::{self, b64, Group, GroupId, Method};
    use super::*;

    const NOW: u64 = 1_700_000_000_000;
    const CODE_MS: u64 = CODE_SECONDS * 1000;
    const STORE: &str = "https://sync.example/";
    const GROUP: GroupId = [4; 16];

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

    fn done() -> Response {
        json_answer(200, json!({}))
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

    /// A Mac of a group, in its second epoch.
    fn mac(c: &FakeCrypto) -> Driver {
        let keys = vec![
            EpochKeys::derive(c, 1, [1; 32]),
            EpochKeys::derive(c, 2, [2; 32]),
        ];
        let mut engine = Engine::joined("mac", DeviceKey::generate(c), keys).unwrap();
        engine.register("MacBook", "macos", "hash", NOW);
        Driver::new(
            engine,
            Group {
                id: GROUP,
                token: [3; 32],
            },
            true,
        )
    }

    fn sent(step: OfferStep) -> Request {
        match step {
            OfferStep::Send(r) => r,
            other => panic!("expected a request, got {other:?}"),
        }
    }

    fn join_sent(step: JoinStep) -> Request {
        match step {
            JoinStep::Send(r) => r,
            other => panic!("expected a request, got {other:?}"),
        }
    }

    /// Up to the code on screen: its slot was free and is now made. Returns the code and what
    /// the slot holds.
    fn shown(c: &FakeCrypto, o: &mut Offering, d: &mut Driver) -> (String, Vec<u8>) {
        let free = sent(o.next(c, d, None, NOW));
        assert_eq!(free.method, Method::Get);
        assert!(free.path.starts_with("v1/pairing/"));
        let r = sent(o.next(c, d, Some(refusal(404, "no_slot")), NOW));
        assert_eq!(r.path, "v1/challenge?for=pairing");
        let put = sent(o.next(c, d, Some(challenge()), NOW));
        assert_eq!((put.method, &put.path), (Method::Put, &free.path));
        assert!(put.headers.iter().any(|(n, _)| n == "x-sync-challenge"));
        let OfferStep::Show(digits) = o.next(c, d, Some(json_answer(201, json!({}))), NOW) else {
            panic!("the code shows");
        };
        (digits, put.body)
    }

    fn typing(c: &FakeCrypto, digits: &str) -> Joining {
        Joining::typed(c, digits, STORE, "linux", "ThinkPad", "linux", NOW).unwrap()
    }

    /// The new device reads the slot and answers; returns its answer.
    fn typed_in(c: &FakeCrypto, j: &mut Joining, slot: &[u8]) -> Vec<u8> {
        let get = join_sent(j.next(c, None, NOW));
        assert_eq!(get.method, Method::Get);
        let put = join_sent(j.next(c, Some(answer(200, slot.to_vec())), NOW));
        assert_eq!((put.method, &put.path), (Method::Put, &get.path));
        assert!(!put.headers.iter().any(|(n, _)| n == "x-sync-challenge"));
        assert!(matches!(
            j.next(c, Some(json_answer(204, json!({}))), NOW),
            JoinStep::Wait(POLL_MS)
        ));
        put.body
    }

    /// The new device's answer to `offer` for the code `digits`, with `hello`.
    fn answer_with(c: &FakeCrypto, digits: &str, offer: &[u8], hello: &Hello) -> Vec<u8> {
        let code = TypedCode::parse(digits).unwrap();
        let pake = code.pake(c, false).unwrap();
        let (message, _) = read_pake_message(offer).unwrap();
        let mut body = pake_message(pake.as_ref(), &[]);
        let key = pake.finish(message).unwrap();
        let pairing = pairing(c, &key, code.slot(c), NOW / 1000 + CODE_SECONDS);
        body.extend(pairing.seal_hello(c, hello));
        body
    }

    #[test]
    fn codes_are_eight_digits_typed_with_or_without_spaces() {
        let c = FakeCrypto::default();
        let code = TypedCode::random(&c);
        let shown = code.shown();
        assert_eq!(shown.len(), 9);
        assert_eq!(&shown[4..5], " ");
        assert_eq!(TypedCode::parse(&shown), Ok(code.clone()));
        assert_eq!(
            TypedCode::parse("1234-5678"),
            TypedCode::parse(" 12345678\n")
        );
        // Copied from a code's copy button and pasted: a no-break space, or a line end, is fine.
        assert_eq!(
            TypedCode::parse("1234\u{a0}5678"),
            TypedCode::parse("12345678")
        );
        assert_eq!(
            TypedCode::parse("1234 5678\r\n"),
            TypedCode::parse("12345678")
        );
        for text in ["", "1234567", "123456789", "1234 567a", "１２３４５６７８"] {
            assert_eq!(TypedCode::parse(text), Err(PairError::NotACode), "{text}");
        }
        // The first three digits pick the slot.
        let a = TypedCode::parse("12345678").unwrap();
        assert_eq!(a.slot(&c), TypedCode::parse("12399999").unwrap().slot(&c));
        assert_ne!(a.slot(&c), TypedCode::parse("12445678").unwrap().slot(&c));
        // Every draw is 8 digits, leading zeros kept.
        for _ in 0..200 {
            let d = TypedCode::random(&c).digits;
            assert!(d.len() == DIGITS && d.bytes().all(|b| b.is_ascii_digit()));
        }
    }

    /// Whether `d`'s group has the new device's record.
    fn counted_in(d: &Driver) -> bool {
        let mut devices = d.engine().records().live();
        devices.any(|r| r.text("name") == Some("ThinkPad"))
    }

    #[test]
    fn a_computer_types_the_code_another_shows_and_joins_its_group() {
        let c = FakeCrypto::default();
        let mut d = mac(&c);
        // Another device of the group, into whose record a third wrote a key of its own.
        let pc = Hello {
            device: "pc".into(),
            name: "PC".into(),
            platform: "linux".into(),
            public_key: DeviceKey::generate(&c).public,
            token: Some([7; 32]),
            reads: None,
        };
        let engine = d.engine_mut();
        engine.admit(&c, &pc, NOW);
        let theirs = json!(b64(&[8; 32]));
        engine.edit("pc", Kind::Device, "public_key", theirs, NOW + 1);
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        let (digits, offer) = shown(&c, &mut o, &mut d);
        assert_eq!(o.name(), "");

        // Nobody typed it yet: the slot holds this device's own message.
        let get = sent(o.next(&c, &mut d, None, NOW));
        assert_eq!(get.method, Method::Get);
        assert_eq!(
            o.next(&c, &mut d, Some(answer(200, offer.clone())), NOW),
            OfferStep::Wait(POLL_MS)
        );

        let mut j = typing(&c, &digits);
        let typed = typed_in(&c, &mut j, &offer);
        sent(o.next(&c, &mut d, None, NOW));
        assert_eq!(
            o.next(&c, &mut d, Some(answer(200, typed.clone())), NOW),
            OfferStep::Ask
        );
        assert_eq!((o.name(), o.platform()), ("ThinkPad".into(), "linux"));

        // Asking: nothing happens until the user answers.
        assert_eq!(o.next(&c, &mut d, None, NOW), OfferStep::Wait(POLL_MS));
        o.approve();
        let token = sent(o.next(&c, &mut d, None, NOW));
        assert_eq!(token.method, Method::Post);
        let welcome = sent(o.next(&c, &mut d, Some(done()), NOW));
        assert_eq!((welcome.method, &welcome.path), (Method::Put, &get.path));
        assert_eq!(
            o.next(&c, &mut d, Some(json_answer(204, json!({}))), NOW),
            OfferStep::Admitted
        );
        assert!(counted_in(&d), "the new device is counted in");

        // Meanwhile the new device read its own answer, then the welcome.
        join_sent(j.next(&c, None, NOW));
        assert!(matches!(
            j.next(&c, Some(answer(200, typed)), NOW),
            JoinStep::Wait(POLL_MS)
        ));
        join_sent(j.next(&c, None, NOW));
        let clear = join_sent(j.next(&c, Some(answer(200, welcome.body)), NOW));
        assert_eq!((clear.method, clear.path), (Method::Delete, get.path));
        let JoinStep::Joined(driver) = j.next(&c, Some(json_answer(204, json!({}))), NOW) else {
            panic!("joined");
        };
        assert_eq!(driver.group().id, GROUP);
        assert_eq!(j.route(), STORE);
        assert_eq!(driver.engine().all_keys().len(), 2);
        // The welcome says who let it in: an epoch's key it was left out of comes from there. And
        // which keys the group's devices have, whatever their records say.
        let saved: Value = serde_json::from_str(&driver.engine().save()).unwrap();
        let mac = b64(&d.engine().device_key().public);
        assert_eq!(saved["admitter"], json!(mac));
        let known = json!({"mac": mac, "pc": b64(&pc.public_key)});
        assert_eq!(saved["device_keys"], known);
        let token = store::token_hash(&c, &[7; 32]);
        assert_eq!(saved["device_tokens"], json!({ "pc": token }));
    }

    #[test]
    fn a_wrong_code_is_one_guess_and_both_sides_learn_it() {
        let c = FakeCrypto::default();
        let mut d = mac(&c);
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        let (digits, offer) = shown(&c, &mut o, &mut d);
        // Same slot, another password.
        let last = if digits.ends_with('0') { '1' } else { '0' };
        let wrong = format!("{}{last}", &digits[..digits.len() - 1]);
        let mut j = typing(&c, &wrong);
        let typed = typed_in(&c, &mut j, &offer);
        sent(o.next(&c, &mut d, None, NOW));
        let told = sent(o.next(&c, &mut d, Some(answer(200, typed)), NOW));
        assert_eq!(
            (told.method, told.body.as_slice()),
            (Method::Put, WRONG_MARK)
        );
        assert_eq!(
            o.next(&c, &mut d, Some(answer(0, vec![])), NOW),
            OfferStep::Failed(JoinFailure::WrongCode)
        );
        join_sent(j.next(&c, None, NOW));
        assert!(matches!(
            j.next(&c, Some(answer(200, WRONG_MARK.to_vec())), NOW),
            JoinStep::Failed(JoinFailure::WrongCode)
        ));
    }

    #[test]
    fn the_new_device_is_asked_about_under_its_name_and_platform_cleaned() {
        let c = FakeCrypto::default();
        let mut d = mac(&c);
        let key = DeviceKey::generate(&c);
        let odd = Hello {
            device: "x".into(),
            name: "\u{202e}daPkniht\u{202c} \n".into(),
            platform: "Linux\u{202e}".into(),
            public_key: key.public,
            token: Some([7; 32]),
            reads: None,
        };
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        let (digits, offer) = shown(&c, &mut o, &mut d);
        sent(o.next(&c, &mut d, None, NOW));
        let body = answer_with(&c, &digits, &offer, &odd);
        assert_eq!(
            o.next(&c, &mut d, Some(answer(200, body)), NOW),
            OfferStep::Ask
        );
        assert_eq!((o.name(), o.platform()), ("daPkniht".into(), ""));
    }

    #[test]
    fn an_answer_that_is_no_hello_or_has_no_token_is_a_wrong_code() {
        let c = FakeCrypto::default();
        let mut d = mac(&c);
        let key = DeviceKey::generate(&c);
        let tokenless = Hello {
            device: "x".into(),
            name: "X".into(),
            platform: "linux".into(),
            public_key: key.public,
            token: None,
            reads: None,
        };
        for case in 0..3 {
            let mut o = Offering::new(&c, STORE, NOW).unwrap();
            let (digits, offer) = shown(&c, &mut o, &mut d);
            let body = match case {
                0 => b"nonsense".to_vec(),
                // Another device's offer: CPace's message alone.
                1 => {
                    let code = TypedCode::parse(&digits).unwrap();
                    pake_message(code.pake(&c, true).unwrap().as_ref(), &[])
                }
                _ => answer_with(&c, &digits, &offer, &tokenless),
            };
            sent(o.next(&c, &mut d, None, NOW));
            let told = sent(o.next(&c, &mut d, Some(answer(200, body)), NOW));
            assert_eq!(told.body, WRONG_MARK, "case {case}");
        }
    }

    #[test]
    fn a_slot_in_use_gets_other_digits_and_so_does_one_made_meanwhile() {
        let c = FakeCrypto::default();
        let mut d = mac(&c);
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        let first = sent(o.next(&c, &mut d, None, NOW));
        // In use: other digits, another slot.
        let second = sent(o.next(&c, &mut d, Some(answer(200, b"K".to_vec())), NOW));
        assert_ne!(second.path, first.path);
        sent(o.next(&c, &mut d, Some(refusal(404, "no_slot")), NOW));
        sent(o.next(&c, &mut d, Some(challenge()), NOW));
        // Made by another pairing between the look and the write: other digits again.
        let third = sent(o.next(&c, &mut d, Some(refusal(409, "slot_taken")), NOW));
        assert_eq!(third.method, Method::Get);
        assert_ne!(third.path, second.path);
        // After ten codes in use it gives up.
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        sent(o.next(&c, &mut d, None, NOW));
        for _ in 1..TRIES {
            sent(o.next(&c, &mut d, Some(answer(200, vec![])), NOW));
        }
        assert_eq!(
            o.next(&c, &mut d, Some(answer(200, vec![])), NOW),
            OfferStep::Failed(JoinFailure::Refused)
        );
    }

    #[test]
    fn a_rate_limited_store_is_asked_again_when_it_says() {
        let c = FakeCrypto::default();
        let mut d = mac(&c);
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        let free = sent(o.next(&c, &mut d, None, NOW));
        assert_eq!(o.next(&c, &mut d, None, NOW), OfferStep::Wait(POLL_MS));
        assert_eq!(sent(o.next(&c, &mut d, None, NOW)).path, free.path);
        let mut limited = refusal(429, "rate_limited");
        limited.headers.push(("Retry-After".into(), "120".into()));
        // Not every two seconds, each time with a new puzzle: when the store says.
        assert_eq!(
            o.next(&c, &mut d, Some(limited), NOW),
            OfferStep::Wait(120_000)
        );
        assert_eq!(sent(o.next(&c, &mut d, None, NOW)).path, free.path);
        // Never past the code's own time.
        let mut limited = refusal(429, "rate_limited");
        limited
            .headers
            .push(("Retry-After".into(), "100000".into()));
        assert_eq!(
            o.next(&c, &mut d, Some(limited), NOW),
            OfferStep::Wait(CODE_MS)
        );
    }

    #[test]
    fn a_store_out_of_reach_is_asked_again_with_the_same_digits() {
        let c = FakeCrypto::default();
        let mut d = mac(&c);
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        let free = sent(o.next(&c, &mut d, None, NOW));
        assert_eq!(o.next(&c, &mut d, None, NOW), OfferStep::Wait(POLL_MS));
        assert_eq!(sent(o.next(&c, &mut d, None, NOW)).path, free.path);
        assert_eq!(
            o.next(&c, &mut d, Some(refusal(429, "rate_limited")), NOW),
            OfferStep::Wait(POLL_MS)
        );
        assert_eq!(sent(o.next(&c, &mut d, None, NOW)).path, free.path);
        sent(o.next(&c, &mut d, Some(refusal(404, "no_slot")), NOW));
        sent(o.next(&c, &mut d, Some(challenge()), NOW));
        // A spent challenge: start over from the look.
        assert_eq!(
            o.next(&c, &mut d, Some(refusal(400, "challenge_spent")), NOW),
            OfferStep::Wait(POLL_MS)
        );
        assert_eq!(sent(o.next(&c, &mut d, None, NOW)).path, free.path);
        // An unreadable challenge is asked for again.
        sent(o.next(&c, &mut d, Some(refusal(404, "no_slot")), NOW));
        assert_eq!(
            o.next(&c, &mut d, Some(json_answer(200, json!({}))), NOW),
            OfferStep::Wait(POLL_MS)
        );
        // A refusal of the look itself ends it.
        sent(o.next(&c, &mut d, None, NOW));
        assert_eq!(
            o.next(&c, &mut d, Some(refusal(403, "forbidden")), NOW),
            OfferStep::Failed(JoinFailure::Refused)
        );
        // Never reached: unreachable when the time is up.
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        sent(o.next(&c, &mut d, None, NOW));
        assert_eq!(
            o.next(&c, &mut d, None, NOW + CODE_MS),
            OfferStep::Failed(JoinFailure::Unreachable)
        );
    }

    #[test]
    fn a_challenge_or_a_slot_refused_outright_ends_it() {
        let c = FakeCrypto::default();
        let mut d = mac(&c);
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        sent(o.next(&c, &mut d, None, NOW));
        sent(o.next(&c, &mut d, Some(refusal(404, "no_slot")), NOW));
        assert_eq!(
            o.next(&c, &mut d, Some(refusal(403, "forbidden")), NOW),
            OfferStep::Failed(JoinFailure::Refused)
        );
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        sent(o.next(&c, &mut d, None, NOW));
        sent(o.next(&c, &mut d, Some(refusal(404, "no_slot")), NOW));
        sent(o.next(&c, &mut d, Some(challenge()), NOW));
        assert_eq!(
            o.next(&c, &mut d, Some(refusal(413, "too_large")), NOW),
            OfferStep::Failed(JoinFailure::Refused)
        );
    }

    /// Up to "Add ThinkPad?", approved.
    fn approved(c: &FakeCrypto, o: &mut Offering, d: &mut Driver) {
        let (digits, offer) = shown(c, o, d);
        let mut j = typing(c, &digits);
        let typed = typed_in(c, &mut j, &offer);
        sent(o.next(c, d, None, NOW));
        assert_eq!(o.next(c, d, Some(answer(200, typed)), NOW), OfferStep::Ask);
        o.approve();
    }

    #[test]
    fn the_token_and_the_welcome_are_sent_again_and_a_refusal_takes_the_token_off() {
        let c = FakeCrypto::default();
        let mut d = mac(&c);
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        approved(&c, &mut o, &mut d);
        let token = sent(o.next(&c, &mut d, None, NOW));
        assert_eq!(o.next(&c, &mut d, None, NOW), OfferStep::Wait(POLL_MS));
        assert_eq!(sent(o.next(&c, &mut d, None, NOW)), token);
        let welcome = sent(o.next(&c, &mut d, Some(done()), NOW));
        assert_eq!(
            o.next(&c, &mut d, Some(answer(502, vec![])), NOW),
            OfferStep::Wait(POLL_MS)
        );
        // The very same bytes again: sealing anew would reuse the slot key's nonce.
        assert_eq!(sent(o.next(&c, &mut d, None, NOW)), welcome);
        assert_eq!(
            o.next(&c, &mut d, Some(answer(0, vec![])), NOW),
            OfferStep::Wait(POLL_MS)
        );
        assert_eq!(sent(o.next(&c, &mut d, None, NOW)), welcome);
        let revoke = sent(o.next(&c, &mut d, Some(refusal(403, "forbidden")), NOW));
        assert_eq!(revoke.method, Method::Delete);
        assert_eq!(
            o.next(&c, &mut d, Some(done()), NOW),
            OfferStep::Failed(JoinFailure::Refused)
        );
        // A token the store refused outright is taken off too: it may be in.
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        approved(&c, &mut o, &mut d);
        sent(o.next(&c, &mut d, None, NOW));
        let revoke = sent(o.next(&c, &mut d, Some(refusal(403, "forbidden")), NOW));
        assert_eq!(revoke.method, Method::Delete);
    }

    #[test]
    fn a_welcome_taken_while_its_answer_was_lost_lets_the_device_in() {
        let c = FakeCrypto::default();
        for (lost, then) in [
            (answer(0, vec![]), refusal(403, "challenge_required")),
            (answer(502, vec![]), refusal(404, "no_slot")),
        ] {
            let mut d = mac(&c);
            let mut o = Offering::new(&c, STORE, NOW).unwrap();
            approved(&c, &mut o, &mut d);
            sent(o.next(&c, &mut d, None, NOW));
            let welcome = sent(o.next(&c, &mut d, Some(done()), NOW));
            // The welcome landed and the new device read it and cleared the slot; its answer
            // never came.
            assert_eq!(
                o.next(&c, &mut d, Some(lost), NOW),
                OfferStep::Wait(POLL_MS)
            );
            assert_eq!(sent(o.next(&c, &mut d, None, NOW)), welcome);
            // Writing it again finds no slot: the new device took the welcome.
            assert_eq!(
                o.next(&c, &mut d, Some(then), NOW),
                OfferStep::Admitted,
                "not taken off the store"
            );
            assert!(counted_in(&d), "the new device is counted in");
        }
        // Found gone in the code's last minute: it may have run out unread, so the token is
        // taken off and nobody is let in.
        let mut d = mac(&c);
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        approved(&c, &mut o, &mut d);
        sent(o.next(&c, &mut d, None, NOW));
        sent(o.next(&c, &mut d, Some(done()), NOW));
        let late = NOW + CODE_MS - 30_000;
        assert_eq!(
            o.next(&c, &mut d, Some(answer(0, vec![])), late),
            OfferStep::Wait(POLL_MS)
        );
        sent(o.next(&c, &mut d, None, late));
        let revoke = sent(o.next(&c, &mut d, Some(refusal(404, "no_slot")), late));
        assert_eq!(revoke.method, Method::Delete);
        assert_eq!(
            o.next(&c, &mut d, Some(done()), late),
            OfferStep::Failed(JoinFailure::Expired)
        );
        // A welcome whose first send was refused so wasn't taken: it waits as before.
        let mut d = mac(&c);
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        approved(&c, &mut o, &mut d);
        sent(o.next(&c, &mut d, None, NOW));
        sent(o.next(&c, &mut d, Some(done()), NOW));
        assert_eq!(
            o.next(&c, &mut d, Some(refusal(403, "challenge_required")), NOW),
            OfferStep::Wait(POLL_MS)
        );
    }

    #[test]
    fn a_lost_answer_about_the_token_isnt_a_welcome_taken() {
        let c = FakeCrypto::default();
        let mut d = mac(&c);
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        approved(&c, &mut o, &mut d);
        let token = sent(o.next(&c, &mut d, None, NOW));
        assert_eq!(
            o.next(&c, &mut d, Some(answer(0, vec![])), NOW),
            OfferStep::Wait(POLL_MS)
        );
        assert_eq!(sent(o.next(&c, &mut d, None, NOW)), token);
        sent(o.next(&c, &mut d, Some(done()), NOW));
        // The slot is gone before a welcome ever landed: nobody is let in.
        let revoke = sent(o.next(&c, &mut d, Some(refusal(404, "no_slot")), NOW));
        assert_eq!(revoke.method, Method::Delete);
    }

    #[test]
    fn time_running_out_takes_a_sent_token_off_and_a_cleared_slot_ends_it() {
        let c = FakeCrypto::default();
        let mut d = mac(&c);
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        approved(&c, &mut o, &mut d);
        sent(o.next(&c, &mut d, None, NOW));
        let revoke = sent(o.next(&c, &mut d, None, NOW + CODE_MS));
        assert_eq!(revoke.method, Method::Delete);
        assert_eq!(
            o.next(&c, &mut d, None, NOW + CODE_MS),
            OfferStep::Failed(JoinFailure::Expired)
        );

        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        shown(&c, &mut o, &mut d);
        sent(o.next(&c, &mut d, None, NOW));
        assert_eq!(
            o.next(&c, &mut d, Some(refusal(404, "no_slot")), NOW),
            OfferStep::Failed(JoinFailure::Expired)
        );
        // The slot is read again after no answer, or one from in front of the store.
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        shown(&c, &mut o, &mut d);
        let get = sent(o.next(&c, &mut d, None, NOW));
        assert_eq!(o.next(&c, &mut d, None, NOW), OfferStep::Wait(POLL_MS));
        assert_eq!(sent(o.next(&c, &mut d, None, NOW)), get);
        assert_eq!(
            o.next(&c, &mut d, Some(answer(502, vec![])), NOW),
            OfferStep::Wait(POLL_MS)
        );
        // Never asked: approving does nothing.
        o.approve();
        assert_eq!(sent(o.next(&c, &mut d, None, NOW)), get);
    }

    #[test]
    fn cancelling_clears_only_a_slot_this_device_made() {
        let c = FakeCrypto::default();
        let mut d = mac(&c);
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        assert_eq!(o.cancel(&c, &mut d, NOW), None);
        sent(o.next(&c, &mut d, None, NOW));
        assert_eq!(o.cancel(&c, &mut d, NOW), None);
        let mut o = Offering::new(&c, STORE, NOW).unwrap();
        shown(&c, &mut o, &mut d);
        let clear = o.cancel(&c, &mut d, NOW).unwrap();
        assert_eq!(clear.method, Method::Delete);
        assert_eq!(clear.path, format!("v1/pairing/{}", b64(&o.code.slot(&c))));
    }

    /// A platform's crypto without CPace (iOS's CryptoKit).
    struct NoPake(FakeCrypto);

    impl Crypto for NoPake {
        fn random(&self, out: &mut [u8]) {
            self.0.random(out)
        }
        fn sha256(&self, data: &[u8]) -> Key {
            self.0.sha256(data)
        }
        fn hkdf_sha256(&self, ikm: &[u8], salt: &[u8], info: &[u8], out: &mut [u8]) {
            self.0.hkdf_sha256(ikm, salt, info, out)
        }
        fn aead_seal(&self, key: &Key, nonce: &[u8; 12], aad: &[u8], text: &[u8]) -> Vec<u8> {
            self.0.aead_seal(key, nonce, aad, text)
        }
        fn aead_open(
            &self,
            key: &Key,
            nonce: &[u8; 12],
            aad: &[u8],
            sealed: &[u8],
        ) -> Option<Vec<u8>> {
            self.0.aead_open(key, nonce, aad, sealed)
        }
        fn x25519_public(&self, private: &Key) -> Key {
            self.0.x25519_public(private)
        }
        fn x25519(&self, private: &Key, peer: &Key) -> Option<Key> {
            self.0.x25519(private, peer)
        }
    }

    #[test]
    fn without_cpace_there_is_no_typed_code() {
        let c = NoPake(FakeCrypto::default());
        assert!(Offering::new(&c, STORE, NOW).is_none());
        assert_eq!(
            Joining::typed(&c, "12345678", STORE, "l", "L", "linux", NOW).unwrap_err(),
            PairError::NotACode
        );
    }

    #[test]
    fn a_pake_message_reads_back_and_anything_else_does_not() {
        let c = FakeCrypto::default();
        let pake = TypedCode::random(&c).pake(&c, true).unwrap();
        let m = pake_message(pake.as_ref(), b"rest");
        let (message, rest) = read_pake_message(&m).unwrap();
        assert_eq!((message, rest), (pake.message().as_slice(), &b"rest"[..]));
        for bad in [&b""[..], b"K", b"W\x01a", b"K\x05abc"] {
            assert_eq!(read_pake_message(bad), None, "{bad:?}");
        }
        assert_eq!(format!("{:?}", pake.as_ref()), "Pake");
    }

    #[test]
    fn a_device_whose_welcome_was_sent_is_counted_in_unless_the_store_refused_it() {
        let c = FakeCrypto::default();
        let others = |d: &Driver| {
            d.engine()
                .devices(NOW)
                .iter()
                .filter(|o| o.id != "mac")
                .count()
        };
        let letting_in = |d: &Driver| d.engine().is_letting_in();
        for refused in [false, true] {
            let mut d = mac(&c);
            let mut o = Offering::new(&c, STORE, NOW).unwrap();
            approved(&c, &mut o, &mut d);
            // Its token alone lets nobody in.
            sent(o.next(&c, &mut d, None, NOW));
            assert!(!letting_in(&d));
            sent(o.next(&c, &mut d, Some(done()), NOW));
            assert!(letting_in(&d));
            if refused {
                sent(o.next(&c, &mut d, Some(refusal(403, "forbidden")), NOW));
                assert!(!letting_in(&d));
            }
            assert_eq!(others(&d), 0);
            assert!(o.cancel(&c, &mut d, NOW).is_some());
            assert!(!letting_in(&d));
            assert_eq!(others(&d), usize::from(!refused));
        }
    }

    /// The device that founds a group, whose key files are of version 5 from the first.
    fn founder(c: &FakeCrypto) -> Driver {
        let first = EpochKeys::derive(c, 1, [1; 32]);
        let mut engine = Engine::new("mac", DeviceKey::generate(c), first);
        engine.register("MacBook", "macos", "hash", NOW);
        let group = Group {
            id: GROUP,
            token: [3; 32],
        };
        Driver::new(engine, group, true)
    }

    #[test]
    fn a_device_that_cant_read_the_groups_key_files_is_told_to_update_first() {
        let c = FakeCrypto::default();
        for (reads, outdated) in [(None, true), (Some(4), true), (Some(5), false)] {
            let mut d = founder(&c);
            let mut o = Offering::new(&c, STORE, NOW).unwrap();
            let (digits, offer) = shown(&c, &mut o, &mut d);
            let hello = Hello {
                device: "pad".into(),
                name: "ThinkPad".into(),
                platform: "linux".into(),
                public_key: DeviceKey::generate(&c).public,
                token: Some([7; 32]),
                reads,
            };
            sent(o.next(&c, &mut d, None, NOW));
            let typed = answer_with(&c, &digits, &offer, &hello);
            assert_eq!(
                o.next(&c, &mut d, Some(answer(200, typed)), NOW),
                OfferStep::Ask
            );
            o.approve();
            let step = o.next(&c, &mut d, None, NOW);
            if outdated {
                // Before its token is on the store, and without counting it in.
                assert_eq!(step, OfferStep::Failed(JoinFailure::Outdated), "{reads:?}");
                assert!(!counted_in(&d));
            } else {
                assert_eq!(sent(step).method, Method::Post);
            }
        }
    }

    #[test]
    fn a_group_that_goes_over_meanwhile_takes_the_token_off_again() {
        let c = FakeCrypto::default();
        for answered in [false, true] {
            let mut d = mac(&c);
            let mut o = Offering::new(&c, STORE, NOW).unwrap();
            let (digits, offer) = shown(&c, &mut o, &mut d);
            let hello = Hello {
                device: "pad".into(),
                name: "ThinkPad".into(),
                platform: "linux".into(),
                public_key: DeviceKey::generate(&c).public,
                token: Some([7; 32]),
                reads: Some(4),
            };
            sent(o.next(&c, &mut d, None, NOW));
            let typed = answer_with(&c, &digits, &offer, &hello);
            o.next(&c, &mut d, Some(answer(200, typed)), NOW);
            o.approve();
            assert_eq!(sent(o.next(&c, &mut d, None, NOW)).method, Method::Post);
            // The store may have taken the token, whether or not its answer came.
            let mut over = founder(&c);
            let answer = if answered { done() } else { answer(0, vec![]) };
            let mut step = o.next(&c, &mut over, Some(answer), NOW);
            if !answered {
                assert_eq!(step, OfferStep::Wait(POLL_MS));
                step = o.next(&c, &mut over, None, NOW);
            }
            assert_eq!(sent(step).method, Method::Delete, "{answered}");
            assert_eq!(
                o.next(&c, &mut over, Some(done()), NOW),
                OfferStep::Failed(JoinFailure::Outdated)
            );
            assert!(!counted_in(&over));
        }
    }
}

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Adding a device to a sync group (docs/design.md §8.6), sans-IO: the messages the two devices
//! leave each other in the pairing slot, and the group device's letting the new one in.
//!
//! A device of the group shows a typed code and the new device's user types it
//! ([`super::typed`]); CPace gives both the same key, and with it the same [`Pairing`]. The new
//! device writes a [`Hello`] (its id, name, platform, public key and its own write token for the
//! sync store) to the slot. The group's device asks "Add ‹device›?"; on yes it lets the token in
//! on the store and writes a [`Welcome`] (the group, its route, its keys and who writes it) back
//! ([`LettingIn`]).
//!
//! The message keys derive from the pairing's secret, so the route only sees a slot id and two
//! encrypted messages of up to 4 KB. The welcome's keys are also sealed to the new device's
//! public key. A code works for 10 minutes; the new device clears the slot when it has read the
//! welcome.

use serde_json::{json, Value};

use super::crypto::{Crypto, Key};
use super::driver::Driver;
use super::join::{JoinFailure, POLL_MS};
use super::keys::{self, DeviceKey, EpochKeys, ZERO_NONCE};
use super::store::{self, b64, key_from, unb64, Code, GroupId, Request, Response, StoreError};

/// How long a pairing code works.
pub const CODE_SECONDS: u64 = 10 * 60;
/// How long before the code runs out a slot found gone, after a welcome whose answer was lost,
/// still means the new device read the welcome and cleared it: nearer the end, the slot may
/// have run out, and the new device may never have read it.
const CLEARED_BEFORE_SECONDS: u64 = 60;
/// The route value for the user's own storage; any other is a sync store's address.
pub const OWN_STORAGE: &str = "folder";

const HELLO_INFO: &[u8] = b"little-browser pairing hello";
const WELCOME_INFO: &[u8] = b"little-browser pairing welcome";
const HELLO_MARK: u8 = b'H';
const WELCOME_MARK: u8 = b'W';

/// Why pairing can't go on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairError {
    /// Not a pairing code.
    NotACode,
    /// A slot message that isn't the one expected, was changed, or isn't for this device.
    BadMessage,
}

/// A new device introducing itself.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Hello {
    pub device: String,
    pub name: String,
    pub platform: String,
    pub public_key: Key,
    /// Its own write token for the sync store; `None` for own storage.
    pub token: Option<Key>,
    /// The newest file version it reads (`file::READS_FILE_VERSION`), so the group doesn't write
    /// older ones for it until its own record says so. `None` from a version that doesn't say.
    pub reads: Option<u8>,
}

/// A pairing both devices agreed on: the secret its messages are sealed with, the slot they go
/// to, and when it stops working (Unix seconds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Pairing {
    pub secret: Key,
    pub slot: Key,
    pub expires: u64,
}

/// The most keys a welcome brings, the newest: it has to fit in a slot on the sync store. A
/// group's older epochs have no files on the route by then.
pub const WELCOME_KEYS_MAX: usize = 28;

/// The most of the group's devices a welcome names, for the same reason. The new device takes any
/// other's key from its record.
pub const WELCOME_DEVICES_MAX: usize = 8;

/// A key of the group, as a welcome gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct GroupKey {
    pub keys: EpochKeys,
    /// The route's cursor from which files under it are refused, as a key file there replaced it;
    /// `None` for the key in use, and from a version that doesn't say.
    pub retired: Option<u64>,
    /// The public keys of the devices the key in use went to, where its key file says: a later key
    /// file of its epoch counts only from one of them, and only when it goes to no other
    /// (`keyring` module). A new device can't tell that from a route that lost the key file.
    pub to: Option<Vec<Key>>,
    /// Of the key in use: how far the device that gives it had read the route, to go by it. The
    /// new device goes by that too (`keyring` module). `None` from a version that doesn't say.
    pub read: Option<u64>,
    /// The group's key files are of version 5 from it on (`keyring` module).
    pub firm: bool,
}

impl GroupKey {
    /// A key nothing is known to have replaced.
    pub fn new(keys: EpochKeys) -> Self {
        GroupKey {
            keys,
            retired: None,
            to: None,
            read: None,
            firm: false,
        }
    }
}

/// The group's answer: everything the new device needs to sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Welcome {
    pub group: GroupId,
    pub route: String,
    /// Which making of the group on the store the keys' cursors are of (`store::Head`): the store
    /// may have lost the group, and a device made it again, by the time the new device reads it.
    /// `None` when the group's device doesn't know, and from a version that doesn't say.
    pub incarnation: Option<String>,
    /// The keys the group's device has, so the new one can read what is on the route.
    pub keys: Vec<GroupKey>,
    /// The public key of the group's device that wrote it: the one whose key file the new
    /// device takes for an epoch started while it was being let in (`Engine::welcomed`).
    /// `None` from a version that doesn't say.
    pub by: Option<Key>,
    /// The group's devices, as the one that wrote it knows them (`Engine::known_devices`): from
    /// the records alone, the new one couldn't tell what another device wrote over them. Empty
    /// from a version that doesn't say.
    pub devices: Vec<KnownDevice>,
}

/// What a device can't change about itself, as long as it keeps its id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KnownDevice {
    pub id: String,
    pub public_key: Key,
    /// Its store token's hash; `None` in a group on own storage.
    pub token_hash: Option<Key>,
}

/// `[id, public key, token hash]`, the last only from a sync store's group.
fn known_device_json(d: &KnownDevice) -> Value {
    let hash = d.token_hash.map(|hash| b64(&hash));
    let fields = [d.id.clone(), b64(&d.public_key)].into_iter().chain(hash);
    json!(fields.collect::<Vec<String>>())
}

fn parse_known_device(v: &Value) -> Option<KnownDevice> {
    Some(KnownDevice {
        id: v[0].as_str()?.to_string(),
        public_key: key_from(v[1].as_str()?)?,
        token_hash: match v.get(2) {
            None => None,
            Some(hash) => Some(key_from(hash.as_str()?)?),
        },
    })
}

fn hello_json(h: &Hello) -> Value {
    let mut v = json!({"device": h.device, "name": h.name, "platform": h.platform,
                       "public_key": b64(&h.public_key)});
    if let Some(token) = &h.token {
        v["token"] = json!(b64(token));
    }
    if let Some(reads) = h.reads {
        v["reads"] = json!(reads);
    }
    v
}

fn parse_hello(v: &Value) -> Option<Hello> {
    Some(Hello {
        device: v["device"].as_str()?.to_string(),
        name: v["name"].as_str()?.to_string(),
        platform: v["platform"].as_str()?.to_string(),
        public_key: key_from(v["public_key"].as_str()?)?,
        token: match v.get("token") {
            None => None,
            Some(t) => Some(key_from(t.as_str()?)?),
        },
        reads: v["reads"].as_u64().and_then(|n| u8::try_from(n).ok()),
    })
}

impl Pairing {
    /// The new device's hello for the slot.
    pub fn seal_hello(&self, crypto: &dyn Crypto, hello: &Hello) -> Vec<u8> {
        let key = derive(crypto, &self.secret, HELLO_INFO);
        let mut out = vec![HELLO_MARK];
        out.extend(crypto.aead_seal(
            &key,
            &ZERO_NONCE,
            &[HELLO_MARK],
            hello_json(hello).to_string().as_bytes(),
        ));
        out
    }

    /// Reads the new device's hello from the slot, on the group's device.
    pub fn open_hello(&self, crypto: &dyn Crypto, bytes: &[u8]) -> Result<Hello, PairError> {
        let (&mark, sealed) = bytes.split_first().ok_or(PairError::BadMessage)?;
        if mark != HELLO_MARK {
            return Err(PairError::BadMessage);
        }
        let key = derive(crypto, &self.secret, HELLO_INFO);
        crypto
            .aead_open(&key, &ZERO_NONCE, &[HELLO_MARK], sealed)
            .and_then(|plain| serde_json::from_slice::<Value>(&plain).ok())
            .and_then(|v| parse_hello(&v))
            .ok_or(PairError::BadMessage)
    }

    /// The group's welcome for the slot, sealed to the new device's public key. `None` when that
    /// key isn't usable.
    pub fn seal_welcome(
        &self,
        crypto: &dyn Crypto,
        recipient: &Key,
        welcome: &Welcome,
    ) -> Option<Vec<u8>> {
        let keys: Vec<Value> = welcome
            .keys
            .iter()
            .map(|k| {
                let to = k.to.iter().flatten().map(|key| b64(key));
                let to: Vec<String> = to.collect();
                match k.retired {
                    None if to.is_empty() => json!([k.keys.epoch, b64(&k.keys.sync_key)]),
                    None => json!([k.keys.epoch, b64(&k.keys.sync_key), null, to]),
                    Some(at) => json!([k.keys.epoch, b64(&k.keys.sync_key), at]),
                }
            })
            .collect();
        let mut v = json!({"group": b64(&welcome.group), "route": welcome.route, "keys": keys});
        // The group never goes back.
        let firm = welcome.keys.iter().filter(|k| k.firm);
        if let Some(epoch) = firm.map(|k| k.keys.epoch).min() {
            v["firm"] = json!(epoch);
        }
        // Of the last one, the key in use.
        if let Some(read) = welcome.keys.last().and_then(|k| k.read) {
            v["read"] = json!(read);
        }
        if let Some(incarnation) = &welcome.incarnation {
            v["incarnation"] = json!(incarnation);
        }
        if let Some(by) = welcome.by {
            v["by"] = json!(b64(&by));
        }
        if !welcome.devices.is_empty() {
            let devices = welcome.devices.iter().map(known_device_json);
            v["devices"] = devices.collect();
        }
        let inner = keys::seal(crypto, recipient, &[WELCOME_MARK], v.to_string().as_bytes())?;
        let key = derive(crypto, &self.secret, WELCOME_INFO);
        let mut out = vec![WELCOME_MARK];
        out.extend(crypto.aead_seal(&key, &ZERO_NONCE, &[WELCOME_MARK], &inner));
        Some(out)
    }

    /// Reads the welcome on the new device. A hello in the slot (the group's device hasn't
    /// answered yet) is [`PairError::BadMessage`] too: wait and read again.
    pub fn open_welcome(
        &self,
        crypto: &dyn Crypto,
        device: &DeviceKey,
        bytes: &[u8],
    ) -> Result<Welcome, PairError> {
        let (&mark, sealed) = bytes.split_first().ok_or(PairError::BadMessage)?;
        if mark != WELCOME_MARK {
            return Err(PairError::BadMessage);
        }
        let key = derive(crypto, &self.secret, WELCOME_INFO);
        let parse = |v: Value| -> Option<Welcome> {
            let mut keys = v["keys"]
                .as_array()?
                .iter()
                .map(|k| {
                    let epoch = u32::try_from(k[0].as_u64()?).ok()?;
                    Some(GroupKey {
                        keys: EpochKeys::derive(crypto, epoch, key_from(k[1].as_str()?)?),
                        retired: k[2].as_u64(),
                        to: match k.get(3) {
                            None | Some(Value::Null) => None,
                            Some(to) => {
                                let to = to.as_array()?.iter().map(|key| key_from(key.as_str()?));
                                Some(to.collect::<Option<Vec<_>>>()?)
                            }
                        },
                        firm: v["firm"].as_u64().is_some_and(|from| from <= epoch.into()),
                        read: None,
                    })
                })
                .collect::<Option<Vec<_>>>()?;
            keys.last_mut()?.read = v["read"].as_u64();
            Some(Welcome {
                group: unb64(v["group"].as_str()?)?.try_into().ok()?,
                route: v["route"].as_str()?.to_string(),
                incarnation: match v.get("incarnation") {
                    None => None,
                    Some(incarnation) => Some(incarnation.as_str()?.to_string()),
                },
                keys,
                by: match v.get("by") {
                    None => None,
                    Some(by) => Some(key_from(by.as_str()?)?),
                },
                devices: match v.get("devices") {
                    None => vec![],
                    Some(devices) => {
                        let devices = devices.as_array()?.iter().map(parse_known_device);
                        devices.collect::<Option<Vec<_>>>()?
                    }
                },
            })
        };
        crypto
            .aead_open(&key, &ZERO_NONCE, &[WELCOME_MARK], sealed)
            .and_then(|inner| keys::open(crypto, device, &[WELCOME_MARK], &inner))
            .and_then(|plain| serde_json::from_slice::<Value>(&plain).ok())
            .and_then(parse)
            .ok_or(PairError::BadMessage)
    }
}

/// What letting a new device in does next, once the user said yes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum AdmitStep {
    /// Send this request and pass the answer to the next call (`None` when there was none).
    Send(Request),
    /// Call again, with no answer, after this many milliseconds.
    Wait(u64),
    /// It is in: its token is on the store, the welcome in the slot, and it counts among this
    /// epoch's devices. The shell saves.
    Added,
    /// Over without letting it in.
    Failed(JoinFailure),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Letting {
    /// The new device's token goes on the store next.
    Token,
    TokenSent,
    /// The welcome goes into the slot next.
    Welcome,
    WelcomeSent,
    /// Taking the token off again, then failing with this.
    Revoke(JoinFailure),
}

/// The last part of adding a device by a typed code, after the user said yes: the new device's
/// token on the store, then the welcome in the slot, then it counts among the epoch's devices.
/// The welcome is sealed once and written the same every time: it is sealed under the pairing's key
/// with a fixed nonce, so different bytes would reuse that nonce. When the code runs out or the
/// store refuses, a token that may be in is taken off again.
#[derive(Debug)]
pub(super) struct LettingIn {
    pairing: Pairing,
    hello: Hello,
    route: String,
    waiting: Letting,
    welcome: Option<Vec<u8>>,
    /// The hash of the new device's token, once sent: it may be in.
    token_sent: Option<String>,
    /// A welcome went out and no answer said what became of it: it may be in the slot, and
    /// the new device may have read it and cleared the slot.
    welcome_unknown: bool,
}

impl LettingIn {
    pub(super) fn new(pairing: Pairing, hello: Hello, route: String) -> Self {
        LettingIn {
            pairing,
            hello,
            route,
            waiting: Letting::Token,
            welcome: None,
            token_sent: None,
            welcome_unknown: false,
        }
    }

    /// The next step, given the answer to the last request, at `now` (Unix milliseconds).
    pub(super) fn next(
        &mut self,
        crypto: &dyn Crypto,
        driver: &mut Driver,
        answer: Option<Response>,
        now: u64,
    ) -> AdmitStep {
        let waiting = self.waiting;
        if let Letting::Revoke(why) = waiting {
            return AdmitStep::Failed(why);
        }
        if now / 1000 >= self.pairing.expires {
            return self.give_up(driver, JoinFailure::Expired);
        }
        let answer = answer.filter(|a| a.status != 0);
        match (waiting, answer) {
            (Letting::Token, _) => self.add_token(crypto, driver),
            (Letting::Welcome, _) => self.put_welcome(crypto, driver, now),
            (waiting, None) => self.unknown(waiting),
            (Letting::TokenSent, Some(answer)) => match store::read_done(&answer) {
                Ok(()) => self.put_welcome(crypto, driver, now),
                Err(e) => self.failed(driver, waiting, e),
            },
            (Letting::WelcomeSent, Some(answer)) => match store::read_done(&answer) {
                Ok(()) => self.added(crypto, driver, now),
                // No slot to write it into again, after a send that may have landed, while the
                // slot couldn't have run out: the new device read the welcome and cleared the
                // slot, so it is in.
                Err(StoreError::Refused {
                    code: Code::ChallengeRequired | Code::NoSlot,
                    ..
                }) if self.welcome_unknown
                    && now / 1000 + CLEARED_BEFORE_SECONDS < self.pairing.expires =>
                {
                    self.added(crypto, driver, now)
                }
                // Near the end, it may have run out unread: take the token off again.
                Err(StoreError::Refused {
                    code: Code::ChallengeRequired | Code::NoSlot,
                    ..
                }) if self.welcome_unknown => self.give_up(driver, JoinFailure::Expired),
                Err(e) => self.failed(driver, waiting, e),
            },
            (Letting::Revoke(_), _) => unreachable!("handled above"),
        }
    }

    fn send(&mut self, waiting: Letting, request: Request) -> AdmitStep {
        self.waiting = waiting;
        AdmitStep::Send(request)
    }

    fn added(&mut self, crypto: &dyn Crypto, driver: &mut Driver, now: u64) -> AdmitStep {
        driver.engine_mut().admit(crypto, &self.hello, now);
        AdmitStep::Added
    }

    /// No answer, or one from something in front of the store: the same request in a moment.
    fn retry(&mut self, waiting: Letting) -> AdmitStep {
        self.waiting = match waiting {
            Letting::Token | Letting::TokenSent => Letting::Token,
            _ => Letting::Welcome,
        };
        AdmitStep::Wait(POLL_MS)
    }

    fn add_token(&mut self, crypto: &dyn Crypto, driver: &mut Driver) -> AdmitStep {
        if !driver.engine().can_let_in(&self.hello) {
            // The answer to adding its token may have been lost.
            return self.give_up(driver, JoinFailure::Outdated);
        }
        let Some(token) = self.hello.token else {
            return AdmitStep::Failed(JoinFailure::Refused);
        };
        self.token_sent = Some(store::token_hash(crypto, &token));
        self.send(Letting::TokenSent, driver.group().add_token(crypto, &token))
    }

    fn put_welcome(&mut self, crypto: &dyn Crypto, driver: &mut Driver, now: u64) -> AdmitStep {
        if self.welcome.is_none() {
            // The group may have gone over since the token was sent.
            if !driver.engine().can_let_in(&self.hello) {
                return self.give_up(driver, JoinFailure::Outdated);
            }
            let welcome = Welcome {
                group: driver.group().id,
                route: self.route.clone(),
                incarnation: driver.incarnation(),
                keys: driver.engine_mut().give_keys(&self.hello.public_key),
                by: Some(driver.engine().device_key().public),
                devices: driver.engine().known_devices(WELCOME_DEVICES_MAX, now),
            };
            self.welcome = self
                .pairing
                .seal_welcome(crypto, &self.hello.public_key, &welcome);
            driver.engine_mut().welcoming(crypto, &self.hello);
        }
        let Some(sealed) = self.welcome.clone() else {
            return self.give_up(driver, JoinFailure::Refused);
        };
        let put = store::put_slot(crypto, &self.pairing.slot, sealed, None);
        self.send(Letting::WelcomeSent, put)
    }

    /// The store's refusal ends it, but for one that only time fixes; anything else means it
    /// can't be reached right now.
    fn failed(&mut self, driver: &mut Driver, waiting: Letting, e: StoreError) -> AdmitStep {
        match e {
            StoreError::Refused { code, .. }
                if code.is_temporary() || code.needs_new_challenge() =>
            {
                self.retry(waiting)
            }
            StoreError::Refused { .. } => self.give_up(driver, JoinFailure::Refused),
            _ => self.unknown(waiting),
        }
    }

    /// No answer from the store itself: the request may have landed. The same one in a moment.
    fn unknown(&mut self, waiting: Letting) -> AdmitStep {
        self.welcome_unknown |= waiting == Letting::WelcomeSent;
        self.retry(waiting)
    }

    /// Fails, first taking the new device's token off the store if it may have gone in.
    pub(super) fn give_up(&mut self, driver: &mut Driver, why: JoinFailure) -> AdmitStep {
        driver.engine_mut().welcomed_nobody();
        match self.token_sent.take() {
            Some(hash) => self.send(Letting::Revoke(why), driver.group().remove_token(&hash)),
            None => AdmitStep::Failed(why),
        }
    }
}

fn derive(crypto: &dyn Crypto, secret: &Key, info: &[u8]) -> Key {
    let mut out = [0; 32];
    crypto.hkdf_sha256(secret, &[], info, &mut out);
    out
}

#[cfg(test)]
mod tests {
    use super::super::crypto::fake::FakeCrypto;
    use super::*;

    const NOW: u64 = 1_700_000_000;
    const STORE: &str = "https://sync.littlebrowser.app";

    fn hello(key: &DeviceKey, token: Option<Key>) -> Hello {
        Hello {
            device: "phone".into(),
            name: "Pixel 9".into(),
            platform: "android".into(),
            public_key: key.public,
            token,
            reads: Some(4),
        }
    }

    fn welcome(c: &FakeCrypto) -> Welcome {
        Welcome {
            group: [4; 16],
            route: STORE.into(),
            incarnation: Some(b64(&[3; 16])),
            keys: vec![
                GroupKey {
                    retired: Some(7),
                    ..GroupKey::new(EpochKeys::derive(c, 1, [1; 32]))
                },
                GroupKey::new(EpochKeys::derive(c, 2, [2; 32])),
            ],
            by: Some([6; 32]),
            devices: vec![
                KnownDevice {
                    id: "mac".into(),
                    public_key: [6; 32],
                    token_hash: Some([7; 32]),
                },
                KnownDevice {
                    id: "own-storage".into(),
                    public_key: [8; 32],
                    token_hash: None,
                },
            ],
        }
    }

    fn pairing(secret: u8) -> Pairing {
        Pairing {
            secret: [secret; 32],
            slot: [9; 32],
            expires: NOW + CODE_SECONDS,
        }
    }

    #[test]
    fn the_new_device_says_hello_and_the_group_device_welcomes_it() {
        let c = FakeCrypto::default();
        let phone_key = DeviceKey::generate(&c);
        let group_side = pairing(5);
        let new_side = pairing(5);

        // The new device says hello with its own token.
        let hi = hello(&phone_key, Some([8; 32]));
        let slot = new_side.seal_hello(&c, &hi);
        assert_eq!(group_side.open_hello(&c, &slot), Ok(hi.clone()));
        // Its own hello isn't a welcome: it waits.
        assert_eq!(
            new_side.open_welcome(&c, &phone_key, &slot),
            Err(PairError::BadMessage)
        );

        // The group's device answers.
        let answer = group_side
            .seal_welcome(&c, &hi.public_key, &welcome(&c))
            .unwrap();
        assert!(answer.len() < 4096);
        assert_eq!(
            new_side.open_welcome(&c, &phone_key, &answer),
            Ok(welcome(&c))
        );
        assert_eq!(
            group_side.open_hello(&c, &answer),
            Err(PairError::BadMessage)
        );
    }

    #[test]
    fn the_largest_welcome_fits_in_a_slot() {
        // The store's limit is 4 KB, and a group's 16 tokens, a phrase's among them.
        let c = FakeCrypto::default();
        let phone_key = DeviceKey::generate(&c);
        let key = |n: usize| GroupKey {
            retired: Some(u64::from(u32::MAX)),
            firm: true,
            ..GroupKey::new(EpochKeys::derive(&c, u32::MAX - n as u32, [1; 32]))
        };
        let current = GroupKey {
            retired: None,
            to: Some(vec![[2; 32]; 17]),
            read: Some(u64::from(u32::MAX)),
            ..key(0)
        };
        let device = KnownDevice {
            id: b64(&[3; 16]),
            public_key: [4; 32],
            token_hash: Some([5; 32]),
        };
        let full = Welcome {
            keys: (1..WELCOME_KEYS_MAX).map(key).chain([current]).collect(),
            devices: vec![device; WELCOME_DEVICES_MAX],
            ..welcome(&c)
        };
        let answer = pairing(5).seal_welcome(&c, &phone_key.public, &full);
        let answer = answer.unwrap();
        assert!(answer.len() <= 4096, "{}", answer.len());
        let opened = pairing(5).open_welcome(&c, &phone_key, &answer);
        assert_eq!(opened, Ok(full));
    }

    #[test]
    fn someone_with_the_secret_but_not_the_device_key_opens_nothing() {
        let c = FakeCrypto::default();
        let phone_key = DeviceKey::generate(&c);
        let thief = DeviceKey::generate(&c);
        let code = pairing(5);
        let answer = code
            .seal_welcome(&c, &phone_key.public, &welcome(&c))
            .unwrap();
        assert_eq!(
            code.open_welcome(&c, &thief, &answer),
            Err(PairError::BadMessage)
        );
        // And another pairing's secret opens nothing either.
        let other = pairing(6);
        assert_eq!(
            other.open_welcome(&c, &phone_key, &answer),
            Err(PairError::BadMessage)
        );
        let hi = code.seal_hello(&c, &hello(&phone_key, None));
        assert_eq!(other.open_hello(&c, &hi), Err(PairError::BadMessage));
        assert!(code.seal_welcome(&c, &[0; 32], &welcome(&c)).is_none());
    }

    #[test]
    fn broken_messages_are_refused() {
        let c = FakeCrypto::default();
        let key = DeviceKey::generate(&c);
        let code = pairing(5);
        assert_eq!(code.open_hello(&c, &[]), Err(PairError::BadMessage));
        assert_eq!(code.open_welcome(&c, &key, &[]), Err(PairError::BadMessage));
        let mut hi = code.seal_hello(&c, &hello(&key, None));
        hi[5] ^= 1;
        assert_eq!(code.open_hello(&c, &hi), Err(PairError::BadMessage));
        // A hello whose token isn't one, sealed properly.
        let bad_hello = json!({"device": "d", "name": "n", "platform": "p",
                               "public_key": b64(&[1; 32]), "token": 5});
        let k = derive(&c, &code.secret, HELLO_INFO);
        let mut hi = vec![HELLO_MARK];
        hi.extend(c.aead_seal(
            &k,
            &ZERO_NONCE,
            &[HELLO_MARK],
            bad_hello.to_string().as_bytes(),
        ));
        assert_eq!(code.open_hello(&c, &hi), Err(PairError::BadMessage));

        // A welcome whose content is wrong, sealed properly: no keys, a bad key.
        let seal = |v: Value| {
            let inner =
                keys::seal(&c, &key.public, &[WELCOME_MARK], v.to_string().as_bytes()).unwrap();
            let k = derive(&c, &code.secret, WELCOME_INFO);
            let mut out = vec![WELCOME_MARK];
            out.extend(c.aead_seal(&k, &ZERO_NONCE, &[WELCOME_MARK], &inner));
            out
        };
        let group_key = json!([[1, b64(&[1; 32])]]);
        let with_devices = |devices: Value| json!({"group": b64(&[4; 16]), "route": "x", "keys": group_key, "devices": devices});
        for v in [
            json!({"group": b64(&[4; 16]), "route": "x", "keys": []}),
            json!({"group": b64(&[4; 16]), "route": "x", "keys": [[1, "short"]]}),
            with_devices(json!("mac")),
            with_devices(json!([["mac"]])),
            with_devices(json!([["mac", b64(&[6; 32]), "short"]])),
        ] {
            assert_eq!(
                code.open_welcome(&c, &key, &seal(v.clone())),
                Err(PairError::BadMessage),
                "{v}"
            );
        }
        // One from a version that doesn't name the group's devices is whole.
        let older = json!({"group": b64(&[4; 16]), "route": "x", "keys": group_key});
        let opened = code.open_welcome(&c, &key, &seal(older)).unwrap();
        assert_eq!((opened.keys.len(), opened.devices), (1, vec![]));
    }
}

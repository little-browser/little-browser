// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Adding a device to a sync group (docs/design.md §8.6), sans-IO. A device of the group shows a
//! pairing code (a QR code) and the new device scans it. The QR code holds a link,
//! `https://littlebrowser.app/pair#LBPAIR1:…`, so a phone's own camera opens it in Little
//! Browser and no QR scanner has to be built in; everything after `#` stays on the device (a
//! browser never sends a link's fragment).
//!
//! The code holds the group, its route and a secret ([`Invite::Join`]). The new device writes a
//! [`Hello`] (its id, name, platform, public key and, for the sync store, its own write token) to
//! the pairing slot. The group's device asks "Add ‹device›?"; on yes it lets the token in on the
//! store and writes a [`Welcome`] (the group, its route and its epoch keys) back.
//!
//! The slot's id and the message keys derive from the secret, so the route only sees an id and
//! two encrypted messages of about 1 KB. The welcome's keys are also sealed to the new device's
//! public key, so a photo of the code taken by someone else opens nothing. A code works for 10
//! minutes; the shell clears the slot when the new device has read the welcome.

use serde_json::{json, Value};

use super::crypto::{Crypto, Key};
use super::keys::{self, DeviceKey, EpochKeys, ZERO_NONCE};
use super::store::{b64, unb64, GroupId};

/// How long a pairing code works.
pub const CODE_SECONDS: u64 = 10 * 60;
/// What a pairing code starts with.
pub const CODE_PREFIX: &str = "LBPAIR1:";
/// The link a QR code holds: this, then the code. The app opens these links (Android's App Links,
/// iOS's universal links); littlebrowser.app/pair explains how to get the app to anyone without
/// it.
pub const CODE_LINK: &str = "https://littlebrowser.app/pair#";
/// The route value for the user's own storage; any other is a sync store's address.
pub const OWN_STORAGE: &str = "folder";

const SLOT_INFO: &[u8] = b"little-browser pairing slot";
const HELLO_INFO: &[u8] = b"little-browser pairing hello";
const WELCOME_INFO: &[u8] = b"little-browser pairing welcome";
const HELLO_MARK: u8 = b'H';
const WELCOME_MARK: u8 = b'W';

/// Why pairing can't go on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PairError {
    /// Not a pairing code, or one from a newer version.
    NotACode,
    /// The code is older than 10 minutes.
    Expired,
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
}

/// What a pairing code says.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Invite {
    /// Shown by a device of the group.
    Join { group: GroupId, route: String },
}

/// A pairing code: its secret, what it says, and when it stops working (Unix seconds).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PairingCode {
    pub secret: Key,
    pub invite: Invite,
    pub expires: u64,
    /// The slot a typed code chose ([`super::typed`]); a QR code's derives from its secret.
    typed_slot: Option<Key>,
}

/// The group's answer: everything the new device needs to sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Welcome {
    pub group: GroupId,
    pub route: String,
    /// Every epoch's keys the group's device has, so the new one can read what is on the route.
    pub keys: Vec<EpochKeys>,
}

fn key_from(text: Option<&str>) -> Option<Key> {
    unb64(text?)?.try_into().ok()
}

fn hello_json(h: &Hello) -> Value {
    let mut v = json!({"device": h.device, "name": h.name, "platform": h.platform,
                       "public_key": b64(&h.public_key)});
    if let Some(token) = &h.token {
        v["token"] = json!(b64(token));
    }
    v
}

fn parse_hello(v: &Value) -> Option<Hello> {
    Some(Hello {
        device: v["device"].as_str()?.to_string(),
        name: v["name"].as_str()?.to_string(),
        platform: v["platform"].as_str()?.to_string(),
        public_key: key_from(v["public_key"].as_str())?,
        token: match v.get("token") {
            None => None,
            Some(t) => Some(key_from(t.as_str())?),
        },
    })
}

impl PairingCode {
    /// A new code with a fresh secret, working from `now` (Unix seconds).
    pub fn new(crypto: &dyn Crypto, invite: Invite, now: u64) -> Self {
        let mut secret = [0; 32];
        crypto.random(&mut secret);
        PairingCode {
            secret,
            invite,
            expires: now + CODE_SECONDS,
            typed_slot: None,
        }
    }

    /// A typed code's, once both devices agreed on `secret` ([`super::typed`]): its messages go
    /// to `slot`, which the typed digits chose. It has no link.
    pub fn typed(secret: Key, slot: Key, invite: Invite, expires: u64) -> Self {
        PairingCode {
            secret,
            invite,
            expires,
            typed_slot: Some(slot),
        }
    }

    /// The link the QR code holds: [`CODE_LINK`] and the code.
    pub fn link(&self) -> String {
        format!("{CODE_LINK}{}", self.encode())
    }

    /// The code itself, without the link.
    pub fn encode(&self) -> String {
        let mut v = json!({"secret": b64(&self.secret), "expires": self.expires});
        let Invite::Join { group, route } = &self.invite;
        v["group"] = json!(b64(group));
        v["route"] = json!(route);
        format!("{CODE_PREFIX}{}", b64(v.to_string().as_bytes()))
    }

    /// Reads a scanned code at `now` (Unix seconds): the link, or the code alone.
    pub fn decode(text: &str, now: u64) -> Result<Self, PairError> {
        let text = text.trim();
        let v: Value = text
            .strip_prefix(CODE_LINK)
            .unwrap_or(text)
            .strip_prefix(CODE_PREFIX)
            .and_then(unb64)
            .and_then(|bytes| serde_json::from_slice(&bytes).ok())
            .ok_or(PairError::NotACode)?;
        let parse = || -> Option<PairingCode> {
            let invite = Invite::Join {
                group: unb64(v["group"].as_str()?)?.try_into().ok()?,
                route: v["route"].as_str()?.to_string(),
            };
            Some(PairingCode {
                secret: key_from(v["secret"].as_str())?,
                invite,
                expires: v["expires"].as_u64()?,
                typed_slot: None,
            })
        };
        let code = parse().ok_or(PairError::NotACode)?;
        if now >= code.expires {
            return Err(PairError::Expired);
        }
        Ok(code)
    }

    /// The pairing slot's id (on the sync store, `store::put_slot` and friends; in a folder, a
    /// file named after it).
    pub fn slot(&self, crypto: &dyn Crypto) -> Key {
        self.typed_slot
            .unwrap_or_else(|| derive(crypto, &self.secret, SLOT_INFO))
    }

    /// The new device's hello for the slot (after scanning a join code).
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
            .map(|k| json!([k.epoch, b64(&k.sync_key)]))
            .collect();
        let v = json!({"group": b64(&welcome.group), "route": welcome.route, "keys": keys});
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
            let keys = v["keys"]
                .as_array()?
                .iter()
                .map(|k| {
                    let epoch = u32::try_from(k[0].as_u64()?).ok()?;
                    Some(EpochKeys::derive(crypto, epoch, key_from(k[1].as_str())?))
                })
                .collect::<Option<Vec<_>>>()?;
            if keys.is_empty() {
                return None;
            }
            Some(Welcome {
                group: unb64(v["group"].as_str()?)?.try_into().ok()?,
                route: v["route"].as_str()?.to_string(),
                keys,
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

pub(super) fn derive(crypto: &dyn Crypto, secret: &Key, info: &[u8]) -> Key {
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
        }
    }

    fn welcome(c: &FakeCrypto) -> Welcome {
        Welcome {
            group: [4; 16],
            route: STORE.into(),
            keys: vec![
                EpochKeys::derive(c, 1, [1; 32]),
                EpochKeys::derive(c, 2, [2; 32]),
            ],
        }
    }

    #[test]
    fn a_group_device_shows_the_code_and_the_new_one_scans_it() {
        let c = FakeCrypto::default();
        let phone_key = DeviceKey::generate(&c);
        let shown = PairingCode::new(
            &c,
            Invite::Join {
                group: [4; 16],
                route: STORE.into(),
            },
            NOW,
        );
        let scanned = PairingCode::decode(&shown.encode(), NOW + 60).unwrap();
        assert_eq!(scanned, shown);
        assert_eq!(scanned.slot(&c), shown.slot(&c));

        // The new device says hello with its own token.
        let hi = hello(&phone_key, Some([8; 32]));
        let slot = scanned.seal_hello(&c, &hi);
        assert_eq!(shown.open_hello(&c, &slot), Ok(hi.clone()));
        // Its own hello isn't a welcome: it waits.
        assert_eq!(
            scanned.open_welcome(&c, &phone_key, &slot),
            Err(PairError::BadMessage)
        );

        // The group's device answers.
        let answer = shown
            .seal_welcome(&c, &hi.public_key, &welcome(&c))
            .unwrap();
        assert!(answer.len() < 4096);
        assert_eq!(
            scanned.open_welcome(&c, &phone_key, &answer),
            Ok(welcome(&c))
        );
        assert_eq!(shown.open_hello(&c, &answer), Err(PairError::BadMessage));
    }

    #[test]
    fn someone_with_the_code_but_not_the_device_key_opens_nothing() {
        let c = FakeCrypto::default();
        let phone_key = DeviceKey::generate(&c);
        let thief = DeviceKey::generate(&c);
        let code = PairingCode::new(
            &c,
            Invite::Join {
                group: [4; 16],
                route: OWN_STORAGE.into(),
            },
            NOW,
        );
        let answer = code
            .seal_welcome(&c, &phone_key.public, &welcome(&c))
            .unwrap();
        assert_eq!(
            code.open_welcome(&c, &thief, &answer),
            Err(PairError::BadMessage)
        );
        // And another code's secret opens nothing either.
        let other = PairingCode::new(&c, code.invite.clone(), NOW);
        assert_ne!(other.slot(&c), code.slot(&c));
        assert_eq!(
            other.open_welcome(&c, &phone_key, &answer),
            Err(PairError::BadMessage)
        );
        let hi = code.seal_hello(&c, &hello(&phone_key, None));
        assert_eq!(other.open_hello(&c, &hi), Err(PairError::BadMessage));
        assert!(code.seal_welcome(&c, &[0; 32], &welcome(&c)).is_none());
    }

    #[test]
    fn a_typed_codes_messages_go_to_the_slot_its_digits_chose() {
        let c = FakeCrypto::default();
        let key = DeviceKey::generate(&c);
        let invite = Invite::Join {
            group: [4; 16],
            route: STORE.into(),
        };
        let typed = PairingCode::typed([5; 32], [9; 32], invite.clone(), NOW);
        assert_eq!(typed.slot(&c), [9; 32]);
        let mut qr = PairingCode::new(&c, invite, NOW);
        qr.secret = [5; 32];
        assert_ne!(qr.slot(&c), typed.slot(&c));
        // The same secret seals and opens the same messages.
        let hi = typed.seal_hello(&c, &hello(&key, None));
        assert_eq!(qr.open_hello(&c, &hi), Ok(hello(&key, None)));
    }

    #[test]
    fn codes_expire_and_other_text_is_not_a_code() {
        let c = FakeCrypto::default();
        let code = PairingCode::new(
            &c,
            Invite::Join {
                group: [4; 16],
                route: STORE.into(),
            },
            NOW,
        );
        let text = code.encode();
        assert!(text.starts_with(CODE_PREFIX));
        let link = code.link();
        assert_eq!(link, format!("https://littlebrowser.app/pair#{text}"));
        assert_eq!(PairingCode::decode(&link, NOW), Ok(code.clone()));
        assert_eq!(
            PairingCode::decode(&format!("https://example.com/pair#{text}"), NOW),
            Err(PairError::NotACode)
        );
        assert!(PairingCode::decode(&text, NOW + CODE_SECONDS - 1).is_ok());
        assert_eq!(
            PairingCode::decode(&text, NOW + CODE_SECONDS),
            Err(PairError::Expired)
        );
        let not_json = format!("{CODE_PREFIX}{}", b64(b"nope"));
        // No group: not a group device's code.
        let no_group = format!(
            "{CODE_PREFIX}{}",
            b64(
                json!({"secret": b64(&[1; 32]), "expires": NOW + 9, "route": "x",
                       "hello": {}})
                .to_string()
                .as_bytes()
            )
        );
        let short_group = format!(
            "{CODE_PREFIX}{}",
            b64(
                json!({"secret": b64(&[1; 32]), "expires": NOW + 9, "route": "x",
                       "group": b64(&[1; 3])})
                .to_string()
                .as_bytes()
            )
        );
        for text in [
            "https://example.com",
            "LBPAIR1:!!",
            &not_json,
            &no_group,
            &short_group,
        ] {
            assert_eq!(
                PairingCode::decode(text, NOW),
                Err(PairError::NotACode),
                "{text}"
            );
        }
    }

    #[test]
    fn broken_messages_are_refused() {
        let c = FakeCrypto::default();
        let key = DeviceKey::generate(&c);
        let code = PairingCode::new(
            &c,
            Invite::Join {
                group: [4; 16],
                route: STORE.into(),
            },
            NOW,
        );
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
        for v in [
            json!({"group": b64(&[4; 16]), "route": "x", "keys": []}),
            json!({"group": b64(&[4; 16]), "route": "x", "keys": [[1, "short"]]}),
        ] {
            assert_eq!(
                code.open_welcome(&c, &key, &seal(v.clone())),
                Err(PairError::BadMessage),
                "{v}"
            );
        }
    }
}

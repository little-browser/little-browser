// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The protocol's identifiers, each checked when it is parsed so the rest of the store never sees
//! a malformed one. Binary values travel as unpadded base64url.

use base64::Engine;
use base64::engine::general_purpose::URL_SAFE_NO_PAD;
use sha2::{Digest, Sha256};
use std::fmt;

/// Unpadded base64url, the protocol's encoding for binary values.
pub fn b64(bytes: &[u8]) -> String {
    URL_SAFE_NO_PAD.encode(bytes)
}

/// Decodes unpadded base64url into exactly `N` bytes.
pub fn unb64<const N: usize>(text: &str) -> Option<[u8; N]> {
    // Exactly the canonical length, so one value has one spelling.
    if text.len() != (N * 4).div_ceil(3) {
        return None;
    }
    let bytes = URL_SAFE_NO_PAD.decode(text).ok()?;
    bytes.try_into().ok()
}

/// Random bytes from the system's generator.
pub fn random<const N: usize>() -> [u8; N] {
    let mut bytes = [0u8; N];
    getrandom::fill(&mut bytes).expect("the system's random generator failed");
    bytes
}

/// Lower-case hex.
pub fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// Exactly `N` bytes from hex digits.
pub fn unhex<const N: usize>(text: &str) -> Option<[u8; N]> {
    if text.len() != N * 2 || !text.bytes().all(|b| b.is_ascii_hexdigit()) {
        return None;
    }
    let mut bytes = [0u8; N];
    for (i, byte) in bytes.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(bytes)
}

pub fn sha256(data: &[u8]) -> [u8; 32] {
    Sha256::digest(data).into()
}

macro_rules! fixed_id {
    ($(#[$doc:meta])* $name:ident, $len:literal) => {
        $(#[$doc])*
        #[derive(Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
        pub struct $name(pub [u8; $len]);

        impl $name {
            pub fn parse(text: &str) -> Option<Self> {
                unb64(text).map(Self)
            }

            pub fn random() -> Self {
                Self(random())
            }

            pub fn as_bytes(&self) -> &[u8; $len] {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&b64(&self.0))
            }
        }

        // Never the value itself: ids and tokens must not reach logs.
        impl fmt::Debug for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(concat!(stringify!($name), "(…)"))
            }
        }
    };
}

fixed_id!(
    /// A sync group's id: 16 random bytes the group's first device chose.
    GroupId,
    16
);
fixed_id!(
    /// A pairing slot's id: 32 bytes derived from the pairing secret, so knowing it is the
    /// permission to use the slot.
    SlotId,
    32
);
fixed_id!(
    /// Where the store keeps a file's body: 16 random bytes the store chose, never the client's
    /// name, so a failed upload can't overwrite a committed file.
    BlobKey,
    16
);
fixed_id!(
    /// A group's write token: 32 bytes the devices derive from the sync key. The store keeps
    /// only its SHA-256.
    Token,
    32
);

impl Token {
    pub fn hash(&self) -> [u8; 32] {
        sha256(&self.0)
    }
}

/// A file's name within its group: the client's random name, 1 to 64 characters of
/// `A–Z a–z 0–9 - _`.
#[derive(Clone, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct FileName(String);

impl FileName {
    pub const MAX_LEN: usize = 64;

    pub fn parse(text: &str) -> Option<Self> {
        let ok = !text.is_empty()
            && text.len() <= Self::MAX_LEN
            && text
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        ok.then(|| Self(text.to_owned()))
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for FileName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

impl fmt::Debug for FileName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("FileName(…)")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn base64url_round_trips_and_is_canonical() {
        let bytes: [u8; 16] = random();
        let text = b64(&bytes);
        assert_eq!(text.len(), 22);
        assert_eq!(unb64::<16>(&text), Some(bytes));
        // Padding, a wrong length and the standard alphabet are refused.
        assert_eq!(unb64::<16>(&format!("{text}==")), None);
        assert_eq!(unb64::<16>(&text[..21]), None);
        assert_eq!(unb64::<16>("++++++++++++++++++++++"), None);
        // The right length but bits set past the end of the value.
        assert_eq!(unb64::<1>("AB"), None);
        assert_eq!(unb64::<1>("AA"), Some([0]));
    }

    #[test]
    fn ids_parse_only_their_own_length() {
        let group = GroupId::random();
        assert_eq!(GroupId::parse(&group.to_string()), Some(group));
        assert_eq!(SlotId::parse(&group.to_string()), None);
        let slot = SlotId::random();
        assert_eq!(SlotId::parse(&slot.to_string()), Some(slot));
        assert_eq!(slot.to_string().len(), 43);
        let key = BlobKey::random();
        assert_eq!(BlobKey::parse(&key.to_string()), Some(key));
        assert_eq!(key.as_bytes().len(), 16);
    }

    #[test]
    fn debug_never_shows_the_value() {
        let token = Token::random();
        assert_eq!(format!("{token:?}"), "Token(…)");
        assert_eq!(format!("{:?}", GroupId::random()), "GroupId(…)");
        let name = FileName::parse("secret").unwrap();
        assert_eq!(format!("{name:?}"), "FileName(…)");
        assert_eq!(name.to_string(), "secret");
    }

    #[test]
    fn hex_round_trips() {
        assert_eq!(hex(&[0, 15, 255]), "000fff");
        assert_eq!(unhex::<3>("000fff"), Some([0, 15, 255]));
        assert_eq!(unhex::<3>("000FFF"), Some([0, 15, 255]));
        assert_eq!(unhex::<3>("000ff"), None);
        assert_eq!(unhex::<3>("000ffg"), None);
        assert_eq!(unhex::<1>("é"), None);
        assert_eq!(unhex::<1>("+1"), None);
    }

    #[test]
    fn token_hash_is_sha256() {
        let token = Token([7; 32]);
        assert_eq!(token.hash(), sha256(&[7; 32]));
        assert_ne!(token.hash(), Token([8; 32]).hash());
    }

    #[test]
    fn file_names() {
        assert!(FileName::parse("a").is_some());
        assert!(FileName::parse("AZaz09-_").is_some());
        assert!(FileName::parse(&"x".repeat(64)).is_some());
        assert!(FileName::parse(&"x".repeat(65)).is_none());
        assert!(FileName::parse("").is_none());
        for bad in ["a/b", "a.b", "..", "a b", "é", "a%2F"] {
            assert!(FileName::parse(bad).is_none(), "{bad}");
        }
        assert_eq!(FileName::parse("abc").unwrap().as_str(), "abc");
    }
}

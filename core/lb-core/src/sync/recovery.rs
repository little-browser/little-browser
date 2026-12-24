// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The recovery phrase (docs/design.md §8.7): 24 words from the BIP-39 English list
//! (`bip39_english.txt`, from github.com/bitcoin/bips) for 256 bits and an 8-bit checksum, as
//! BIP-39 encodes them. The bits are the group's id (128) and a random recovery secret (128). The
//! secret derives the recovery X25519 key, to which every epoch's key is also sealed, and the
//! recovery key's write token on the sync store. So a new device finds the group, reads its key
//! files and joins with the phrase and the route alone; devices keep only the recovery key's
//! public half and token hash.

use super::crypto::{Crypto, Key};
use super::driver::Driver;
use super::keys::DeviceKey;
use super::store::{self, GroupId, Request};

const WORDS: &str = include_str!("bip39_english.txt");
/// Words in a phrase.
pub const PHRASE_WORDS: usize = 24;

const KEY_INFO: &[u8] = b"little-browser recovery key";
const TOKEN_INFO: &[u8] = b"little-browser recovery token";

/// Why a phrase couldn't be read.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PhraseError {
    /// Not 24 words.
    WordCount(usize),
    /// A word that isn't on the list (1-based position).
    UnknownWord(usize),
    /// The words are on the list but don't add up: one is mistyped or out of order.
    Checksum,
}

/// A recovery phrase's content.
#[derive(Clone, PartialEq, Eq)]
pub struct RecoveryPhrase {
    pub group: GroupId,
    pub secret: [u8; 16],
}

impl std::fmt::Debug for RecoveryPhrase {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("RecoveryPhrase(…)")
    }
}

fn word_list() -> impl Iterator<Item = &'static str> {
    WORDS.lines()
}

/// The list's word for an 11-bit number.
fn word(n: usize) -> &'static str {
    word_list().nth(n).expect("2048 words")
}

/// A word's number: the whole word, or its first four letters, which are unique in the list.
fn number(text: &str) -> Option<usize> {
    word_list().position(|w| w == text).or_else(|| {
        (text.len() == 4)
            .then(|| word_list().position(|w| w.starts_with(text)))
            .flatten()
    })
}

impl RecoveryPhrase {
    /// A new phrase for `group`.
    pub fn generate(crypto: &dyn Crypto, group: GroupId) -> Self {
        let mut secret = [0; 16];
        crypto.random(&mut secret);
        RecoveryPhrase { group, secret }
    }

    fn entropy(&self) -> [u8; 32] {
        let mut out = [0; 32];
        out[..16].copy_from_slice(&self.group);
        out[16..].copy_from_slice(&self.secret);
        out
    }

    /// The 24 words, for the user to write down.
    pub fn words(&self, crypto: &dyn Crypto) -> Vec<&'static str> {
        let entropy = self.entropy();
        let checksum = crypto.sha256(&entropy)[0];
        let mut bits = entropy.to_vec();
        bits.push(checksum);
        (0..PHRASE_WORDS)
            .map(|i| {
                let n = (0..11).fold(0, |n, b| {
                    let bit = i * 11 + b;
                    (n << 1) | usize::from((bits[bit / 8] >> (7 - bit % 8)) & 1)
                });
                word(n)
            })
            .collect()
    }

    /// Reads a typed phrase: words separated by spaces or new lines, in any case, each whole or
    /// by its first four letters.
    pub fn parse(crypto: &dyn Crypto, text: &str) -> Result<Self, PhraseError> {
        let typed: Vec<String> = text.split_whitespace().map(str::to_lowercase).collect();
        if typed.len() != PHRASE_WORDS {
            return Err(PhraseError::WordCount(typed.len()));
        }
        let mut bits = [0u8; 33];
        for (i, w) in typed.iter().enumerate() {
            let n = number(w).ok_or(PhraseError::UnknownWord(i + 1))?;
            for b in 0..11 {
                if (n >> (10 - b)) & 1 == 1 {
                    let bit = i * 11 + b;
                    bits[bit / 8] |= 1 << (7 - bit % 8);
                }
            }
        }
        let entropy: [u8; 32] = bits[..32].try_into().expect("32 bytes");
        if crypto.sha256(&entropy)[0] != bits[32] {
            return Err(PhraseError::Checksum);
        }
        Ok(RecoveryPhrase {
            group: entropy[..16].try_into().expect("16 bytes"),
            secret: entropy[16..].try_into().expect("16 bytes"),
        })
    }

    /// The recovery X25519 key pair.
    pub fn key(&self, crypto: &dyn Crypto) -> DeviceKey {
        let mut private = [0; 32];
        crypto.hkdf_sha256(&self.secret, &self.group, KEY_INFO, &mut private);
        DeviceKey::from_private(crypto, private)
    }

    /// The recovery key's write token on the sync store.
    pub fn token(&self, crypto: &dyn Crypto) -> Key {
        let mut token = [0; 32];
        crypto.hkdf_sha256(&self.secret, &self.group, TOKEN_INFO, &mut token);
        token
    }
}

/// Making a phrase for a device's group (or a new one replacing the last): the phrase, and what
/// lets its token in on the store. Only once that went through does [`use_phrase`] seal the
/// group to it, so the phrase the user writes down always works.
pub fn new_phrase(crypto: &dyn Crypto, driver: &Driver) -> (RecoveryPhrase, Request) {
    let phrase = RecoveryPhrase::generate(crypto, driver.group().id);
    let add = driver.group().add_token(crypto, &phrase.token(crypto));
    (phrase, add)
}

/// What came of using a phrase ([`use_phrase`]).
pub struct UsedPhrase {
    /// Whether it is the group's now. It isn't when the group's record of its phrase can't be
    /// replaced (a removed device may have written it with a stamp that nothing beats): its words
    /// open nothing, and aren't to be shown.
    pub is_the_groups: bool,
    /// What takes a token off the store that no phrase of the group has: the old phrase's, when
    /// there was one, so it opens nothing newer; or this one's when it isn't the group's.
    pub remove_token: Option<Request>,
}

/// The store let the phrase's token in: the group's next epoch, which starts with the next
/// check, is sealed to it, its key file written with the phrase's own key
/// ([`Engine::keep_phrase`](super::engine::Engine::keep_phrase)).
pub fn use_phrase(
    crypto: &dyn Crypto,
    driver: &mut Driver,
    phrase: &RecoveryPhrase,
    now: u64,
) -> UsedPhrase {
    let hash = store::token_hash(crypto, &phrase.token(crypto));
    let key = phrase.key(crypto);
    let engine = driver.engine_mut();
    let old = engine.set_recovery(&key, &hash, now);
    let is_the_groups = is_the_groups(crypto, driver, phrase);
    let gone = if is_the_groups { old } else { Some(hash) };
    UsedPhrase {
        is_the_groups,
        remove_token: gone.map(|hash| driver.group().remove_token(&hash)),
    }
}

/// Whether `phrase`, made on this device, is the group's: not one that a newer phrase replaced, or
/// that ended with a device's removal, nor one that never became the group's.
pub fn is_the_groups(crypto: &dyn Crypto, driver: &Driver, phrase: &RecoveryPhrase) -> bool {
    driver.engine().is_the_phrase(&phrase.key(crypto).public)
}

/// Removing the group's phrase: its next epoch isn't sealed to it. Answers what takes the
/// phrase's token off the store; `None` when the group has no phrase, or its record doesn't say
/// which token that is. `named`, a phrase's public key ([`PhraseInfo::key`]), is the only one to
/// remove: nothing happens when the group has another by now.
///
/// [`PhraseInfo::key`]: super::told::PhraseInfo::key
pub fn remove_phrase(driver: &mut Driver, named: Option<&str>, now: u64) -> Option<Request> {
    let has = driver.engine().phrase_info(now).map(|p| p.key);
    if named.is_some() && has.as_deref() != named {
        return None;
    }
    let old = driver.engine_mut().remove_recovery(now)?;
    Some(driver.group().remove_token(&old))
}

#[cfg(test)]
mod tests {
    use super::super::crypto::fake::FakeCrypto;
    use super::*;

    #[test]
    fn the_list_is_bip39s() {
        let words: Vec<&str> = word_list().collect();
        assert_eq!(words.len(), 2048);
        assert_eq!((words[0], words[2047]), ("abandon", "zoo"));
        let mut sorted = words.clone();
        sorted.sort();
        assert_eq!(sorted, words);
        // Four letters tell every word apart.
        let mut prefixes: Vec<&str> = words.iter().map(|w| &w[..w.len().min(4)]).collect();
        prefixes.dedup();
        assert_eq!(prefixes.len(), 2048);
    }

    #[test]
    fn a_phrase_round_trips_whole_short_and_shouted() {
        let c = FakeCrypto::default();
        let phrase = RecoveryPhrase::generate(&c, [7; 16]);
        let words = phrase.words(&c);
        assert_eq!(words.len(), 24);
        assert_eq!(
            RecoveryPhrase::parse(&c, &words.join(" ")),
            Ok(phrase.clone())
        );
        let short: Vec<String> = words
            .iter()
            .map(|w| w[..w.len().min(4)].to_uppercase())
            .collect();
        assert_eq!(
            RecoveryPhrase::parse(&c, &short.join("\n  ")),
            Ok(phrase.clone())
        );
        assert_eq!(format!("{phrase:?}"), "RecoveryPhrase(…)");
    }

    #[test]
    fn the_bits_are_bip39s() {
        // BIP-39's own vector for 32 bytes of 0x00 ends in "art"; the checksum here comes from
        // the fake SHA-256, so only the layout of the first 23 words is the standard's.
        let c = FakeCrypto::default();
        let zero = RecoveryPhrase {
            group: [0; 16],
            secret: [0; 16],
        };
        let words = zero.words(&c);
        assert!(words[..23].iter().all(|w| *w == "abandon"));
        let ones = RecoveryPhrase {
            group: [0xff; 16],
            secret: [0xff; 16],
        };
        assert!(ones.words(&c)[..23].iter().all(|w| *w == "zoo"));
    }

    #[test]
    fn typos_are_caught() {
        let c = FakeCrypto::default();
        let phrase = RecoveryPhrase::generate(&c, [7; 16]);
        let mut words: Vec<&str> = phrase.words(&c);
        assert_eq!(
            RecoveryPhrase::parse(&c, &words[..23].join(" ")),
            Err(PhraseError::WordCount(23))
        );
        let mut typo = words.clone();
        typo[4] = "notaword";
        assert_eq!(
            RecoveryPhrase::parse(&c, &typo.join(" ")),
            Err(PhraseError::UnknownWord(5))
        );
        typo[4] = "aba";
        assert_eq!(
            RecoveryPhrase::parse(&c, &typo.join(" ")),
            Err(PhraseError::UnknownWord(5))
        );
        words.swap(0, 1);
        if words[0] != words[1] {
            assert_eq!(
                RecoveryPhrase::parse(&c, &words.join(" ")),
                Err(PhraseError::Checksum)
            );
        }
    }

    #[test]
    fn the_key_and_token_come_from_the_phrase() {
        let c = FakeCrypto::default();
        let phrase = RecoveryPhrase::generate(&c, [7; 16]);
        let again = RecoveryPhrase::parse(&c, &phrase.words(&c).join(" ")).unwrap();
        assert_eq!(again.key(&c), phrase.key(&c));
        assert_eq!(again.token(&c), phrase.token(&c));
        assert_ne!(phrase.token(&c), phrase.key(&c).private);
        let other = RecoveryPhrase::generate(&c, [7; 16]);
        assert_ne!(other.key(&c), phrase.key(&c));
    }
}

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Sync's keys (docs/design.md §8.5): each epoch's sync key and what derives from it, the
//! devices' X25519 keys, sealing a message to one device, and the epoch's key file, which holds
//! the sync key sealed to each device of the group.
//!
//! **Key files are authenticated.** Anyone who can upload a file to the group (any device's
//! write token, or the store itself) could otherwise seal a key of their choosing to a device's
//! public key, which the group's devices know, or upload random entries for a later epoch so
//! that every device thinks it was removed. So:
//!
//! - A key file is only ever written for epoch N ≥ 2, by a device that holds epoch N − 1's keys,
//!   and it ends with a MAC over everything before it, under a key derived from epoch N − 1's
//!   sync key ([`key_file_authentic`]). A group's first epoch has no key file: its founder makes
//!   its key, and every other device gets its keys from a welcome (pairing) or, restoring, from
//!   the key files sealed to the recovery key. A key file for an epoch below 2 is never
//!   authentic.
//! - A device takes keys from a key file, or concludes from one that it was removed (no entry is
//!   sealed to it, for an epoch newer than its own), only when the MAC verifies under a key of
//!   epoch N − 1 that it holds. So it moves on one epoch at a time, to its current epoch + 1 at
//!   most; it reads the route in cursor order, and a device writes epoch N's key file only after
//!   it read or wrote epoch N − 1's, so N − 1's file always comes first. A key file that doesn't
//!   verify is left alone as unreadable, never taken as removal. Key files stay on the route, so
//!   a device that was away for a long time still finds the whole chain.
//! - Keys a device got another way (its own new epoch, a welcome, a restore) need no key file.
//!   Restoring trusts the phrase's oldest epoch for being sealed to the recovery key, whose
//!   public half only the group's devices know, and every newer one by the chain.
//!
//! The labels below are part of the format: changing one makes every existing group unreadable.

use super::crypto::{Crypto, Key};

const CONTENT_KEY_INFO: &[u8] = b"little-browser sync content key";
const SEAL_INFO: &[u8] = b"little-browser sync seal";
const KEY_FILE_MAC_INFO: &[u8] = b"little-browser sync key file mac";

/// Every message is under a key of its own, so the nonce can always be zero.
pub(crate) const ZERO_NONCE: [u8; 12] = [0; 12];

/// An epoch's sync key and the keys derived from it.
#[derive(Clone, PartialEq, Eq)]
pub struct EpochKeys {
    pub epoch: u32,
    pub sync_key: Key,
    /// HKDF(sync key) for the files' contents.
    pub content_key: Key,
}

impl std::fmt::Debug for EpochKeys {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "EpochKeys({})", self.epoch)
    }
}

impl EpochKeys {
    /// The keys of `epoch` from its sync key.
    pub fn derive(crypto: &dyn Crypto, epoch: u32, sync_key: Key) -> Self {
        let mut content_key = [0; 32];
        crypto.hkdf_sha256(&sync_key, &[], CONTENT_KEY_INFO, &mut content_key);
        EpochKeys {
            epoch,
            sync_key,
            content_key,
        }
    }

    /// A new epoch with a new random sync key: when a group starts, and whenever a device leaves
    /// or is removed.
    pub fn generate(crypto: &dyn Crypto, epoch: u32) -> Self {
        let mut sync_key = [0; 32];
        crypto.random(&mut sync_key);
        EpochKeys::derive(crypto, epoch, sync_key)
    }
}

/// A device's X25519 key pair. The public half goes in its device record.
#[derive(Clone, PartialEq, Eq)]
pub struct DeviceKey {
    pub private: Key,
    pub public: Key,
}

impl std::fmt::Debug for DeviceKey {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "DeviceKey({:02x?})", &self.public[..4])
    }
}

impl DeviceKey {
    pub fn generate(crypto: &dyn Crypto) -> Self {
        let mut private = [0; 32];
        crypto.random(&mut private);
        DeviceKey::from_private(crypto, private)
    }

    /// The key pair of a saved private key.
    pub fn from_private(crypto: &dyn Crypto, private: Key) -> Self {
        DeviceKey {
            public: crypto.x25519_public(&private),
            private,
        }
    }
}

/// Bytes [`seal`] adds to a message: the ephemeral public key and the tag.
pub const SEAL_OVERHEAD: usize = 32 + 16;

fn seal_key(crypto: &dyn Crypto, shared: &Key, ephemeral: &Key, recipient: &Key) -> Key {
    let mut key = [0; 32];
    crypto.hkdf_sha256(
        shared,
        &[&ephemeral[..], &recipient[..]].concat(),
        SEAL_INFO,
        &mut key,
    );
    key
}

/// Seals `plaintext` so only the holder of `recipient`'s private key can open it: X25519 with a
/// fresh ephemeral key, HKDF, ChaCha20-Poly1305. `aad` is authenticated, not sent. `None` when
/// `recipient` isn't a usable public key.
pub fn seal(crypto: &dyn Crypto, recipient: &Key, aad: &[u8], plaintext: &[u8]) -> Option<Vec<u8>> {
    let ephemeral = DeviceKey::generate(crypto);
    let shared = crypto.x25519(&ephemeral.private, recipient)?;
    let key = seal_key(crypto, &shared, &ephemeral.public, recipient);
    let mut out = ephemeral.public.to_vec();
    out.extend(crypto.aead_seal(&key, &ZERO_NONCE, aad, plaintext));
    Some(out)
}

/// Opens what [`seal`] made for `device`; `None` when it wasn't sealed to it or was changed.
pub fn open(crypto: &dyn Crypto, device: &DeviceKey, aad: &[u8], sealed: &[u8]) -> Option<Vec<u8>> {
    if sealed.len() < SEAL_OVERHEAD {
        return None;
    }
    let (ephemeral, body) = sealed.split_at(32);
    let ephemeral: Key = ephemeral.try_into().ok()?;
    let shared = crypto.x25519(&device.private, &ephemeral)?;
    let key = seal_key(crypto, &shared, &ephemeral, &device.public);
    crypto.aead_open(&key, &ZERO_NONCE, aad, body)
}

/// The key file's format version.
pub const KEY_FILE_VERSION: u8 = 2;
/// A key file's first byte. A sync file's first byte is its version, so the two never mix.
pub const KEY_FILE_MARK: u8 = b'K';
const KEY_FILE_HEADER: usize = 1 + 1 + 4;
const KEY_FILE_ENTRY: usize = 32 + SEAL_OVERHEAD;
const KEY_FILE_MAC: usize = 32;

/// Why a key file gave no keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyFileError {
    /// Not a key file, or cut short.
    Malformed,
    /// Made by a newer version.
    Version(u8),
    /// No entry is sealed to this device. From an authentic key file of a newer epoch: it was
    /// removed from the group.
    NotSealedToThisDevice,
}

/// The MAC of a key file's header and entries (`signed`), under a key HKDF derives from the
/// previous epoch's sync key. The MAC is HKDF too, with that key as its salt: HKDF's extract step
/// is HMAC-SHA256 keyed by the salt, so the result is a PRF of the key and the bytes, from the
/// one primitive every platform's `Crypto` already has.
fn key_file_mac(crypto: &dyn Crypto, previous: &EpochKeys, signed: &[u8]) -> Key {
    let mut mac_key = [0; 32];
    crypto.hkdf_sha256(&previous.sync_key, &[], KEY_FILE_MAC_INFO, &mut mac_key);
    let mut mac = [0; 32];
    crypto.hkdf_sha256(signed, &mac_key, KEY_FILE_MAC_INFO, &mut mac);
    mac
}

/// Epoch `keys.epoch`'s key file: its sync key sealed to each recipient (the group's devices and
/// the recovery key), then the MAC under `previous`, the epoch before it, whose keys the writer
/// holds. Entries carry no recipient's name; a device tries each. Recipients whose public key is
/// unusable are left out.
pub fn key_file(
    crypto: &dyn Crypto,
    previous: &EpochKeys,
    keys: &EpochKeys,
    recipients: &[Key],
) -> Vec<u8> {
    debug_assert_eq!(previous.epoch.checked_add(1), Some(keys.epoch));
    let mut out = vec![KEY_FILE_MARK, KEY_FILE_VERSION];
    out.extend(keys.epoch.to_be_bytes());
    let aad = out.clone();
    for recipient in recipients {
        if let Some(sealed) = seal(crypto, recipient, &aad, &keys.sync_key) {
            out.extend(sealed);
        }
    }
    let mac = key_file_mac(crypto, previous, &out);
    out.extend(mac);
    out
}

/// Whether `bytes` start like a key file (rather than a sync file).
pub fn is_key_file(bytes: &[u8]) -> bool {
    bytes.first() == Some(&KEY_FILE_MARK)
}

/// The epoch of a key file, without opening or authenticating it. A key file sealed to no one is
/// malformed: a group's key file always has at least the device that wrote it.
pub fn key_file_epoch(bytes: &[u8]) -> Result<u32, KeyFileError> {
    if bytes.len() < KEY_FILE_HEADER + KEY_FILE_MAC
        || !(bytes.len() - KEY_FILE_HEADER - KEY_FILE_MAC).is_multiple_of(KEY_FILE_ENTRY)
    {
        return Err(KeyFileError::Malformed);
    }
    if bytes[0] != KEY_FILE_MARK {
        return Err(KeyFileError::Malformed);
    }
    if bytes[1] != KEY_FILE_VERSION {
        return Err(KeyFileError::Version(bytes[1]));
    }
    if bytes.len() == KEY_FILE_HEADER + KEY_FILE_MAC {
        return Err(KeyFileError::Malformed);
    }
    Ok(u32::from_be_bytes(bytes[2..6].try_into().expect("4 bytes")))
}

/// Whether a key file was written by a holder of `previous`, the epoch before its own: its MAC
/// verifies under `previous`'s key, and nothing in it changed.
pub fn key_file_authentic(crypto: &dyn Crypto, previous: &EpochKeys, bytes: &[u8]) -> bool {
    let Ok(epoch) = key_file_epoch(bytes) else {
        return false;
    };
    if previous.epoch.checked_add(1) != Some(epoch) {
        return false;
    }
    let (signed, mac) = bytes.split_at(bytes.len() - KEY_FILE_MAC);
    let want = key_file_mac(crypto, previous, signed);
    // In constant time: how much of a forged MAC matches says nothing.
    want.iter().zip(mac).fold(0, |diff, (a, b)| diff | (a ^ b)) == 0
}

/// The epoch's keys from its key file, as `device` can open them. This doesn't authenticate the
/// file: check [`key_file_authentic`] before trusting what it says.
pub fn open_key_file(
    crypto: &dyn Crypto,
    device: &DeviceKey,
    bytes: &[u8],
) -> Result<EpochKeys, KeyFileError> {
    let epoch = key_file_epoch(bytes)?;
    let (aad, rest) = bytes.split_at(KEY_FILE_HEADER);
    let entries = &rest[..rest.len() - KEY_FILE_MAC];
    entries
        .chunks(KEY_FILE_ENTRY)
        .find_map(|entry| open(crypto, device, aad, entry))
        .and_then(|key| Key::try_from(key).ok())
        .map(|key| EpochKeys::derive(crypto, epoch, key))
        .ok_or(KeyFileError::NotSealedToThisDevice)
}

#[cfg(test)]
mod tests {
    use super::super::crypto::fake::FakeCrypto;
    use super::*;

    #[test]
    fn derived_keys_differ_from_each_other_and_per_sync_key() {
        let c = FakeCrypto::default();
        let a = EpochKeys::derive(&c, 1, [1; 32]);
        assert_ne!(a.content_key, a.sync_key);
        assert_eq!(a, EpochKeys::derive(&c, 1, [1; 32]));
        assert_ne!(a.content_key, EpochKeys::derive(&c, 1, [2; 32]).content_key);
        assert_eq!(format!("{a:?}"), "EpochKeys(1)");
    }

    #[test]
    fn generated_keys_are_new_each_time() {
        let c = FakeCrypto::default();
        let (a, b) = (EpochKeys::generate(&c, 3), EpochKeys::generate(&c, 3));
        assert_ne!(a.sync_key, b.sync_key);
        assert_eq!(a.epoch, 3);
        let (d, e) = (DeviceKey::generate(&c), DeviceKey::generate(&c));
        assert_ne!(d, e);
        assert_eq!(DeviceKey::from_private(&c, d.private), d);
        assert!(format!("{d:?}").starts_with("DeviceKey("));
    }

    #[test]
    fn sealed_messages_open_only_for_their_recipient() {
        let c = FakeCrypto::default();
        let (laptop, phone) = (DeviceKey::generate(&c), DeviceKey::generate(&c));
        let sealed = seal(&c, &phone.public, b"aad", b"secret").unwrap();
        assert_eq!(sealed.len(), 6 + SEAL_OVERHEAD);
        assert_eq!(open(&c, &phone, b"aad", &sealed).unwrap(), b"secret");
        assert!(open(&c, &laptop, b"aad", &sealed).is_none());
        assert!(open(&c, &phone, b"other", &sealed).is_none());
        assert!(open(&c, &phone, b"aad", &sealed[..SEAL_OVERHEAD - 1]).is_none());
        let mut ephemeral_zeroed = sealed.clone();
        ephemeral_zeroed[..32].fill(0);
        assert!(open(&c, &phone, b"aad", &ephemeral_zeroed).is_none());
        assert!(seal(&c, &[0; 32], b"aad", b"secret").is_none());
    }

    /// A key file of `keys`, written by a holder of the epoch before.
    fn file_of(c: &FakeCrypto, keys: &EpochKeys, recipients: &[Key]) -> (EpochKeys, Vec<u8>) {
        let previous = EpochKeys::generate(c, keys.epoch - 1);
        let file = key_file(c, &previous, keys, recipients);
        (previous, file)
    }

    #[test]
    fn a_key_file_opens_for_each_recipient_and_no_one_else() {
        let c = FakeCrypto::default();
        let keys = EpochKeys::generate(&c, 7);
        let devices: Vec<DeviceKey> = (0..3).map(|_| DeviceKey::generate(&c)).collect();
        let removed = DeviceKey::generate(&c);
        let (previous, file) = file_of(
            &c,
            &keys,
            &[
                devices[0].public,
                [0; 32],
                devices[1].public,
                devices[2].public,
            ],
        );
        assert_eq!(
            file.len(),
            KEY_FILE_HEADER + 3 * KEY_FILE_ENTRY + KEY_FILE_MAC
        );
        assert_eq!(file[1], 2);
        assert_eq!(key_file_epoch(&file), Ok(7));
        assert!(key_file_authentic(&c, &previous, &file));
        assert!(is_key_file(&file));
        assert!(!is_key_file(&[1, 0]));
        assert!(!is_key_file(&[]));
        let mut not_ours = file.clone();
        not_ours[0] = 1;
        assert_eq!(key_file_epoch(&not_ours), Err(KeyFileError::Malformed));
        for device in &devices {
            assert_eq!(open_key_file(&c, device, &file), Ok(keys.clone()));
        }
        assert_eq!(
            open_key_file(&c, &removed, &file),
            Err(KeyFileError::NotSealedToThisDevice)
        );
    }

    #[test]
    fn a_key_file_is_authentic_only_under_the_epoch_before_it() {
        let c = FakeCrypto::default();
        let device = DeviceKey::generate(&c);
        let keys = EpochKeys::generate(&c, 3);
        let (previous, file) = file_of(&c, &keys, &[device.public]);
        assert!(key_file_authentic(&c, &previous, &file));
        // Another key of the same epoch, the key file's own epoch, or an older one: no.
        assert!(!key_file_authentic(&c, &EpochKeys::generate(&c, 2), &file));
        assert!(!key_file_authentic(&c, &keys, &file));
        let same_key_older = EpochKeys::derive(&c, 1, previous.sync_key);
        assert!(!key_file_authentic(&c, &same_key_older, &file));
        // Nor anything malformed, or a previous epoch with no next one.
        assert!(!key_file_authentic(&c, &previous, &file[..file.len() - 1]));
        let last = EpochKeys::generate(&c, u32::MAX);
        assert!(!key_file_authentic(&c, &last, &file));
    }

    #[test]
    fn a_tampered_byte_anywhere_fails_the_mac() {
        let c = FakeCrypto::default();
        let device = DeviceKey::generate(&c);
        let (previous, file) = file_of(
            &c,
            &EpochKeys::generate(&c, 2),
            &[device.public, DeviceKey::generate(&c).public],
        );
        for at in 0..file.len() {
            let mut tampered = file.clone();
            tampered[at] ^= 1;
            assert!(!key_file_authentic(&c, &previous, &tampered), "byte {at}");
        }
        // An entry taken out, or one added from another file of the epoch.
        let mut cut = file.clone();
        cut.drain(KEY_FILE_HEADER..KEY_FILE_HEADER + KEY_FILE_ENTRY);
        assert_eq!(key_file_epoch(&cut), Ok(2));
        assert!(!key_file_authentic(&c, &previous, &cut));
        let mut added = file.clone();
        let entry = file[KEY_FILE_HEADER..KEY_FILE_HEADER + KEY_FILE_ENTRY].to_vec();
        added.splice(KEY_FILE_HEADER..KEY_FILE_HEADER, entry);
        assert!(!key_file_authentic(&c, &previous, &added));
    }

    #[test]
    fn a_key_file_moved_to_another_epoch_does_not_open() {
        let c = FakeCrypto::default();
        let device = DeviceKey::generate(&c);
        let (previous, mut file) = file_of(&c, &EpochKeys::generate(&c, 2), &[device.public]);
        file[5] = 3;
        assert_eq!(
            open_key_file(&c, &device, &file),
            Err(KeyFileError::NotSealedToThisDevice)
        );
        assert!(!key_file_authentic(&c, &previous, &file));
    }

    #[test]
    fn malformed_and_other_version_key_files_are_refused() {
        let c = FakeCrypto::default();
        let device = DeviceKey::generate(&c);
        let with_mac = |head: &[u8], entries: usize| {
            let mut v = head.to_vec();
            v.resize(head.len() + entries * KEY_FILE_ENTRY + KEY_FILE_MAC, 0);
            v
        };
        assert_eq!(
            key_file_epoch(&[b'K', 2, 0, 0]),
            Err(KeyFileError::Malformed)
        );
        let mut one_over = with_mac(&[b'K', 2, 0, 0, 0, 1], 1);
        one_over.push(9);
        assert_eq!(key_file_epoch(&one_over), Err(KeyFileError::Malformed));
        // Without its MAC, a file of the right length is cut short.
        let mut no_mac = with_mac(&[b'K', 2, 0, 0, 0, 1], 1);
        no_mac.truncate(KEY_FILE_HEADER + KEY_FILE_ENTRY);
        assert_eq!(key_file_epoch(&no_mac), Err(KeyFileError::Malformed));
        // The first version, which had no MAC, and a newer one.
        assert_eq!(
            key_file_epoch(&with_mac(&[b'K', 1, 0, 0, 0, 1], 1)),
            Err(KeyFileError::Version(1))
        );
        assert_eq!(
            open_key_file(&c, &device, &with_mac(&[b'K', 9, 0, 0, 0, 1], 1)),
            Err(KeyFileError::Version(9))
        );
    }

    #[test]
    fn a_key_file_sealed_to_no_one_is_malformed() {
        // Bytes from anyone who can write a file must not tell every device it was removed.
        let c = FakeCrypto::default();
        let device = DeviceKey::generate(&c);
        let mut empty = vec![b'K', 2, 0, 0, 0, 9];
        empty.resize(KEY_FILE_HEADER + KEY_FILE_MAC, 0);
        assert_eq!(key_file_epoch(&empty), Err(KeyFileError::Malformed));
        assert_eq!(
            open_key_file(&c, &device, &empty),
            Err(KeyFileError::Malformed)
        );
        // Nor one whose every recipient was unusable.
        let (_, none) = file_of(&c, &EpochKeys::generate(&c, 9), &[[0; 32]]);
        assert_eq!(key_file_epoch(&none), Err(KeyFileError::Malformed));
    }
}

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Sync's keys (docs/design.md §8.5): each epoch's sync key and what derives from it, the
//! devices' X25519 keys, sealing a message to one device, and the epoch's key file, which holds
//! the sync key sealed to each device of the group.
//!
//! The labels below are part of the format: changing one makes every existing group unreadable.

use super::crypto::{Crypto, Key};

const CONTENT_KEY_INFO: &[u8] = b"little-browser sync content key";
const SEAL_INFO: &[u8] = b"little-browser sync seal";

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
pub const KEY_FILE_VERSION: u8 = 1;
/// A key file's first byte. A sync file's first byte is its version, so the two never mix.
pub const KEY_FILE_MARK: u8 = b'K';
const KEY_FILE_HEADER: usize = 1 + 1 + 4;
const KEY_FILE_ENTRY: usize = 32 + SEAL_OVERHEAD;

/// Why a key file gave no keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyFileError {
    /// Not a key file, or cut short.
    Malformed,
    /// Made by a newer version.
    Version(u8),
    /// No entry is sealed to this device: it was removed from the group.
    NotSealedToThisDevice,
}

/// The epoch's key file: its sync key sealed to each recipient (the group's devices and the
/// recovery key). Entries carry no recipient's name; a device tries each. Recipients whose
/// public key is unusable are left out.
pub fn key_file(crypto: &dyn Crypto, keys: &EpochKeys, recipients: &[Key]) -> Vec<u8> {
    let mut out = vec![KEY_FILE_MARK, KEY_FILE_VERSION];
    out.extend(keys.epoch.to_be_bytes());
    let aad = out.clone();
    for recipient in recipients {
        if let Some(sealed) = seal(crypto, recipient, &aad, &keys.sync_key) {
            out.extend(sealed);
        }
    }
    out
}

/// Whether `bytes` start like a key file (rather than a sync file).
pub fn is_key_file(bytes: &[u8]) -> bool {
    bytes.first() == Some(&KEY_FILE_MARK)
}

/// The epoch of a key file, without opening it.
pub fn key_file_epoch(bytes: &[u8]) -> Result<u32, KeyFileError> {
    if bytes.len() < KEY_FILE_HEADER
        || !(bytes.len() - KEY_FILE_HEADER).is_multiple_of(KEY_FILE_ENTRY)
    {
        return Err(KeyFileError::Malformed);
    }
    if bytes[0] != KEY_FILE_MARK {
        return Err(KeyFileError::Malformed);
    }
    if bytes[1] != KEY_FILE_VERSION {
        return Err(KeyFileError::Version(bytes[1]));
    }
    Ok(u32::from_be_bytes(bytes[2..6].try_into().expect("4 bytes")))
}

/// The epoch's keys from its key file, as `device` can open them.
pub fn open_key_file(
    crypto: &dyn Crypto,
    device: &DeviceKey,
    bytes: &[u8],
) -> Result<EpochKeys, KeyFileError> {
    let epoch = key_file_epoch(bytes)?;
    let (aad, entries) = bytes.split_at(KEY_FILE_HEADER);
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

    #[test]
    fn a_key_file_opens_for_each_recipient_and_no_one_else() {
        let c = FakeCrypto::default();
        let keys = EpochKeys::generate(&c, 7);
        let devices: Vec<DeviceKey> = (0..3).map(|_| DeviceKey::generate(&c)).collect();
        let removed = DeviceKey::generate(&c);
        let file = key_file(
            &c,
            &keys,
            &[
                devices[0].public,
                [0; 32],
                devices[1].public,
                devices[2].public,
            ],
        );
        assert_eq!(file.len(), KEY_FILE_HEADER + 3 * KEY_FILE_ENTRY);
        assert_eq!(key_file_epoch(&file), Ok(7));
        assert!(is_key_file(&file));
        assert!(!is_key_file(&[1, 0]));
        assert!(!is_key_file(&[]));
        assert_eq!(
            key_file_epoch(&[1, 1, 0, 0, 0, 7]),
            Err(KeyFileError::Malformed)
        );
        for device in &devices {
            assert_eq!(open_key_file(&c, device, &file), Ok(keys.clone()));
        }
        assert_eq!(
            open_key_file(&c, &removed, &file),
            Err(KeyFileError::NotSealedToThisDevice)
        );
    }

    #[test]
    fn a_key_file_moved_to_another_epoch_does_not_open() {
        let c = FakeCrypto::default();
        let device = DeviceKey::generate(&c);
        let mut file = key_file(&c, &EpochKeys::generate(&c, 1), &[device.public]);
        file[5] = 2;
        assert_eq!(
            open_key_file(&c, &device, &file),
            Err(KeyFileError::NotSealedToThisDevice)
        );
    }

    #[test]
    fn malformed_and_newer_key_files_are_refused() {
        let c = FakeCrypto::default();
        let device = DeviceKey::generate(&c);
        assert_eq!(
            key_file_epoch(&[b'K', 1, 0, 0]),
            Err(KeyFileError::Malformed)
        );
        assert_eq!(
            key_file_epoch(&[b'K', 1, 0, 0, 0, 1, 9]),
            Err(KeyFileError::Malformed)
        );
        assert_eq!(
            key_file_epoch(&[b'K', 2, 0, 0, 0, 1]),
            Err(KeyFileError::Version(2))
        );
        assert_eq!(
            open_key_file(&c, &device, &[b'K', 1, 0, 0, 0, 1]),
            Err(KeyFileError::NotSealedToThisDevice)
        );
        assert_eq!(
            open_key_file(&c, &device, &[b'K', 9, 0, 0, 0, 1]),
            Err(KeyFileError::Version(9))
        );
    }
}

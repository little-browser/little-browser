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
//! **Key files say who wrote them and to whom (version 3).** The MAC only shows that the writer
//! held epoch N − 1's key, which the device being removed holds too. So each entry is also
//! sealed by the writer's own device key, named in the header, and the file lists every
//! recipient, sealed under the new key: a recipient knows which device made the key and who else
//! has it. The engine takes a second key file for an epoch only from a device the first one
//! went to, and only when it goes to no one the first one left out, so a removed device can't
//! hand the group a key of its own (`engine`'s `received_keys`).
//!
//! **Key files say what their writer knew (version 4).** A device left out of an epoch's key file
//! was removed only if the writer knew of it. Where the key file landed on the route doesn't say
//! that: a writer that chose its recipients, then uploaded after a new device's record went up,
//! didn't know of the new device. So the header also has the cursor up to which the writer had
//! read the route, under the MAC: a device whose record came up to there and that the file left
//! out was removed; one whose record came later waits for its key from the device that let it in.
//! It also tells every device of the epoch before which key it carries, by its id, and whom it
//! goes to, sealed under that epoch's key: two devices may start an epoch at once, and each
//! device, whether or not a key file goes to it, then knows which one the group goes by
//! (`keyring` module). A version 3 file tells only those it goes to.
//!
//! **Every device of the epoch before finds the same in a key file (version 5).** In version 4 only
//! the recipient of an entry can tell that it doesn't hold the key, so a stolen device could give
//! some devices a key and others rubbish, and they would go by different keys. In version 5 each
//! entry derives from the key itself, so every device that has the key can tell whom the file
//! cheats ([`cheated_in`]), and the file is malformed only by what all of them see. The writer
//! shows who it is by a tag for each recipient instead ([`KeyFile::proven`]).
//!
//! The labels below are part of the format: changing one makes every existing group unreadable.

use super::crypto::{Crypto, Key};

const CONTENT_KEY_INFO: &[u8] = b"little-browser sync content key";
const KEY_ID_INFO: &[u8] = b"little-browser sync key id";
const SEAL_INFO: &[u8] = b"little-browser sync seal";
const KEY_FILE_MAC_INFO: &[u8] = b"little-browser sync key file mac";
const ENTRY_INFO: &[u8] = b"little-browser sync key file entry";
const LIST_INFO: &[u8] = b"little-browser sync key file recipients";
const NAMED_INFO: &[u8] = b"little-browser sync key file key id";
const EPHEMERAL_INFO: &[u8] = b"little-browser sync key file ephemeral key";
const WRITER_INFO: &[u8] = b"little-browser sync key file writer";

/// Every message is under a key of its own, so the nonce can always be zero.
pub(crate) const ZERO_NONCE: [u8; 12] = [0; 12];

/// An epoch's sync key and the keys derived from it.
#[derive(Clone, PartialEq, Eq)]
pub struct EpochKeys {
    pub epoch: u32,
    pub sync_key: Key,
    /// HKDF(sync key) for the files' contents.
    pub content_key: Key,
    /// HKDF(sync key) to name the key where the key itself must not be: in the state this device
    /// saves outside the keychain, and in a key file, for the devices it isn't sealed to.
    pub id: Key,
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
        let mut id = [0; 32];
        // With the epoch: a key made again from an older epoch's sync key is another key.
        crypto.hkdf_sha256(&sync_key, &epoch.to_be_bytes(), KEY_ID_INFO, &mut id);
        EpochKeys {
            epoch,
            sync_key,
            content_key,
            id,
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

/// The key file's format version: version 4 with a random salt in the header, entries that every
/// device with the key can check, and a tag for each recipient that shows it who wrote the file.
pub const KEY_FILE_VERSION: u8 = 5;
/// The version before: version 3, with the route's cursor up to which its writer had
/// read when it chose the recipients in the header too, so a device left out can tell whether
/// the writer knew of it (removed) or not yet (let in meanwhile, its key to come). The key's id
/// is in it as well, sealed under the epoch before, and the list of recipients opens with that.
/// Written while a device of the group doesn't read version 5, and always to seal a key again to
/// single devices; read until the group's key files go to version 5.
pub const KEY_FILE_V4: u8 = 4;
/// The version before that: the writer's public key in the header, each entry sealed by the
/// writer's device key as well as an ephemeral one, and the list of recipients. Written while a
/// device of the group doesn't read version 4, and read until the group's key files go to version
/// 5.
pub const KEY_FILE_V3: u8 = 3;
/// The oldest version: entries sealed by an ephemeral key only, no writer and no list.
/// Written while a device of the group doesn't read version 3, and read until the group's key
/// files go to version 3.
pub const LEGACY_KEY_FILE_VERSION: u8 = 2;
/// A key file's first byte. A sync file's first byte is its version, so the two never mix.
pub const KEY_FILE_MARK: u8 = b'K';
const KEY_FILE_HEADER: usize = 1 + 1 + 4;
const KEY_FILE_HEADER_V3: usize = KEY_FILE_HEADER + 32;
const KEY_FILE_HEADER_V4: usize = KEY_FILE_HEADER_V3 + 8;
/// With the salt.
const KEY_FILE_HEADER_V5: usize = KEY_FILE_HEADER_V4 + 32;
const KEY_FILE_ENTRY: usize = 32 + SEAL_OVERHEAD;
/// Each recipient's public key in the list, and the list's tag once.
const KEY_FILE_LISTED: usize = 32;
const KEY_FILE_LIST_TAG: usize = 16;
/// The key's id, sealed, from version 4.
const KEY_FILE_NAMED: usize = 32 + 16;
/// Each recipient's tag, from version 5.
const KEY_FILE_WRITER_TAG: usize = 32;
const KEY_FILE_MAC: usize = 32;

/// Why a key file gave no keys.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum KeyFileError {
    /// Not a key file, or cut short.
    Malformed,
    /// Made by a newer version.
    Version(u8),
    /// No entry is sealed to this device.
    NotSealedToThisDevice,
}

/// What a key file says to one device.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeyFile {
    pub epoch: u32,
    /// The epoch's keys, when the file is sealed to this device.
    pub keys: Option<EpochKeys>,
    /// The id of the key it carries ([`EpochKeys::id`]). `None` when it isn't sealed to this
    /// device and is from before version 4.
    pub id: Option<Key>,
    /// From version 3: the device that wrote it (its public key), which sealed every entry.
    pub writer: Option<Key>,
    /// The public keys it went to, in the file's order: from version 3 when it is sealed to this
    /// device, from version 4 always.
    pub recipients: Option<Vec<Key>>,
    /// From version 4: the cursor up to which its writer had read the route
    /// ([`key_file_read_to`]).
    pub read_to: Option<u64>,
    /// It is of version 5 or later: whether it counts, every device of the epoch before finds out
    /// alike (`keyring` module). It may name this device among its recipients and not give it the
    /// key.
    pub firm: bool,
    /// Whether the device it names as its writer wrote it, as far as a recipient can tell.
    pub proven: bool,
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

/// The key of a version 3 entry: X25519 of the ephemeral key and of the writer's device key,
/// each with the recipient's, so only the writer (or the recipient itself) can make it.
fn entry_key(
    crypto: &dyn Crypto,
    ephemeral_shared: &Key,
    writer_shared: &Key,
    ephemeral: &Key,
    recipient: &Key,
    writer: &Key,
) -> Key {
    let mut key = [0; 32];
    crypto.hkdf_sha256(
        &[&ephemeral_shared[..], &writer_shared[..]].concat(),
        &[&ephemeral[..], &recipient[..], &writer[..]].concat(),
        ENTRY_INFO,
        &mut key,
    );
    key
}

/// The key the list of recipients of a version 3 file is sealed under, from the file's sync key:
/// only a recipient reads it, and no one can make one for a key they don't have.
fn list_key(crypto: &dyn Crypto, sync_key: &Key) -> Key {
    let mut key = [0; 32];
    crypto.hkdf_sha256(sync_key, &[], LIST_INFO, &mut key);
    key
}

/// A key only a version 4 key file has: from `from`, for `info`, and the file's first ephemeral key,
/// which no other file has, so nothing is ever sealed twice under one key.
fn file_key(crypto: &dyn Crypto, from: &Key, entries: &[u8], info: &[u8]) -> Key {
    let mut key = [0; 32];
    crypto.hkdf_sha256(from, &entries[..entries.len().min(32)], info, &mut key);
    key
}

/// An entry of a version 5 file whose header is `header`: `keys`' sync key sealed to `recipient` by
/// an ephemeral key that comes from both and the header, so every device with the key makes the
/// same one. `None` when `recipient` isn't a usable public key.
pub(super) fn entry_for(
    crypto: &dyn Crypto,
    keys: &EpochKeys,
    header: &[u8],
    recipient: &Key,
) -> Option<Vec<u8>> {
    let mut private = [0; 32];
    let of = [header, &recipient[..]].concat();
    crypto.hkdf_sha256(&keys.sync_key, &of, EPHEMERAL_INFO, &mut private);
    let shared = crypto.x25519(&private, recipient)?;
    let ephemeral = crypto.x25519_public(&private);
    let key = seal_key(crypto, &shared, &ephemeral, recipient);
    let mut out = ephemeral.to_vec();
    out.extend(crypto.aead_seal(&key, &ZERO_NONCE, header, &keys.sync_key));
    Some(out)
}

/// The tag in a version 5 file that shows `recipient` that `writer` wrote `body`, everything in the
/// file before the tags: only the two of them can make it, `shared` being the X25519 of one's
/// private key and the other's public one.
fn writer_tag(
    crypto: &dyn Crypto,
    shared: &Key,
    writer: &Key,
    recipient: &Key,
    body: &[u8],
) -> Key {
    let (mut key, mut tag) = ([0; 32], [0; 32]);
    let both = [&writer[..], &recipient[..]].concat();
    crypto.hkdf_sha256(shared, &both, WRITER_INFO, &mut key);
    crypto.hkdf_sha256(body, &key, WRITER_INFO, &mut tag);
    tag
}

/// Epoch `keys.epoch`'s key file, written by `writer` once it had read the route up to cursor
/// `read_to`: its sync key sealed to each recipient (the group's devices and the recovery key), the
/// key's id sealed under `previous`, the epoch before it, whose keys the writer holds, the list of
/// recipients sealed under the id, in the order of the entries, a tag for each of them that shows
/// who wrote it, then the MAC under `previous`. Recipients whose public key is unusable are left
/// out.
pub fn key_file(
    crypto: &dyn Crypto,
    previous: &EpochKeys,
    keys: &EpochKeys,
    writer: &DeviceKey,
    recipients: &[Key],
    read_to: u64,
) -> Vec<u8> {
    let entry = |header: &[u8], to: &Key| entry_for(crypto, keys, header, to);
    key_file_with(crypto, previous, keys, writer, recipients, read_to, entry)
}

/// [`key_file`] with the entries that `entry` makes.
pub(super) fn key_file_with(
    crypto: &dyn Crypto,
    previous: &EpochKeys,
    keys: &EpochKeys,
    writer: &DeviceKey,
    recipients: &[Key],
    read_to: u64,
    entry: impl Fn(&[u8], &Key) -> Option<Vec<u8>>,
) -> Vec<u8> {
    debug_assert_eq!(previous.epoch.checked_add(1), Some(keys.epoch));
    let mut out = vec![KEY_FILE_MARK, KEY_FILE_VERSION];
    out.extend(keys.epoch.to_be_bytes());
    out.extend(writer.public);
    out.extend(read_to.to_be_bytes());
    // Two files of one key would otherwise seal their lists alike.
    let mut salt = [0; 32];
    crypto.random(&mut salt);
    out.extend(salt);
    let header = out.clone();
    let mut listed: Vec<(Key, Key)> = Vec::new();
    for to in recipients {
        let again = listed.iter().any(|(listed, _)| listed == to);
        let sealed = crypto
            .x25519(&writer.private, to)
            .and_then(|shared| Some((entry(&header, to)?, shared)));
        if let Some((sealed, shared)) = sealed.filter(|_| !again) {
            out.extend(sealed);
            listed.push((*to, shared));
        }
    }
    let entries = out[header.len()..].to_vec();
    let named = file_key(crypto, &previous.sync_key, &entries, NAMED_INFO);
    out.extend(crypto.aead_seal(&named, &ZERO_NONCE, &header, &keys.id));
    let list: Vec<u8> = listed.iter().flat_map(|(to, _)| *to).collect();
    let list_key = file_key(crypto, &keys.id, &entries, LIST_INFO);
    out.extend(crypto.aead_seal(&list_key, &ZERO_NONCE, &header, &list));
    let body = out.clone();
    for (to, shared) in &listed {
        out.extend(writer_tag(crypto, shared, &writer.public, to, &body));
    }
    let mac = key_file_mac(crypto, previous, &out);
    out.extend(mac);
    out
}

/// The parts of a version 5 file.
struct Parts<'a> {
    header: &'a [u8],
    entries: &'a [u8],
    named: &'a [u8],
    list: &'a [u8],
    /// Everything before the tags.
    body: &'a [u8],
    tags: &'a [u8],
}

/// `None` when `bytes` aren't a file of version 5.
fn parts(bytes: &[u8]) -> Option<Parts<'_>> {
    let (version, header, count) = shape(bytes).ok()?;
    if version != KEY_FILE_VERSION {
        return None;
    }
    let tagged = bytes.len() - KEY_FILE_MAC;
    let (body, tags) = bytes[..tagged].split_at(tagged - count * KEY_FILE_WRITER_TAG);
    let (header, rest) = body.split_at(header);
    let (entries, rest) = rest.split_at(count * KEY_FILE_ENTRY);
    let (named, list) = rest.split_at(KEY_FILE_NAMED);
    Some(Parts {
        header,
        entries,
        named,
        list,
        body,
        tags,
    })
}

impl Parts<'_> {
    /// Whom the file goes to, as every device that knows the key's `id` reads it. `None` when it
    /// lists another number of devices than it has entries, or one twice.
    fn recipients(&self, crypto: &dyn Crypto, id: &Key) -> Option<Vec<Key>> {
        let key = file_key(crypto, id, self.entries, LIST_INFO);
        let listed = crypto.aead_open(&key, &ZERO_NONCE, self.header, self.list)?;
        let to: Vec<Key> = listed
            .chunks(KEY_FILE_LISTED)
            .map(|k| k.try_into().expect("32 bytes each"))
            .collect();
        let each: std::collections::BTreeSet<&Key> = to.iter().collect();
        (each.len() == to.len()).then_some(to)
    }

    /// The keys in the entry at `index`, which is sealed to `device`.
    fn open(
        &self,
        crypto: &dyn Crypto,
        device: &DeviceKey,
        epoch: u32,
        index: usize,
    ) -> Option<EpochKeys> {
        let entry = self.entries.chunks(KEY_FILE_ENTRY).nth(index)?;
        let opened = open(crypto, device, self.header, entry)?;
        Some(EpochKeys::derive(crypto, epoch, opened.try_into().ok()?))
    }
}

/// The recipients that a key file of version 5 doesn't give the key, though it says that it went to
/// them: by `keys`, the key it carries, of which every entry can be made again. None in a file of
/// another version, which only the recipient itself can tell.
pub fn cheated_in(crypto: &dyn Crypto, keys: &EpochKeys, bytes: &[u8]) -> Vec<Key> {
    let Some(parts) = parts(bytes) else {
        return Vec::new();
    };
    let to = parts.recipients(crypto, &keys.id).unwrap_or_default();
    let entries = parts.entries.chunks(KEY_FILE_ENTRY);
    let wrong = to.iter().zip(entries).filter(|(to, entry)| {
        let right = entry_for(crypto, keys, parts.header, to);
        right.as_deref() != Some(*entry)
    });
    wrong.map(|(to, _)| *to).collect()
}

/// [`read_key_file`] for one of version 5. Only what every device of the epoch before finds alike
/// makes it malformed: never what is sealed to `device`.
fn read_firm(
    crypto: &dyn Crypto,
    device: &DeviceKey,
    previous: Option<&EpochKeys>,
    bytes: &[u8],
) -> Result<KeyFile, KeyFileError> {
    let epoch = key_file_epoch(bytes)?;
    let parts = parts(bytes).ok_or(KeyFileError::Malformed)?;
    let writer = parts.header[KEY_FILE_HEADER..KEY_FILE_HEADER_V3]
        .try_into()
        .expect("32 bytes");
    let mut file = KeyFile {
        epoch,
        keys: None,
        id: None,
        writer: Some(writer),
        recipients: None,
        read_to: key_file_read_to(bytes)?,
        firm: true,
        proven: true,
    };
    let id = match previous {
        Some(previous) => {
            let key = file_key(crypto, &previous.sync_key, parts.entries, NAMED_INFO);
            let id = crypto.aead_open(&key, &ZERO_NONCE, parts.header, parts.named);
            let id = id.and_then(|id| Key::try_from(id).ok());
            id.ok_or(KeyFileError::Malformed)?
        }
        // Without the epoch before, by the key itself.
        None => {
            let count = parts.entries.len() / KEY_FILE_ENTRY;
            let mut opened = (0..count).filter_map(|i| parts.open(crypto, device, epoch, i));
            // The one the list opens with: the writer may have sealed others to it.
            match opened.find(|keys| parts.recipients(crypto, &keys.id).is_some()) {
                Some(keys) => keys.id,
                None => return Ok(file),
            }
        }
    };
    let to = parts
        .recipients(crypto, &id)
        .filter(|to| to.contains(&writer))
        .ok_or(KeyFileError::Malformed)?;
    if let Some(index) = to.iter().position(|to| *to == device.public) {
        let keys = parts.open(crypto, device, epoch, index);
        file.keys = keys.filter(|keys| keys.id == id);
        let shared = crypto.x25519(&device.private, &writer);
        let tag = shared.map(|s| writer_tag(crypto, &s, &writer, &device.public, parts.body));
        let theirs = parts.tags.chunks(KEY_FILE_WRITER_TAG).nth(index);
        file.proven = tag.as_ref().map(|tag| &tag[..]) == theirs;
    }
    file.id = Some(id);
    file.recipients = Some(to);
    Ok(file)
}

/// Epoch `keys.epoch`'s key file of version 4 ([`KEY_FILE_V4`]), written by `writer` once it had
/// read the route up to cursor `read_to`: its sync key sealed to each recipient (the group's
/// devices and the recovery key) by an ephemeral key and the writer's own, the key's id sealed
/// under `previous`, the epoch before it, whose keys the writer holds, the list of recipients
/// sealed under the id, then the MAC under `previous`, which covers `read_to` with the rest of the
/// header. Entries carry no recipient's name; a device tries each. Recipients whose public key is
/// unusable are left out of both.
pub fn key_file_v4(
    crypto: &dyn Crypto,
    previous: &EpochKeys,
    keys: &EpochKeys,
    writer: &DeviceKey,
    recipients: &[Key],
    read_to: u64,
) -> Vec<u8> {
    write_key_file(crypto, previous, keys, writer, recipients, Some(read_to))
}

/// [`key_file_v4`] in version 3 ([`KEY_FILE_V3`]), without `read_to`, for a group with a device
/// that doesn't read version 4.
pub fn key_file_v3(
    crypto: &dyn Crypto,
    previous: &EpochKeys,
    keys: &EpochKeys,
    writer: &DeviceKey,
    recipients: &[Key],
) -> Vec<u8> {
    write_key_file(crypto, previous, keys, writer, recipients, None)
}

fn write_key_file(
    crypto: &dyn Crypto,
    previous: &EpochKeys,
    keys: &EpochKeys,
    writer: &DeviceKey,
    recipients: &[Key],
    read_to: Option<u64>,
) -> Vec<u8> {
    debug_assert_eq!(previous.epoch.checked_add(1), Some(keys.epoch));
    let version = if read_to.is_some() {
        KEY_FILE_V4
    } else {
        KEY_FILE_V3
    };
    let mut out = vec![KEY_FILE_MARK, version];
    out.extend(keys.epoch.to_be_bytes());
    out.extend(writer.public);
    if let Some(read_to) = read_to {
        out.extend(read_to.to_be_bytes());
    }
    let aad = out.clone();
    let mut listed = Vec::new();
    for recipient in recipients {
        let ephemeral = DeviceKey::generate(crypto);
        let shared = (
            crypto.x25519(&ephemeral.private, recipient),
            crypto.x25519(&writer.private, recipient),
        );
        let (Some(ephemeral_shared), Some(writer_shared)) = shared else {
            continue;
        };
        let key = entry_key(
            crypto,
            &ephemeral_shared,
            &writer_shared,
            &ephemeral.public,
            recipient,
            &writer.public,
        );
        out.extend(ephemeral.public);
        out.extend(crypto.aead_seal(&key, &ZERO_NONCE, &aad, &keys.sync_key));
        listed.extend(recipient);
    }
    let list_key = if read_to.is_some() {
        let entries = out[aad.len()..].to_vec();
        let named = file_key(crypto, &previous.sync_key, &entries, NAMED_INFO);
        out.extend(crypto.aead_seal(&named, &ZERO_NONCE, &aad, &keys.id));
        file_key(crypto, &keys.id, &entries, LIST_INFO)
    } else {
        list_key(crypto, &keys.sync_key)
    };
    out.extend(crypto.aead_seal(&list_key, &ZERO_NONCE, &aad, &listed));
    let mac = key_file_mac(crypto, previous, &out);
    out.extend(mac);
    out
}

/// Epoch `keys.epoch`'s key file of version 2 ([`LEGACY_KEY_FILE_VERSION`]), for a group with a
/// device that doesn't read version 3: its sync key sealed to each recipient by an ephemeral key
/// only, then the MAC under `previous`.
pub fn legacy_key_file(
    crypto: &dyn Crypto,
    previous: &EpochKeys,
    keys: &EpochKeys,
    recipients: &[Key],
) -> Vec<u8> {
    debug_assert_eq!(previous.epoch.checked_add(1), Some(keys.epoch));
    let mut out = vec![KEY_FILE_MARK, LEGACY_KEY_FILE_VERSION];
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

/// A key file's version, its header's length and how many entries it has, checking only its
/// shape. A key file sealed to no one is malformed: a group's key file always has at least the
/// device that wrote it.
fn shape(bytes: &[u8]) -> Result<(u8, usize, usize), KeyFileError> {
    if bytes.len() < KEY_FILE_HEADER + KEY_FILE_MAC || bytes[0] != KEY_FILE_MARK {
        return Err(KeyFileError::Malformed);
    }
    let (header, per_entry, fixed) = match bytes[1] {
        LEGACY_KEY_FILE_VERSION => (KEY_FILE_HEADER, KEY_FILE_ENTRY, KEY_FILE_MAC),
        KEY_FILE_V3 => (
            KEY_FILE_HEADER_V3,
            KEY_FILE_ENTRY + KEY_FILE_LISTED,
            KEY_FILE_LIST_TAG + KEY_FILE_MAC,
        ),
        KEY_FILE_V4 => (
            KEY_FILE_HEADER_V4,
            KEY_FILE_ENTRY + KEY_FILE_LISTED,
            KEY_FILE_NAMED + KEY_FILE_LIST_TAG + KEY_FILE_MAC,
        ),
        KEY_FILE_VERSION => (
            KEY_FILE_HEADER_V5,
            KEY_FILE_ENTRY + KEY_FILE_LISTED + KEY_FILE_WRITER_TAG,
            KEY_FILE_NAMED + KEY_FILE_LIST_TAG + KEY_FILE_MAC,
        ),
        other => return Err(KeyFileError::Version(other)),
    };
    let body = bytes
        .len()
        .checked_sub(header + fixed)
        .ok_or(KeyFileError::Malformed)?;
    if body == 0 || !body.is_multiple_of(per_entry) {
        return Err(KeyFileError::Malformed);
    }
    Ok((bytes[1], header, body / per_entry))
}

/// The epoch of a key file, without opening or authenticating it.
pub fn key_file_epoch(bytes: &[u8]) -> Result<u32, KeyFileError> {
    shape(bytes)?;
    Ok(u32::from_be_bytes(bytes[2..6].try_into().expect("4 bytes")))
}

/// A key file's version, once its shape is right.
pub fn key_file_version(bytes: &[u8]) -> Result<u8, KeyFileError> {
    shape(bytes).map(|(version, _, _)| version)
}

/// From a key file of version 4 or later, the route's cursor up to which its writer had read when
/// it wrote it: every device whose record came up to there was known to it. `None` for an earlier
/// version. Readable by every device, recipient or not; check [`key_file_authentic`] before
/// trusting it.
pub fn key_file_read_to(bytes: &[u8]) -> Result<Option<u64>, KeyFileError> {
    let (version, _, _) = shape(bytes)?;
    Ok((version >= KEY_FILE_V4).then(|| {
        u64::from_be_bytes(
            bytes[KEY_FILE_HEADER_V3..KEY_FILE_HEADER_V4]
                .try_into()
                .expect("8 bytes"),
        )
    }))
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
    let file = read_key_file(crypto, device, None, bytes)?;
    file.keys.ok_or(KeyFileError::NotSealedToThisDevice)
}

/// What a key file says to `device`, which has the keys of `previous`, the epoch before, when they
/// are given: its epoch's keys if it is sealed to it, who wrote it and, as far as this device can
/// tell, whom it went to ([`KeyFile`]). An entry opens only when the writer named in the header
/// sealed it. A file that names `device` among those it goes to and isn't sealed to it, or the
/// other way round, is malformed. This doesn't authenticate the file under the epoch before:
/// check [`key_file_authentic`] too.
pub fn read_key_file(
    crypto: &dyn Crypto,
    device: &DeviceKey,
    previous: Option<&EpochKeys>,
    bytes: &[u8],
) -> Result<KeyFile, KeyFileError> {
    let epoch = key_file_epoch(bytes)?;
    let (version, header, count) = shape(bytes)?;
    if version == KEY_FILE_VERSION {
        return read_firm(crypto, device, previous, bytes);
    }
    let (aad, rest) = bytes.split_at(header);
    let (entries, after) = rest[..rest.len() - KEY_FILE_MAC].split_at(count * KEY_FILE_ENTRY);
    let derive = |opened: Vec<u8>| Some(EpochKeys::derive(crypto, epoch, opened.try_into().ok()?));
    if version == LEGACY_KEY_FILE_VERSION {
        let mut entries = entries.chunks(KEY_FILE_ENTRY);
        let keys = entries.find_map(|entry| derive(open(crypto, device, aad, entry)?));
        return Ok(KeyFile {
            epoch,
            id: keys.as_ref().map(|k| k.id),
            keys,
            writer: None,
            recipients: None,
            read_to: None,
            firm: false,
            proven: true,
        });
    }
    let writer: Key = aad[KEY_FILE_HEADER..KEY_FILE_HEADER_V3]
        .try_into()
        .expect("32 bytes");
    // A writer whose key is unusable seals nothing.
    let writer_shared = crypto.x25519(&device.private, &writer);
    let keys = writer_shared.and_then(|writer_shared| {
        entries.chunks(KEY_FILE_ENTRY).find_map(|entry| {
            let (ephemeral, sealed) = entry.split_at(32);
            let ephemeral: Key = ephemeral.try_into().ok()?;
            let shared = crypto.x25519(&device.private, &ephemeral)?;
            let key = entry_key(
                crypto,
                &shared,
                &writer_shared,
                &ephemeral,
                &device.public,
                &writer,
            );
            derive(crypto.aead_open(&key, &ZERO_NONCE, aad, sealed)?)
        })
    });
    let (named, list) = after.split_at(if version == KEY_FILE_V3 {
        0
    } else {
        KEY_FILE_NAMED
    });
    // The id as the devices of the epoch before read it.
    let named = previous.filter(|_| !named.is_empty()).map(|previous| {
        let key = file_key(crypto, &previous.sync_key, entries, NAMED_INFO);
        crypto
            .aead_open(&key, &ZERO_NONCE, aad, named)
            .and_then(|id| Key::try_from(id).ok())
    });
    let id = match (&keys, named) {
        // The key and what the file calls it must agree.
        (_, Some(None)) => return Err(KeyFileError::Malformed),
        (Some(keys), Some(Some(id))) if keys.id != id => return Err(KeyFileError::Malformed),
        (Some(keys), _) => Some(keys.id),
        (None, named) => named.flatten(),
    };
    let list_key = match (&keys, &id) {
        (Some(keys), _) if version == KEY_FILE_V3 => Some(list_key(crypto, &keys.sync_key)),
        (_, Some(id)) => Some(file_key(crypto, id, entries, LIST_INFO)),
        _ => None,
    };
    let recipients = match list_key {
        None => None,
        Some(key) => {
            let listed = crypto
                .aead_open(&key, &ZERO_NONCE, aad, list)
                .ok_or(KeyFileError::Malformed)?;
            let to: Vec<Key> = listed
                .chunks(KEY_FILE_LISTED)
                .map(|k| k.try_into().expect("32 bytes each"))
                .collect();
            if to.contains(&device.public) != keys.is_some() {
                return Err(KeyFileError::Malformed);
            }
            Some(to)
        }
    };
    Ok(KeyFile {
        epoch,
        keys,
        id,
        writer: Some(writer),
        recipients,
        read_to: key_file_read_to(bytes)?,
        firm: false,
        proven: true,
    })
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
        assert_ne!(a.id, EpochKeys::derive(&c, 1, [2; 32]).id);
        assert_ne!(a.id, EpochKeys::derive(&c, 2, [1; 32]).id);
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
        let file = key_file_v3(c, &previous, keys, &DeviceKey::generate(c), recipients);
        (previous, file)
    }

    /// The same, in the version before.
    fn legacy_of(c: &FakeCrypto, keys: &EpochKeys, recipients: &[Key]) -> (EpochKeys, Vec<u8>) {
        let previous = EpochKeys::generate(c, keys.epoch - 1);
        let file = legacy_key_file(c, &previous, keys, recipients);
        (previous, file)
    }

    const V3_ENTRY: usize = KEY_FILE_ENTRY + KEY_FILE_LISTED;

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
            KEY_FILE_HEADER_V3 + 3 * V3_ENTRY + KEY_FILE_LIST_TAG + KEY_FILE_MAC
        );
        assert_eq!(file[1], 3);
        assert_eq!(key_file_version(&file), Ok(3));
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
        // The version before opens the same way.
        let (previous, legacy) = legacy_of(&c, &keys, &[devices[0].public, [0; 32]]);
        assert_eq!(
            legacy.len(),
            KEY_FILE_HEADER + KEY_FILE_ENTRY + KEY_FILE_MAC
        );
        assert_eq!(key_file_version(&legacy), Ok(2));
        assert!(key_file_authentic(&c, &previous, &legacy));
        assert_eq!(open_key_file(&c, &devices[0], &legacy), Ok(keys.clone()));
        assert_eq!(
            read_key_file(&c, &devices[0], None, &legacy),
            Ok(KeyFile {
                epoch: 7,
                id: Some(keys.id),
                keys: Some(keys),
                writer: None,
                recipients: None,
                read_to: None,
                firm: false,
                proven: true,
            })
        );
        assert_eq!(
            open_key_file(&c, &removed, &legacy),
            Err(KeyFileError::NotSealedToThisDevice)
        );
    }

    #[test]
    fn a_key_file_names_its_writer_and_every_recipient() {
        let c = FakeCrypto::default();
        let keys = EpochKeys::generate(&c, 4);
        let previous = EpochKeys::generate(&c, 3);
        let (writer, phone) = (DeviceKey::generate(&c), DeviceKey::generate(&c));
        let recovery = DeviceKey::generate(&c).public;
        let file = key_file_v3(
            &c,
            &previous,
            &keys,
            &writer,
            &[writer.public, [0; 32], phone.public, recovery],
        );
        let read = read_key_file(&c, &phone, None, &file).unwrap();
        assert_eq!(read.keys, Some(keys.clone()));
        assert_eq!(read.writer, Some(writer.public));
        assert_eq!(
            read.recipients,
            Some(vec![writer.public, phone.public, recovery])
        );
        assert_eq!(read_key_file(&c, &writer, None, &file).unwrap(), read);
    }

    #[test]
    fn a_key_file_of_version_4_says_how_far_its_writer_had_read() {
        let c = FakeCrypto::default();
        let keys = EpochKeys::generate(&c, 4);
        let previous = EpochKeys::generate(&c, 3);
        let (writer, phone) = (DeviceKey::generate(&c), DeviceKey::generate(&c));
        let file = key_file_v4(
            &c,
            &previous,
            &keys,
            &writer,
            &[writer.public, phone.public],
            1234,
        );
        assert_eq!(key_file_version(&file), Ok(KEY_FILE_V4));
        assert_eq!(
            file.len(),
            KEY_FILE_HEADER_V4 + 2 * V3_ENTRY + KEY_FILE_NAMED + KEY_FILE_LIST_TAG + KEY_FILE_MAC
        );
        assert!(key_file_authentic(&c, &previous, &file));
        let read = read_key_file(&c, &phone, None, &file).unwrap();
        assert_eq!(read.keys, Some(keys.clone()));
        assert_eq!(read.writer, Some(writer.public));
        assert_eq!(read.recipients, Some(vec![writer.public, phone.public]));
        assert_eq!(read.read_to, Some(1234));
        // A device left out that has the epoch before reads which key it carries and whom it went
        // to; one that hasn't, only what is in clear.
        let other = DeviceKey::generate(&c);
        assert_eq!(key_file_read_to(&file), Ok(Some(1234)));
        let not_ours = KeyFile {
            keys: None,
            ..read.clone()
        };
        let left_out = read_key_file(&c, &other, Some(&previous), &file);
        assert_eq!(left_out, Ok(not_ours.clone()));
        assert_eq!(
            read_key_file(&c, &other, None, &file),
            Ok(KeyFile {
                id: None,
                recipients: None,
                ..not_ours
            })
        );
        assert_eq!(
            read_key_file(&c, &phone, Some(&previous), &file),
            Ok(read.clone())
        );
        assert_eq!(
            open_key_file(&c, &other, &file),
            Err(KeyFileError::NotSealedToThisDevice)
        );
        // Changing it breaks the MAC and the entries, which seal the header.
        let mut moved = file.clone();
        moved[KEY_FILE_HEADER_V4 - 1] ^= 1;
        assert!(!key_file_authentic(&c, &previous, &moved));
        assert_eq!(
            open_key_file(&c, &phone, &moved),
            Err(KeyFileError::NotSealedToThisDevice)
        );
        // Version 3 has none.
        let v3 = key_file_v3(&c, &previous, &keys, &writer, &[phone.public]);
        assert_eq!(key_file_version(&v3), Ok(KEY_FILE_V3));
        assert_eq!(read_key_file(&c, &phone, None, &v3).unwrap().read_to, None);
    }

    #[test]
    fn an_entry_opens_only_from_the_writer_the_header_names() {
        // Whoever holds the epoch before can write a key file, but not one that says another
        // device wrote it: its entries are sealed by the writer's own device key.
        let c = FakeCrypto::default();
        let keys = EpochKeys::generate(&c, 4);
        let previous = EpochKeys::generate(&c, 3);
        let (writer, impostor, phone) = (
            DeviceKey::generate(&c),
            DeviceKey::generate(&c),
            DeviceKey::generate(&c),
        );
        let mut file = key_file_v3(&c, &previous, &keys, &impostor, &[phone.public]);
        file[KEY_FILE_HEADER..KEY_FILE_HEADER_V3].copy_from_slice(&writer.public);
        assert_eq!(
            open_key_file(&c, &phone, &file),
            Err(KeyFileError::NotSealedToThisDevice)
        );
        // A writer whose public key is unusable opens nothing.
        file[KEY_FILE_HEADER..KEY_FILE_HEADER_V3].fill(0);
        assert_eq!(
            open_key_file(&c, &phone, &file),
            Err(KeyFileError::NotSealedToThisDevice)
        );
    }

    #[test]
    fn a_key_file_whose_list_was_changed_or_leaves_out_its_reader_opens_nothing() {
        let c = FakeCrypto::default();
        let keys = EpochKeys::generate(&c, 4);
        let previous = EpochKeys::generate(&c, 3);
        let (writer, phone) = (DeviceKey::generate(&c), DeviceKey::generate(&c));
        let file = key_file_v3(&c, &previous, &keys, &writer, &[phone.public]);
        let list_at = KEY_FILE_HEADER_V3 + KEY_FILE_ENTRY;
        let mut changed = file.clone();
        changed[list_at] ^= 1;
        assert_eq!(
            open_key_file(&c, &phone, &changed),
            Err(KeyFileError::Malformed)
        );
        // A list sealed properly that doesn't name the device reading it.
        let mut other = file.clone();
        let stranger = DeviceKey::generate(&c).public;
        let sealed = c.aead_seal(
            &list_key(&c, &keys.sync_key),
            &ZERO_NONCE,
            &file[..KEY_FILE_HEADER_V3],
            &stranger,
        );
        other.splice(list_at..list_at + 32 + KEY_FILE_LIST_TAG, sealed);
        assert_eq!(
            read_key_file(&c, &phone, None, &other),
            Err(KeyFileError::Malformed)
        );
    }

    #[test]
    fn a_key_file_whose_id_or_entries_dont_match_what_it_says_is_malformed() {
        // By its writer, who can make the MAC right: a device it names and that opens nothing, or
        // one told another id than its key has, takes nothing from it.
        let c = FakeCrypto::default();
        let keys = EpochKeys::generate(&c, 4);
        let previous = EpochKeys::generate(&c, 3);
        let (writer, phone) = (DeviceKey::generate(&c), DeviceKey::generate(&c));
        let other = DeviceKey::generate(&c);
        let file = key_file_v4(&c, &previous, &keys, &writer, &[phone.public], 9);
        let read = |who: &DeviceKey, bytes: &[u8]| read_key_file(&c, who, Some(&previous), bytes);
        let named_at = KEY_FILE_HEADER_V4 + KEY_FILE_ENTRY;
        let mut broken_entry = file.clone();
        broken_entry[named_at - 1] ^= 1;
        assert_eq!(read(&phone, &broken_entry), Err(KeyFileError::Malformed));
        assert!(read(&other, &broken_entry).is_ok());
        for at in [named_at, named_at + KEY_FILE_NAMED] {
            let mut changed = file.clone();
            changed[at] ^= 1;
            assert_eq!(read(&phone, &changed), Err(KeyFileError::Malformed));
            assert_eq!(read(&other, &changed), Err(KeyFileError::Malformed));
        }
        let entries = &file[KEY_FILE_HEADER_V4..named_at];
        let key = file_key(&c, &previous.sync_key, entries, NAMED_INFO);
        let aad = &file[..KEY_FILE_HEADER_V4];
        let wrong = c.aead_seal(&key, &ZERO_NONCE, aad, &[7; 32]);
        let mut renamed = file.clone();
        renamed.splice(named_at..named_at + KEY_FILE_NAMED, wrong);
        assert_eq!(read(&phone, &renamed), Err(KeyFileError::Malformed));
    }

    #[test]
    fn nothing_in_two_key_files_of_one_key_is_sealed_alike() {
        // The same key sealed again, to others: under keys of its own, so the store can't tell.
        let c = FakeCrypto::default();
        let keys = EpochKeys::generate(&c, 4);
        let previous = EpochKeys::generate(&c, 3);
        let (writer, phone) = (DeviceKey::generate(&c), DeviceKey::generate(&c));
        let file = |to: &[Key]| key_file_v4(&c, &previous, &keys, &writer, to, 9);
        let (one, two) = (file(&[phone.public]), file(&[phone.public]));
        let after = KEY_FILE_HEADER_V4 + KEY_FILE_ENTRY;
        let named = |f: &[u8]| f[after..after + KEY_FILE_NAMED].to_vec();
        let list = |f: &[u8]| f[after + KEY_FILE_NAMED..f.len() - KEY_FILE_MAC].to_vec();
        assert_ne!(named(&one), named(&two));
        assert_ne!(list(&one), list(&two));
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
        let (previous, file) = legacy_of(
            &c,
            &EpochKeys::generate(&c, 2),
            &[device.public, DeviceKey::generate(&c).public],
        );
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
        for (previous, mut file) in [
            file_of(&c, &EpochKeys::generate(&c, 2), &[device.public]),
            legacy_of(&c, &EpochKeys::generate(&c, 2), &[device.public]),
        ] {
            file[5] = 3;
            assert_eq!(
                open_key_file(&c, &device, &file),
                Err(KeyFileError::NotSealedToThisDevice)
            );
            assert!(!key_file_authentic(&c, &previous, &file));
        }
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
        // Version 3's own shape: a longer header, each entry listed, and the list's tag.
        let mut v3 = vec![b'K', 3, 0, 0, 0, 1];
        v3.resize(
            KEY_FILE_HEADER_V3 + V3_ENTRY + KEY_FILE_LIST_TAG + KEY_FILE_MAC,
            0,
        );
        assert_eq!(key_file_epoch(&v3), Ok(1));
        assert_eq!(
            key_file_epoch(&v3[..v3.len() - 1]),
            Err(KeyFileError::Malformed)
        );
        assert_eq!(
            key_file_epoch(&v3[..KEY_FILE_HEADER_V3]),
            Err(KeyFileError::Malformed)
        );
        assert_eq!(key_file_epoch(&with_mac(&[b'K', 2, 0, 0, 0, 1], 1)), Ok(1));
        // The first version, which had no MAC, and a newer one.
        assert_eq!(
            key_file_epoch(&with_mac(&[b'K', 1, 0, 0, 0, 1], 1)),
            Err(KeyFileError::Version(1))
        );
        assert_eq!(
            key_file_version(&with_mac(&[b'K', 6, 0, 0, 0, 1], 1)),
            Err(KeyFileError::Version(6))
        );
        // Version 4's header has what the writer had read, 8 bytes more than version 3's.
        let mut v4 = vec![b'K', 4, 0, 0, 0, 1];
        v4.resize(KEY_FILE_HEADER_V3, 0);
        v4.extend(300u64.to_be_bytes());
        v4.resize(
            KEY_FILE_HEADER_V4 + V3_ENTRY + KEY_FILE_NAMED + KEY_FILE_LIST_TAG + KEY_FILE_MAC,
            0,
        );
        assert_eq!(key_file_version(&v4), Ok(4));
        assert_eq!(key_file_read_to(&v4), Ok(Some(300)));
        assert_eq!(key_file_read_to(&v3), Ok(None));
        assert_eq!(
            key_file_read_to(&v4[..v4.len() - 1]),
            Err(KeyFileError::Malformed)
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
        // Nor one whose every recipient was unusable, in either version.
        let (_, none) = file_of(&c, &EpochKeys::generate(&c, 9), &[[0; 32]]);
        assert_eq!(key_file_epoch(&none), Err(KeyFileError::Malformed));
        let (_, none) = legacy_of(&c, &EpochKeys::generate(&c, 9), &[[0; 32]]);
        assert_eq!(key_file_epoch(&none), Err(KeyFileError::Malformed));
    }

    /// A version 5 file from `writer` whose entry for each of `cheated` gives another key.
    fn cheating_file(
        c: &FakeCrypto,
        previous: &EpochKeys,
        keys: &EpochKeys,
        writer: &DeviceKey,
        to: &[Key],
        cheated: &[Key],
    ) -> Vec<u8> {
        let other = EpochKeys::generate(c, keys.epoch);
        key_file_with(c, previous, keys, writer, to, 9, |header, to| {
            let keys = if cheated.contains(to) { &other } else { keys };
            entry_for(c, keys, header, to)
        })
    }

    #[test]
    fn every_device_of_the_epoch_before_reads_a_key_file_of_version_5_alike() {
        let c = FakeCrypto::default();
        let (keys, previous) = (EpochKeys::generate(&c, 4), EpochKeys::generate(&c, 3));
        let [writer, phone, left_out] = [0; 3].map(|_| DeviceKey::generate(&c));
        let to = [writer.public, [0; 32], phone.public, phone.public];
        let file = key_file(&c, &previous, &keys, &writer, &to, 1234);
        assert_eq!(key_file_version(&file), Ok(KEY_FILE_VERSION));
        assert!(key_file_authentic(&c, &previous, &file));
        let read = |who: &DeviceKey| read_key_file(&c, who, Some(&previous), &file).unwrap();
        let expected = KeyFile {
            epoch: 4,
            keys: Some(keys.clone()),
            id: Some(keys.id),
            writer: Some(writer.public),
            // Neither an unusable key nor one twice.
            recipients: Some(vec![writer.public, phone.public]),
            read_to: Some(1234),
            firm: true,
            proven: true,
        };
        assert_eq!(read(&writer), expected);
        assert_eq!(read(&phone), expected);
        assert_eq!(
            read(&left_out),
            KeyFile {
                keys: None,
                ..expected.clone()
            }
        );
        assert_eq!(cheated_in(&c, &keys, &file), Vec::<Key>::new());
        // Without the epoch before: all of it with the key, else only what is in clear.
        assert_eq!(read_key_file(&c, &phone, None, &file), Ok(expected.clone()));
        let clear = KeyFile {
            keys: None,
            id: None,
            recipients: None,
            ..expected
        };
        assert_eq!(read_key_file(&c, &left_out, None, &file), Ok(clear));
    }

    #[test]
    fn a_device_that_a_key_file_cheats_knows_it_and_so_does_everyone_with_the_key() {
        let c = FakeCrypto::default();
        let (keys, previous) = (EpochKeys::generate(&c, 4), EpochKeys::generate(&c, 3));
        let [writer, phone, tv] = [0; 3].map(|_| DeviceKey::generate(&c));
        let to = [writer.public, phone.public, tv.public];
        let file = cheating_file(&c, &previous, &keys, &writer, &to, &[phone.public]);
        for who in [&phone, &tv, &writer] {
            let read = read_key_file(&c, who, Some(&previous), &file).unwrap();
            assert_eq!(read.keys.is_some(), who != &phone);
            assert_eq!(read.id, Some(keys.id));
            assert_eq!(read.recipients.as_deref(), Some(&to[..]));
            assert!(read.proven);
        }
        assert_eq!(cheated_in(&c, &keys, &file), [phone.public]);
        // Restoring, which starts without the epoch before, isn't taken in by the wrong key.
        let alone = read_key_file(&c, &phone, None, &file).unwrap();
        assert_eq!((alone.keys, alone.id), (None, None));
        // An entry that only its recipient would open: it isn't as every device would make it.
        let sealed = key_file_with(&c, &previous, &keys, &writer, &to, 9, |header, to| {
            match *to == phone.public {
                true => seal(&c, to, header, &keys.sync_key),
                false => entry_for(&c, &keys, header, to),
            }
        });
        assert_eq!(cheated_in(&c, &keys, &sealed), [phone.public]);
    }

    #[test]
    fn a_wrong_entry_that_opens_first_doesnt_hide_the_right_one() {
        // Restoring reads a phrase's key file without the epoch before.
        let c = FakeCrypto::default();
        let (keys, previous) = (EpochKeys::generate(&c, 4), EpochKeys::generate(&c, 3));
        let [writer, decoy, phrase] = [0; 3].map(|_| DeviceKey::generate(&c));
        let other = EpochKeys::generate(&c, 4);
        let to = [writer.public, decoy.public, phrase.public];
        let file = key_file_with(&c, &previous, &keys, &writer, &to, 9, |header, to| {
            match *to == decoy.public {
                true => entry_for(&c, &other, header, &phrase.public),
                false => entry_for(&c, &keys, header, to),
            }
        });
        let read = read_key_file(&c, &phrase, None, &file).unwrap();
        assert_eq!(read.keys, Some(keys));
    }

    #[test]
    fn a_key_file_of_version_5_in_another_devices_name_is_found_out() {
        let c = FakeCrypto::default();
        let (keys, previous) = (EpochKeys::generate(&c, 4), EpochKeys::generate(&c, 3));
        let [writer, phone, thief] = [0; 3].map(|_| DeviceKey::generate(&c));
        let named = DeviceKey {
            public: writer.public,
            private: thief.private,
        };
        let to = [writer.public, phone.public, thief.public];
        let file = key_file(&c, &previous, &keys, &named, &to, 9);
        // By every device it goes to, the one it names too; the key itself is good.
        for who in [&writer, &phone] {
            let read = read_key_file(&c, who, Some(&previous), &file).unwrap();
            assert!(!read.proven);
            assert_eq!(read.keys.as_ref(), Some(&keys));
        }
        // Tags copied from a file it did write are of that file only.
        let honest = key_file(&c, &previous, &keys, &writer, &to, 9);
        let tags = |f: &[u8]| f.len() - KEY_FILE_MAC - to.len() * KEY_FILE_WRITER_TAG;
        let mut mixed = file[..tags(&file)].to_vec();
        mixed.extend(&honest[tags(&honest)..honest.len() - KEY_FILE_MAC]);
        let mac = key_file_mac(&c, &previous, &mixed);
        mixed.extend(mac);
        let read = read_key_file(&c, &phone, Some(&previous), &mixed).unwrap();
        assert!(!read.proven);
    }

    #[test]
    fn what_every_device_finds_wrong_in_a_key_file_of_version_5_makes_it_malformed() {
        let c = FakeCrypto::default();
        let (keys, previous) = (EpochKeys::generate(&c, 4), EpochKeys::generate(&c, 3));
        let [writer, phone, left_out] = [0; 3].map(|_| DeviceKey::generate(&c));
        let file = key_file(
            &c,
            &previous,
            &keys,
            &writer,
            &[writer.public, phone.public],
            9,
        );
        let named_at = KEY_FILE_HEADER_V5 + 2 * KEY_FILE_ENTRY;
        let all_say_malformed = |bytes: &[u8]| {
            for who in [&writer, &phone, &left_out] {
                let read = read_key_file(&c, who, Some(&previous), bytes);
                assert_eq!(read, Err(KeyFileError::Malformed));
            }
        };
        // The salt, the entries, the id and the list, each changed by a holder of the MAC's key.
        for at in [
            KEY_FILE_HEADER_V4,
            KEY_FILE_HEADER_V5,
            named_at,
            named_at + KEY_FILE_NAMED,
        ] {
            let mut changed = file.clone();
            changed[at] ^= 1;
            all_say_malformed(&changed);
        }
        // One that isn't among those it goes to wrote it.
        all_say_malformed(&key_file(&c, &previous, &keys, &writer, &[phone.public], 9));
        // A list with a device twice, sealed as it should be.
        let entries = &file[KEY_FILE_HEADER_V5..named_at];
        let twice = [phone.public, phone.public].concat();
        let key = file_key(&c, &keys.id, entries, LIST_INFO);
        let list = c.aead_seal(&key, &ZERO_NONCE, &file[..KEY_FILE_HEADER_V5], &twice);
        let mut changed = file.clone();
        let list_at = named_at + KEY_FILE_NAMED;
        changed.splice(list_at..list_at + list.len(), list);
        all_say_malformed(&changed);
    }

    #[test]
    fn no_byte_of_a_key_file_of_version_5_can_change() {
        let c = FakeCrypto::default();
        let (keys, previous) = (EpochKeys::generate(&c, 4), EpochKeys::generate(&c, 3));
        let writer = DeviceKey::generate(&c);
        let file = key_file(&c, &previous, &keys, &writer, &[writer.public], 9);
        for at in 0..file.len() {
            let mut tampered = file.clone();
            tampered[at] ^= 1;
            assert!(!key_file_authentic(&c, &previous, &tampered), "byte {at}");
        }
        assert_eq!(
            key_file_epoch(&file[..file.len() - 1]),
            Err(KeyFileError::Malformed)
        );
        assert_eq!(cheated_in(&c, &keys, &file[1..]), Vec::<Key>::new());
        // Nothing in two files of one key, to the same device, is alike but what is in clear.
        let again = key_file(&c, &previous, &keys, &writer, &[writer.public], 9);
        assert_eq!(file[..KEY_FILE_HEADER_V4], again[..KEY_FILE_HEADER_V4]);
        let parts = |f: &[u8]| -> Vec<Vec<u8>> {
            f[KEY_FILE_HEADER_V4..]
                .chunks(16)
                .map(<[u8]>::to_vec)
                .collect()
        };
        assert!(parts(&file).iter().zip(parts(&again)).all(|(a, b)| *a != b));
    }
}

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! One device's side of sync over a route (docs/design.md §8.4, §8.7), sans-IO. The engine
//! holds the merged records and decides what goes to the route and what to do with what comes
//! from it; the shell moves the bytes (the sync store through `store`, or a folder) and saves
//! the engine's state and keys.
//!
//! - **Change files.** Local edits ([`Engine::edit`], [`Engine::delete`]) wait in `pending` until
//!   [`Engine::next_upload`] seals them into the device's next change file. Records from other
//!   devices are never uploaded again.
//! - **Reading.** The shell lists the route's files after [`Engine::cursor`], asks
//!   [`Engine::listed`] whether to fetch each, and hands each fetched file to
//!   [`Engine::received`], in cursor order.
//! - **Read markers.** Each device keeps one marker file: up to which change file of each device
//!   it has merged, and when it last synced.
//! - **Snapshots.** Once every active device (one that synced in the last 90 days) has merged
//!   enough change files, a device writes a snapshot of the merged state covering them; 7 days
//!   later the covered change files and older snapshots are deleted ([`Engine::deletions`]).
//! - **Devices and epochs.** Each device has a device record (name, platform, public key, the
//!   hash of its store token). An epoch record lists the devices its key went to. When one of
//!   them left or was removed, the next remaining device to sync starts a new epoch: a key file
//!   sealed to the devices that remain, then a snapshot under the new key. Files of older epochs
//!   go once every active device writes in the new one. Two devices starting the same epoch at
//!   once each make a key; files under either stay readable, and every device writes with the
//!   one whose key sorts first.
//! - **A route that lost its data** ([`Engine::route_lost`]): the device starts over with a
//!   snapshot, and the others do the same when they notice.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::clock::{self, Clock};
use super::crypto::{Crypto, Key};
use super::file::{
    self, open_file, parse_record, parse_seqs, parse_stamp, record_json, seal_file, seqs_json,
    stamp_json, Content, FileError, Seqs, SyncFile,
};
use super::keys::{self, DeviceKey, EpochKeys, KeyFileError};
use super::records::{Kind, Record, RecordSet};
use super::store::{b64, new_file_name, unb64, FileEntry};

const DAY: u64 = 24 * 60 * 60 * 1000;
/// A device that hasn't synced for this long is inactive: snapshots stop waiting for it.
pub const INACTIVE_MILLIS: u64 = 90 * DAY;
/// How long after a snapshot the files it covers are deleted.
pub const SNAPSHOT_GRACE_MILLIS: u64 = 7 * DAY;
/// A snapshot is written once this many change files are merged everywhere and in none yet.
pub const SNAPSHOT_AFTER_FILES: usize = 20;
/// The shortest time between two read markers of a device, when only what it merged changed.
pub const MARKER_MIN_MILLIS: u64 = 10 * 60 * 1000;
/// A device's read marker is renewed at least this often, so the others see it is active.
pub const MARKER_MAX_MILLIS: u64 = DAY;

/// Device record fields.
pub const DEVICE_NAME: &str = "name";
/// The longest name a device can be given, in characters.
pub const DEVICE_NAME_MAX: usize = 40;

/// A device name as typed, made fit to keep: control characters go, runs of spaces become one,
/// the ends are trimmed and it is cut to [`DEVICE_NAME_MAX`] characters. `None` when nothing is
/// left.
pub fn clean_device_name(name: &str) -> Option<String> {
    let words: Vec<&str> = name
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect();
    let joined = words.join(" ");
    let cut: String = joined.chars().take(DEVICE_NAME_MAX).collect();
    let cut = cut.trim_end().to_string();
    (!cut.is_empty()).then_some(cut)
}
pub const DEVICE_PLATFORM: &str = "platform";
/// The device's X25519 public key, base64url.
pub const DEVICE_PUBLIC_KEY: &str = "public_key";
/// The hash of the device's sync store token, as `store::token_hash` gives it.
pub const DEVICE_TOKEN_HASH: &str = "token_hash";
/// `true` once the device turned sync off.
pub const DEVICE_LEFT: &str = "left";

/// The recovery record's id, and its fields: the recovery key's public half (base64url) and its
/// store token's hash.
pub const RECOVERY_RECORD: &str = "recovery";
pub const RECOVERY_PUBLIC_KEY: &str = "public_key";
pub const RECOVERY_TOKEN_HASH: &str = "token_hash";
/// The epoch record's field naming the recovery key its key was sealed to (null: none).
const EPOCH_RECOVERY: &str = "recovery";

/// The id of epoch `n`'s record.
pub fn epoch_record_id(epoch: u32) -> String {
    format!("epoch-{epoch}")
}

fn member_field(device: &str) -> String {
    format!("member:{device}")
}

/// What a file on the route is, as far as this device knows. `epoch` is the epoch it is
/// encrypted under.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Known {
    Change {
        device: String,
        seq: u64,
        epoch: u32,
    },
    Snapshot {
        device: String,
        covers: Seqs,
        time: u64,
        epoch: u32,
    },
    Marker {
        device: String,
        merged: Seqs,
        time: u64,
        epoch: u32,
    },
    /// An epoch's key file.
    Keys { epoch: u32 },
    /// A file this device can't read (not ours, broken, or of a kind or version it doesn't
    /// know). It is left alone.
    Unreadable,
}

impl Known {
    /// The epoch a sync file is encrypted under; `None` for the other kinds.
    fn file_epoch(&self) -> Option<u32> {
        match self {
            Known::Change { epoch, .. }
            | Known::Snapshot { epoch, .. }
            | Known::Marker { epoch, .. } => Some(*epoch),
            _ => None,
        }
    }
}

/// What an upload is for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum UploadKind {
    Change,
    Marker,
    Snapshot,
    /// A new epoch's key file.
    Keys,
}

/// A file for the shell to upload under `name`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Upload {
    pub name: String,
    pub kind: UploadKind,
    pub bytes: Vec<u8>,
}

/// The file being uploaded and what it holds, until the route confirms it.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Outgoing {
    upload: Upload,
    known: Known,
    /// The local edits it carries, which go back to `pending` if it fails.
    taken: RecordSet,
    /// A new epoch's keys, which this device writes with once the key file is up.
    new_keys: Option<EpochKeys>,
}

/// What reading a file meant.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Received {
    /// Merged or noted; nothing for the shell to do.
    Read,
    /// The records changed: the shell updates its own models from [`Engine::records`].
    Changed,
    /// The file couldn't be read and is left alone.
    Unreadable(FileError),
    /// A newer epoch's key file isn't sealed to this device: it was removed from the group.
    Removed,
}

/// A device of the group, for Settings → Sync.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DeviceInfo {
    pub id: String,
    pub name: String,
    pub platform: String,
    pub this_device: bool,
    /// When it last wrote its read marker.
    pub last_synced: Option<u64>,
    /// It hasn't synced for 90 days.
    pub inactive: bool,
    /// Its stamps run more than a day ahead of this device's clock.
    pub wrong_clock: bool,
}

/// Why saved state couldn't be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadError(pub String);

/// One device's sync state for one group.
#[derive(Debug, Clone)]
pub struct Engine {
    clock: Clock,
    device_key: DeviceKey,
    /// Every epoch's keys this device has; more than one for an epoch two devices started at
    /// once.
    keys: BTreeMap<u32, Vec<EpochKeys>>,
    records: RecordSet,
    pending: RecordSet,
    outgoing: Option<Outgoing>,
    /// This device's last uploaded change file.
    seq: u64,
    cursor: u64,
    files: BTreeMap<String, Known>,
    /// Per device, up to which change file this device has merged (itself included).
    merged: Seqs,
    /// Upload a snapshot before anything else: the route lost its data, or a new epoch began.
    snapshot_first: bool,
}

impl Engine {
    /// A device joining a group (or starting it) with the keys of its current epoch.
    pub fn new(device: &str, device_key: DeviceKey, keys: EpochKeys) -> Self {
        Engine {
            clock: Clock::new(device),
            device_key,
            keys: [(keys.epoch, vec![keys])].into(),
            records: RecordSet::new(),
            pending: RecordSet::new(),
            outgoing: None,
            seq: 0,
            cursor: 0,
            files: BTreeMap::new(),
            merged: Seqs::new(),
            snapshot_first: false,
        }
    }

    /// A device that just joined: the keys of every epoch the welcome brought (pairing's
    /// `Welcome`). `None` without any.
    pub fn joined(device: &str, device_key: DeviceKey, keys: Vec<EpochKeys>) -> Option<Self> {
        let mut keys = keys.into_iter();
        let mut engine = Engine::new(device, device_key, keys.next()?);
        keys.for_each(|k| engine.add_keys(k));
        Some(engine)
    }

    pub fn device(&self) -> &str {
        self.clock.device()
    }

    /// Every record, merged, with this device's own edits.
    pub fn records(&self) -> &RecordSet {
        &self.records
    }

    /// The route's cursor this device has read up to: list the files after it.
    pub fn cursor(&self) -> u64 {
        self.cursor
    }

    /// The current epoch's keys: they encrypt what this device writes. Of two keys for the
    /// newest epoch, every device picks the one that sorts first.
    pub fn current_keys(&self) -> &EpochKeys {
        let (_, newest) = self.keys.iter().next_back().expect("an engine has keys");
        newest
            .iter()
            .min_by_key(|k| k.sync_key)
            .expect("an epoch has keys")
    }

    /// Every key this device has, for the shell to keep in the keychain after it changed.
    pub fn all_keys(&self) -> Vec<EpochKeys> {
        self.keys.values().flatten().cloned().collect()
    }

    /// This device's key pair, for the shell to keep in the keychain.
    pub fn device_key(&self) -> &DeviceKey {
        &self.device_key
    }

    /// What the device knows each file on the route is.
    pub fn files(&self) -> &BTreeMap<String, Known> {
        &self.files
    }

    /// Per device, up to which change file this device has merged.
    pub fn merged(&self) -> &Seqs {
        &self.merged
    }

    /// Whether local edits wait for an upload.
    pub fn has_pending(&self) -> bool {
        !self.pending.is_empty() || self.outgoing.is_some()
    }

    // ------------------------------------------------------------------------- local edits

    /// A local edit of one field, at wall-clock `now`. Returns whether it changed anything: setting
    /// the value a live record already has writes nothing.
    pub fn edit(&mut self, id: &str, kind: Kind, field: &str, value: Value, now: u64) -> bool {
        let same = self
            .records
            .get(id)
            .is_some_and(|r| !r.is_deleted() && r.value(field) == Some(&value));
        if same {
            return false;
        }
        let stamp = self.clock.now(now);
        self.pending
            .set(id, kind.clone(), field, value.clone(), stamp.clone());
        self.records.set(id, kind, field, value, stamp)
    }

    /// Local edits from a mirror (`mirror::local_edits`), at wall-clock `now`. Returns whether
    /// any changed anything.
    pub fn apply(&mut self, edits: &[super::mirror::Edit], now: u64) -> bool {
        let mut changed = false;
        for edit in edits {
            changed |= match edit {
                super::mirror::Edit::Set {
                    id,
                    kind,
                    field,
                    value,
                } => self.edit(id, kind.clone(), field, value.clone(), now),
                super::mirror::Edit::Delete { id, kind } => self.delete(id, kind.clone(), now),
            };
        }
        changed
    }

    /// A local delete, at wall-clock `now`.
    pub fn delete(&mut self, id: &str, kind: Kind, now: u64) -> bool {
        let stamp = self.clock.now(now);
        self.pending.delete(id, kind.clone(), stamp.clone());
        self.records.delete(id, kind, stamp)
    }

    // ------------------------------------------------------------------------- devices

    /// Writes this device's record (on starting a group or joining one) and counts it among the
    /// current epoch's devices. `token_hash` is its store token's hash; empty for own storage.
    pub fn register(&mut self, name: &str, platform: &str, token_hash: &str, now: u64) {
        let id = self.device().to_string();
        let public_key = b64(&self.device_key.public);
        for (field, value) in [
            (DEVICE_NAME, json!(name)),
            (DEVICE_PLATFORM, json!(platform)),
            (DEVICE_PUBLIC_KEY, json!(public_key)),
            (DEVICE_TOKEN_HASH, json!(token_hash)),
            (DEVICE_LEFT, json!(false)),
        ] {
            self.edit(&id, Kind::Device, field, value, now);
        }
        self.admit(&id, now);
    }

    /// Counts `device` among the current epoch's devices: the device that let a new one in does
    /// this, so removing the new one starts a new epoch even before its own record arrives.
    pub fn admit(&mut self, device: &str, now: u64) {
        let epoch = epoch_record_id(self.current_keys().epoch);
        self.edit(&epoch, Kind::Epoch, &member_field(device), json!(true), now);
    }

    /// Gives device `id` of the group (this one or another) the name `name` as typed, which
    /// [`clean_device_name`] makes fit to keep: every device then shows it ("My work laptop").
    /// False, and nothing changes, when the name is empty once cleaned or no device of the group
    /// has that id.
    pub fn rename_device(&mut self, id: &str, name: &str, now: u64) -> bool {
        let Some(name) = clean_device_name(name) else {
            return false;
        };
        let known = self
            .records
            .live()
            .any(|r| r.kind == Kind::Device && r.id == id && !device_left(r));
        known && self.edit(id, Kind::Device, DEVICE_NAME, json!(name), now)
    }

    /// The group's devices, this one first, then by name.
    pub fn devices(&self, now: u64) -> Vec<DeviceInfo> {
        let mut out: Vec<DeviceInfo> = self
            .records
            .live()
            .filter(|r| r.kind == Kind::Device && !device_left(r))
            .map(|r| {
                let last_synced = self.last_marker(&r.id).map(|(_, _, time, _)| time);
                DeviceInfo {
                    id: r.id.clone(),
                    name: r.text(DEVICE_NAME).unwrap_or_default().to_string(),
                    platform: r.text(DEVICE_PLATFORM).unwrap_or_default().to_string(),
                    this_device: r.id == self.device(),
                    last_synced,
                    inactive: last_synced.is_some_and(|t| t.saturating_add(INACTIVE_MILLIS) < now),
                    wrong_clock: self.stamps_ahead(&r.id, now),
                }
            })
            .collect();
        out.sort_by(|a, b| (!a.this_device, &a.name, &a.id).cmp(&(!b.this_device, &b.name, &b.id)));
        out
    }

    /// Whether any stamp from `device` runs more than a day ahead of `now`.
    fn stamps_ahead(&self, device: &str, now: u64) -> bool {
        self.records.records().any(|r| {
            r.fields
                .values()
                .map(|f| &f.stamp)
                .chain(r.deleted.as_ref())
                .any(|s| s.device == device && clock::is_ahead(s, now))
        })
    }

    /// Removes another device (lost, stolen, sold): deletes its record, which makes the next
    /// device to sync start a new epoch without it. Answers its store token's hash, for the
    /// shell to take off the sync store (`Group::remove_token`); `None` when there is no such
    /// device, or it is this one.
    pub fn remove(&mut self, device: &str, now: u64) -> Option<String> {
        if device == self.device() {
            return None;
        }
        let record = self
            .records
            .get(device)
            .filter(|r| r.kind == Kind::Device)?;
        let token_hash = record
            .text(DEVICE_TOKEN_HASH)
            .unwrap_or_default()
            .to_string();
        self.delete(device, Kind::Device, now);
        Some(token_hash)
    }

    /// This device turns sync off: it marks itself as left, so the next remaining device starts a
    /// new epoch. The shell uploads that (until [`Engine::next_upload`] has nothing), then takes
    /// its token off the sync store, or deletes the group when [`Engine::devices`] shows no other.
    pub fn leave(&mut self, now: u64) {
        let id = self.device().to_string();
        self.edit(&id, Kind::Device, DEVICE_LEFT, json!(true), now);
    }

    /// Sets the group's recovery key (a new phrase, or one replacing the old): the next epoch,
    /// which starts at once, is sealed to it too, so the old phrase opens nothing newer. Answers
    /// the old phrase's token hash, for the shell to take off the sync store.
    pub fn set_recovery(&mut self, public_key: &Key, token_hash: &str, now: u64) -> Option<String> {
        let old = self.recovery_token_hash();
        self.edit(
            RECOVERY_RECORD,
            Kind::Recovery,
            RECOVERY_PUBLIC_KEY,
            json!(b64(public_key)),
            now,
        );
        self.edit(
            RECOVERY_RECORD,
            Kind::Recovery,
            RECOVERY_TOKEN_HASH,
            json!(token_hash),
            now,
        );
        old.filter(|old| old != token_hash)
    }

    /// Removes the recovery phrase: the next epoch isn't sealed to it. Answers its token hash.
    pub fn remove_recovery(&mut self, now: u64) -> Option<String> {
        let old = self.recovery_token_hash()?;
        self.delete(RECOVERY_RECORD, Kind::Recovery, now);
        Some(old)
    }

    fn recovery_record(&self) -> Option<&Record> {
        self.records
            .get(RECOVERY_RECORD)
            .filter(|r| !r.is_deleted())
    }

    fn recovery_token_hash(&self) -> Option<String> {
        Some(
            self.recovery_record()?
                .text(RECOVERY_TOKEN_HASH)?
                .to_string(),
        )
    }

    /// The recovery key's public half, base64url, if the group has one.
    fn recovery_public_key(&self) -> Option<&str> {
        self.recovery_record()?.text(RECOVERY_PUBLIC_KEY)
    }

    /// Whether the group has a recovery phrase (made on any of its devices).
    pub fn has_recovery(&self) -> bool {
        self.recovery_public_key().is_some()
    }

    /// Whether another device removed this one (its record is deleted).
    pub fn is_removed(&self) -> bool {
        self.records
            .get(self.device())
            .is_some_and(Record::is_deleted)
    }

    fn has_left(&self) -> bool {
        self.records.get(self.device()).is_some_and(device_left)
    }

    /// Whether a device of the current epoch has left or was removed, so a new epoch is due.
    fn rotation_due(&self) -> bool {
        if self.has_left() || self.is_removed() {
            return false;
        }
        let epoch = epoch_record_id(self.current_keys().epoch);
        let Some(record) = self.records.get(&epoch) else {
            return false;
        };
        if record.text(EPOCH_RECOVERY) != self.recovery_public_key() {
            return true;
        }
        record.fields.iter().any(|(field, f)| {
            let Some(device) = field.strip_prefix("member:") else {
                return false;
            };
            f.value == json!(true)
                && device != self.device()
                && self
                    .records
                    .get(device)
                    .is_some_and(|r| r.is_deleted() || device_left(r))
        })
    }

    /// The devices a new epoch's key goes to: every device that hasn't left or been removed.
    fn remaining_devices(&self) -> Vec<(String, Key)> {
        self.records
            .live()
            .filter(|r| r.kind == Kind::Device && !device_left(r))
            .filter_map(|r| {
                let key = unb64(r.text(DEVICE_PUBLIC_KEY)?)?.try_into().ok()?;
                Some((r.id.clone(), key))
            })
            .collect()
    }

    // ------------------------------------------------------------------------- reading

    /// Whether to fetch a listed file. A file the device already knows (its own uploads, files
    /// it read) is skipped, and the cursor moves past it.
    pub fn listed(&mut self, entry: &FileEntry) -> bool {
        if self.files.contains_key(&entry.name) {
            self.cursor = self.cursor.max(entry.cursor);
            return false;
        }
        true
    }

    /// A listed file was gone when fetched (deleted after a snapshot): move past it.
    pub fn gone(&mut self, entry: &FileEntry) {
        self.cursor = self.cursor.max(entry.cursor);
    }

    /// Reads a fetched file, at wall-clock `now`. Files must come in cursor order.
    pub fn received(
        &mut self,
        crypto: &dyn Crypto,
        entry: &FileEntry,
        bytes: &[u8],
        now: u64,
    ) -> Received {
        self.cursor = self.cursor.max(entry.cursor);
        if keys::is_key_file(bytes) {
            return self.received_keys(crypto, &entry.name, bytes);
        }
        let file = file::file_epoch(bytes).and_then(|epoch| {
            let keys = self.keys.get(&epoch).ok_or(FileError::Epoch(epoch))?;
            let mut last = FileError::Decrypt;
            for k in keys {
                match open_file(crypto, k, bytes) {
                    Ok(file) => return Ok((epoch, file)),
                    Err(err) => last = err,
                }
            }
            Err(last)
        });
        let (epoch, file) = match file {
            Ok(file) => file,
            Err(err) => {
                self.files.insert(entry.name.clone(), Known::Unreadable);
                return Received::Unreadable(err);
            }
        };
        let changed = self.merge_file(&file, now);
        let known = match file.content {
            Content::Change => Known::Change {
                device: file.device,
                seq: file.seq,
                epoch,
            },
            Content::Snapshot { covers } => Known::Snapshot {
                device: file.device,
                covers,
                time: file.time,
                epoch,
            },
            Content::Marker { merged } => Known::Marker {
                device: file.device,
                merged,
                time: file.time,
                epoch,
            },
            Content::Other(_) => Known::Unreadable,
        };
        self.files.insert(entry.name.clone(), known);
        if changed {
            Received::Changed
        } else {
            Received::Read
        }
    }

    fn add_keys(&mut self, keys: EpochKeys) {
        let have = self.keys.entry(keys.epoch).or_default();
        if !have.contains(&keys) {
            have.push(keys);
        }
    }

    fn received_keys(&mut self, crypto: &dyn Crypto, name: &str, bytes: &[u8]) -> Received {
        match keys::open_key_file(crypto, &self.device_key, bytes) {
            Ok(keys) => {
                self.files
                    .insert(name.to_string(), Known::Keys { epoch: keys.epoch });
                self.add_keys(keys);
                Received::Read
            }
            Err(KeyFileError::NotSealedToThisDevice) => {
                let epoch = keys::key_file_epoch(bytes).expect("checked by open_key_file");
                self.files.insert(name.to_string(), Known::Keys { epoch });
                if epoch > self.current_keys().epoch {
                    Received::Removed
                } else {
                    Received::Read
                }
            }
            Err(err) => {
                self.files.insert(name.to_string(), Known::Unreadable);
                Received::Unreadable(FileError::Format(format!("key file: {err:?}")))
            }
        }
    }

    /// Merges a file's records and what it says about change files. Returns whether the
    /// records changed.
    fn merge_file(&mut self, file: &SyncFile, now: u64) -> bool {
        let mut changed = false;
        for record in file.records.records() {
            if let Some(stamp) = record.newest_stamp() {
                self.clock.observe(stamp, now);
            }
            changed |= self.records.merge(record);
        }
        let mut raise = |device: &str, seq: u64| {
            let have = self.merged.entry(device.to_string()).or_default();
            *have = (*have).max(seq);
        };
        match &file.content {
            Content::Change => raise(&file.device, file.seq),
            Content::Snapshot { covers } => covers.iter().for_each(|(d, &n)| raise(d, n)),
            Content::Marker { .. } | Content::Other(_) => {}
        }
        if file.device == self.device() {
            // This device's own file from before it lost its state: never reuse a number.
            self.seq = self.seq.max(file.seq);
        }
        changed
    }

    // ------------------------------------------------------------------------- writing

    /// The next file to upload at wall-clock `now`, if any: a new epoch's key file when one is
    /// due, a snapshot when one must come first, a change file with the pending edits, then a
    /// read marker or a snapshot when one is due. A removed device uploads nothing. Until
    /// [`Engine::uploaded`] or [`Engine::upload_failed`], it answers with the same upload, so a
    /// retry sends the same name and bytes.
    pub fn next_upload(&mut self, crypto: &dyn Crypto, now: u64) -> Option<Upload> {
        if self.outgoing.is_none() && !self.is_removed() {
            self.outgoing = self.prepare(crypto, now);
        }
        self.outgoing.as_ref().map(|o| o.upload.clone())
    }

    fn prepare(&mut self, crypto: &dyn Crypto, now: u64) -> Option<Outgoing> {
        if self.rotation_due() {
            return Some(self.new_epoch(crypto, now));
        }
        if self.snapshot_first {
            let covers = self.merged.clone();
            return Some(self.snapshot(crypto, covers, now));
        }
        let epoch = self.current_keys().epoch;
        if !self.pending.is_empty() {
            let taken = std::mem::take(&mut self.pending);
            let seq = self.seq + 1;
            let file = SyncFile {
                device: self.device().to_string(),
                seq,
                time: now,
                content: Content::Change,
                records: taken.clone(),
            };
            return Some(Outgoing {
                upload: self.seal(crypto, UploadKind::Change, &file),
                known: Known::Change {
                    device: self.device().to_string(),
                    seq,
                    epoch,
                },
                taken,
                new_keys: None,
            });
        }
        if self.marker_due(now) {
            let file = SyncFile {
                device: self.device().to_string(),
                seq: self.seq,
                time: now,
                content: Content::Marker {
                    merged: self.merged.clone(),
                },
                records: RecordSet::new(),
            };
            return Some(Outgoing {
                upload: self.seal(crypto, UploadKind::Marker, &file),
                known: Known::Marker {
                    device: self.device().to_string(),
                    merged: self.merged.clone(),
                    time: now,
                    epoch,
                },
                taken: RecordSet::new(),
                new_keys: None,
            });
        }
        let covers = self.snapshot_due(now)?;
        Some(self.snapshot(crypto, covers, now))
    }

    /// A new epoch: a key sealed to the remaining devices, and its record listing them.
    fn new_epoch(&mut self, crypto: &dyn Crypto, now: u64) -> Outgoing {
        let epoch = self.current_keys().epoch + 1;
        let keys = EpochKeys::generate(crypto, epoch);
        let remaining = self.remaining_devices();
        let recovery = self.recovery_public_key().map(str::to_string);
        let recovery_key: Option<Key> = recovery
            .as_deref()
            .and_then(unb64)
            .and_then(|k| k.try_into().ok());
        let recipients: Vec<Key> = remaining
            .iter()
            .map(|(_, key)| *key)
            .chain(recovery_key)
            .collect();
        let bytes = keys::key_file(crypto, &keys, &recipients);
        let record = epoch_record_id(epoch);
        let recovery = recovery.map_or(Value::Null, Value::from);
        self.edit(&record, Kind::Epoch, EPOCH_RECOVERY, recovery, now);
        for (device, _) in &remaining {
            self.edit(
                &record,
                Kind::Epoch,
                &member_field(device),
                json!(true),
                now,
            );
        }
        Outgoing {
            upload: Upload {
                name: new_file_name(crypto),
                kind: UploadKind::Keys,
                bytes,
            },
            known: Known::Keys { epoch },
            taken: RecordSet::new(),
            new_keys: Some(keys),
        }
    }

    fn snapshot(&mut self, crypto: &dyn Crypto, covers: Seqs, now: u64) -> Outgoing {
        self.records.prune(now);
        let file = SyncFile {
            device: self.device().to_string(),
            seq: self.seq,
            time: now,
            content: Content::Snapshot {
                covers: covers.clone(),
            },
            records: self.records.clone(),
        };
        Outgoing {
            upload: self.seal(crypto, UploadKind::Snapshot, &file),
            known: Known::Snapshot {
                device: self.device().to_string(),
                covers,
                time: now,
                epoch: self.current_keys().epoch,
            },
            taken: RecordSet::new(),
            new_keys: None,
        }
    }

    fn seal(&self, crypto: &dyn Crypto, kind: UploadKind, file: &SyncFile) -> Upload {
        Upload {
            name: new_file_name(crypto),
            kind,
            bytes: seal_file(crypto, self.current_keys(), file),
        }
    }

    /// The route took the upload, at `cursor`.
    pub fn uploaded(&mut self, cursor: u64) {
        let Some(outgoing) = self.outgoing.take() else {
            return;
        };
        match &outgoing.known {
            Known::Change { seq, .. } => {
                self.seq = *seq;
                self.merged.insert(self.device().to_string(), *seq);
            }
            Known::Snapshot { .. } => self.snapshot_first = false,
            _ => {}
        }
        if let Some(keys) = outgoing.new_keys {
            self.add_keys(keys);
            // Everything is written again under the new key.
            self.snapshot_first = true;
        }
        // A cursor right after the last one read means nothing came in between.
        if cursor == self.cursor + 1 {
            self.cursor = cursor;
        }
        self.files.insert(outgoing.upload.name, outgoing.known);
    }

    /// Gives up on the upload: its edits wait for the next one. Only for an upload that won't be
    /// sent again as it is; after a failure the shell can't be sure about (no answer), it sends
    /// [`Engine::next_upload`]'s same upload again, which the route takes only once.
    pub fn upload_failed(&mut self) {
        if let Some(outgoing) = self.outgoing.take() {
            self.pending.merge_all(&outgoing.taken);
        }
    }

    /// The newest read marker of `device`: its file name, what it said, when, and its epoch.
    fn last_marker(&self, device: &str) -> Option<(&String, &Seqs, u64, u32)> {
        self.files
            .iter()
            .filter_map(|(name, k)| match k {
                Known::Marker {
                    device: d,
                    merged,
                    time,
                    epoch,
                } if d == device => Some((name, merged, *time, *epoch)),
                _ => None,
            })
            .max_by_key(|(name, _, time, _)| (*time, *name))
    }

    fn marker_due(&self, now: u64) -> bool {
        match self.last_marker(self.device()) {
            None => true,
            Some((_, merged, time, epoch)) => {
                let age = now.saturating_sub(time);
                epoch < self.current_keys().epoch
                    || age >= MARKER_MAX_MILLIS
                    || (merged != &self.merged && age >= MARKER_MIN_MILLIS)
            }
        }
    }

    /// The newest read marker of each device other than this one: what it merged, when, and
    /// in which epoch.
    fn others_markers(&self) -> BTreeMap<&str, (&Seqs, u64, u32)> {
        let mut out: BTreeMap<&str, (&Seqs, u64, u32)> = BTreeMap::new();
        for known in self.files.values() {
            if let Known::Marker {
                device,
                merged,
                time,
                epoch,
            } = known
            {
                if device != self.device() && out.get(device.as_str()).is_none_or(|m| m.1 < *time) {
                    out.insert(device, (merged, *time, *epoch));
                }
            }
        }
        out
    }

    /// The newest snapshot on the route: its file name, what it covers, when, and its epoch.
    fn newest_snapshot(&self) -> Option<(&String, &Seqs, u64, u32)> {
        self.files
            .iter()
            .filter_map(|(name, k)| match k {
                Known::Snapshot {
                    covers,
                    time,
                    epoch,
                    ..
                } => Some((name, covers, *time, *epoch)),
                _ => None,
            })
            .max_by_key(|(name, _, time, _)| (*time, *name))
    }

    /// The markers of the other devices that synced in the last 90 days and are still in the
    /// group (not removed, not left).
    fn active_markers(&self, now: u64) -> Vec<(&Seqs, u32)> {
        self.others_markers()
            .into_iter()
            .filter(|(_, (_, time, _))| time.saturating_add(INACTIVE_MILLIS) >= now)
            .filter(|(device, _)| {
                !self
                    .records
                    .get(device)
                    .is_some_and(|r| r.is_deleted() || device_left(r))
            })
            .map(|(_, (merged, _, epoch))| (merged, epoch))
            .collect()
    }

    /// What every active device has merged: per device, the lowest change file number among
    /// this device and the active devices' markers.
    fn merged_everywhere(&self, now: u64) -> Seqs {
        let mut everywhere = self.merged.clone();
        for (merged, _) in self.active_markers(now) {
            for (device, seq) in everywhere.iter_mut() {
                *seq = (*seq).min(merged.get(device).copied().unwrap_or(0));
            }
        }
        everywhere
    }

    /// The covers of a snapshot due at `now`, if one is.
    fn snapshot_due(&self, now: u64) -> Option<Seqs> {
        let covers = self.merged_everywhere(now);
        let covered =
            |seqs: &Seqs, device: &str, seq: u64| seqs.get(device).is_some_and(|&n| seq <= n);
        let in_snapshot = self.newest_snapshot().map(|(_, c, _, _)| c);
        let ready = self
            .files
            .values()
            .filter(|k| match k {
                Known::Change { device, seq, .. } => {
                    covered(&covers, device, *seq)
                        && !in_snapshot.is_some_and(|s| covered(s, device, *seq))
                }
                _ => false,
            })
            .count();
        (ready >= SNAPSHOT_AFTER_FILES).then_some(covers)
    }

    /// Files to delete at wall-clock `now`: once the newest snapshot is 7 days old, the change
    /// files and older snapshots it covers; once every active device writes in the current
    /// epoch and a snapshot of it is up, every file of older epochs; and this device's own
    /// superseded read markers.
    pub fn deletions(&self, now: u64) -> Vec<String> {
        let mut out = Vec::new();
        let epoch = self.current_keys().epoch;
        let newest = self.newest_snapshot();
        if let Some((newest, covers, time, _)) = newest {
            if time.saturating_add(SNAPSHOT_GRACE_MILLIS) <= now {
                let within = |seqs: &Seqs| {
                    seqs.iter()
                        .all(|(d, n)| covers.get(d).is_some_and(|c| n <= c))
                };
                for (name, known) in &self.files {
                    let delete = match known {
                        Known::Change { device, seq, .. } => {
                            covers.get(device).is_some_and(|&c| *seq <= c)
                        }
                        Known::Snapshot { covers: older, .. } => name != newest && within(older),
                        _ => false,
                    };
                    if delete {
                        out.push(name.clone());
                    }
                }
            }
        }
        let moved_on = newest.is_some_and(|(_, _, _, e)| e == epoch)
            && self
                .last_marker(self.device())
                .is_some_and(|m| m.3 == epoch)
            && self.active_markers(now).iter().all(|(_, e)| *e == epoch);
        if moved_on {
            for (name, known) in &self.files {
                let old = match known {
                    Known::Keys { epoch: e } => *e < epoch,
                    k => k.file_epoch().is_some_and(|e| e < epoch),
                };
                if old && !out.contains(name) {
                    out.push(name.clone());
                }
            }
        }
        if let Some((latest, _, _, _)) = self.last_marker(self.device()) {
            for (name, known) in &self.files {
                if matches!(known, Known::Marker { device, .. } if device == self.device())
                    && name != latest
                    && !out.contains(name)
                {
                    out.push(name.clone());
                }
            }
        }
        out
    }

    /// A file was deleted (or was already gone).
    pub fn deleted(&mut self, name: &str) {
        self.files.remove(name);
    }

    /// The route lost this group's files (the sync store answered `no_group`, or the folder is
    /// empty): read it again from the start, and upload a snapshot of everything first.
    pub fn route_lost(&mut self) {
        self.upload_failed();
        self.cursor = 0;
        self.files.clear();
        self.snapshot_first = true;
    }

    // ------------------------------------------------------------------------- saving

    /// The engine's state for the shell to save, without any keys: those go in the system's
    /// keychain ([`Engine::all_keys`]), and [`Engine::load`] takes them back.
    pub fn save(&self) -> String {
        let mut pending = self.pending.clone();
        if let Some(o) = &self.outgoing {
            pending.merge_all(&o.taken);
        }
        let records = |set: &RecordSet| set.records().map(record_json).collect::<Vec<_>>();
        let files: serde_json::Map<String, Value> = self
            .files
            .iter()
            .map(|(name, k)| (name.clone(), known_json(k)))
            .collect();
        json!({
            "version": 1,
            "device": self.device(),
            "clock": stamp_json(&self.clock.last()),
            "records": records(&self.records),
            "pending": records(&pending),
            "seq": self.seq,
            "cursor": self.cursor,
            "files": files,
            "merged": seqs_json(&self.merged),
            "snapshot_first": self.snapshot_first,
        })
        .to_string()
    }

    /// An engine from [`Engine::save`]'s state and the keys from the keychain.
    pub fn load(
        saved: &str,
        device_key: DeviceKey,
        keys: Vec<EpochKeys>,
    ) -> Result<Engine, LoadError> {
        let bad = |what: &str| LoadError(what.to_string());
        let v: Value = serde_json::from_str(saved).map_err(|_| bad("not JSON"))?;
        if v["version"] != 1 {
            return Err(bad("version"));
        }
        if keys.is_empty() {
            return Err(bad("no keys"));
        }
        let device = v["device"].as_str().ok_or_else(|| bad("device"))?;
        let clock = parse_stamp(&v["clock"]).map_err(|_| bad("clock"))?;
        let records = |name: &str| -> Result<RecordSet, LoadError> {
            let mut set = RecordSet::new();
            for r in v[name].as_array().ok_or_else(|| bad(name))? {
                set.merge(&parse_record(r).map_err(|_| bad(name))?);
            }
            Ok(set)
        };
        let (merged_records, pending) = (records("records")?, records("pending")?);
        let files = v["files"]
            .as_object()
            .ok_or_else(|| bad("files"))?
            .iter()
            .map(|(name, k)| Ok((name.clone(), parse_known(k).ok_or_else(|| bad("files"))?)))
            .collect::<Result<_, LoadError>>()?;
        let mut engine = Engine {
            clock: Clock::resume(device, &clock),
            device_key,
            keys: BTreeMap::new(),
            records: merged_records,
            pending,
            outgoing: None,
            seq: v["seq"].as_u64().ok_or_else(|| bad("seq"))?,
            cursor: v["cursor"].as_u64().ok_or_else(|| bad("cursor"))?,
            files,
            merged: parse_seqs(&v["merged"], "merged").map_err(|_| bad("merged"))?,
            snapshot_first: v["snapshot_first"]
                .as_bool()
                .ok_or_else(|| bad("snapshot_first"))?,
        };
        keys.into_iter().for_each(|k| engine.add_keys(k));
        Ok(engine)
    }
}

fn device_left(record: &Record) -> bool {
    record.value(DEVICE_LEFT) == Some(&json!(true))
}

fn known_json(k: &Known) -> Value {
    match k {
        Known::Change { device, seq, epoch } => {
            json!({"type": "change", "device": device, "seq": seq, "epoch": epoch})
        }
        Known::Snapshot {
            device,
            covers,
            time,
            epoch,
        } => json!({"type": "snapshot", "device": device, "covers": seqs_json(covers),
                    "time": time, "epoch": epoch}),
        Known::Marker {
            device,
            merged,
            time,
            epoch,
        } => json!({"type": "marker", "device": device, "merged": seqs_json(merged),
                    "time": time, "epoch": epoch}),
        Known::Keys { epoch } => json!({"type": "keys", "epoch": epoch}),
        Known::Unreadable => json!({"type": "unreadable"}),
    }
}

fn parse_known(v: &Value) -> Option<Known> {
    let device = || v["device"].as_str().map(str::to_string);
    let seqs = |name: &str| parse_seqs(&v[name], name).ok();
    let epoch = || u32::try_from(v["epoch"].as_u64()?).ok();
    Some(match v["type"].as_str()? {
        "change" => Known::Change {
            device: device()?,
            seq: v["seq"].as_u64()?,
            epoch: epoch()?,
        },
        "snapshot" => Known::Snapshot {
            device: device()?,
            covers: seqs("covers")?,
            time: v["time"].as_u64()?,
            epoch: epoch()?,
        },
        "marker" => Known::Marker {
            device: device()?,
            merged: seqs("merged")?,
            time: v["time"].as_u64()?,
            epoch: epoch()?,
        },
        "keys" => Known::Keys { epoch: epoch()? },
        "unreadable" => Known::Unreadable,
        _ => return None,
    })
}

#[cfg(test)]
mod tests {
    use super::super::crypto::fake::FakeCrypto;
    use super::*;

    use crate::sync::clock::Stamp;

    const MIN: u64 = 60 * 1000;
    const HOUR: u64 = 60 * MIN;
    const T0: u64 = 1_700_000_000_000;

    /// A route in memory: files in cursor order.
    #[derive(Default)]
    struct Route {
        files: Vec<(FileEntry, Vec<u8>)>,
        cursor: u64,
    }

    impl Route {
        fn put(&mut self, name: &str, bytes: Vec<u8>) -> u64 {
            if let Some((e, _)) = self.files.iter().find(|(e, _)| e.name == name) {
                return e.cursor;
            }
            self.cursor += 1;
            let entry = FileEntry {
                name: name.to_string(),
                cursor: self.cursor,
                size: bytes.len() as u64,
            };
            self.files.push((entry, bytes));
            self.cursor
        }

        fn delete(&mut self, name: &str) {
            self.files.retain(|(e, _)| e.name != name);
        }

        fn names(&self) -> Vec<&str> {
            self.files.iter().map(|(e, _)| e.name.as_str()).collect()
        }

        /// Everything a device does in one check: read, upload, clean up. Returns the kinds it
        /// uploaded.
        fn sync(&mut self, c: &FakeCrypto, e: &mut Engine, now: u64) -> Vec<UploadKind> {
            let after = e.cursor();
            let listed: Vec<_> = self
                .files
                .iter()
                .filter(|(f, _)| f.cursor > after)
                .cloned()
                .collect();
            for (entry, bytes) in listed {
                if e.listed(&entry) {
                    e.received(c, &entry, &bytes, now);
                }
            }
            let mut kinds = Vec::new();
            while let Some(upload) = e.next_upload(c, now) {
                let cursor = self.put(&upload.name, upload.bytes);
                e.uploaded(cursor);
                kinds.push(upload.kind);
            }
            for name in e.deletions(now) {
                self.delete(&name);
                e.deleted(&name);
            }
            kinds
        }
    }

    fn group(c: &FakeCrypto) -> EpochKeys {
        EpochKeys::derive(c, 1, [7; 32])
    }

    fn device(c: &FakeCrypto, name: &str) -> Engine {
        Engine::new(name, DeviceKey::generate(c), group(c))
    }

    fn title(e: &Engine, id: &str) -> Option<String> {
        e.records()
            .get(id)
            .and_then(|r| r.text("title"))
            .map(str::to_string)
    }

    fn change_files_of(e: &Engine, who: &str) -> usize {
        e.files()
            .values()
            .filter(|k| matches!(k, Known::Change { device, .. } if device == who))
            .count()
    }

    #[test]
    fn edits_travel_both_ways_and_are_uploaded_once() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (device(&c, "a"), device(&c, "b"));

        assert!(a.edit("b1", Kind::Bookmark, "title", json!("Hello"), T0));
        assert!(a.has_pending());
        assert_eq!(
            route.sync(&c, &mut a, T0),
            [UploadKind::Change, UploadKind::Marker]
        );
        assert!(!a.has_pending());

        route.sync(&c, &mut b, T0 + 1);
        assert_eq!(title(&b, "b1").as_deref(), Some("Hello"));
        assert_eq!(b.merged().get("a"), Some(&1));

        b.edit("b1", Kind::Bookmark, "title", json!("Renamed"), T0 + 2);
        let kinds = route.sync(&c, &mut b, T0 + 2);
        assert_eq!(kinds, [UploadKind::Change]);
        route.sync(&c, &mut a, T0 + 3);
        assert_eq!(title(&a, "b1").as_deref(), Some("Renamed"));

        // b's change file holds only its own edit: a's record came from a.
        let (entry, bytes) = route.files[3].clone();
        let file = open_file(&c, &group(&c), &bytes).unwrap();
        assert_eq!(file.device, "b");
        assert_eq!(file.seq, 1);
        assert_eq!(file.content, Content::Change);
        assert_eq!(
            file.records
                .get("b1")
                .unwrap()
                .fields
                .keys()
                .collect::<Vec<_>>(),
            ["title"]
        );
        assert_eq!(
            a.files().get(&entry.name),
            Some(&Known::Change {
                device: "b".into(),
                seq: 1,
                epoch: 1
            })
        );
        // Nothing left to do.
        assert!(route.sync(&c, &mut a, T0 + 4).is_empty());
        assert!(a.delete("b1", Kind::Bookmark, T0 + 5));
        route.sync(&c, &mut a, T0 + 5);
        route.sync(&c, &mut b, T0 + 6);
        assert!(b.records().get("b1").unwrap().is_deleted());
    }

    #[test]
    fn a_device_skips_its_own_files_and_moves_its_cursor() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = device(&c, "a");
        a.edit("x", Kind::Setting, "value", json!(1), T0);
        route.sync(&c, &mut a, T0);
        assert_eq!(a.cursor(), 2);
        // Someone else uploads between this device's two uploads: its cursor waits for it.
        let mut b = device(&c, "b");
        b.edit("y", Kind::Setting, "value", json!(2), T0);
        route.sync(&c, &mut b, T0);
        a.edit("x", Kind::Setting, "value", json!(3), T0 + 1);
        let up = a.next_upload(&c, T0 + 1).unwrap();
        let cursor = route.put(&up.name, up.bytes);
        a.uploaded(cursor);
        assert_eq!(a.cursor(), 2);
        route.sync(&c, &mut a, T0 + 2);
        assert_eq!(
            a.records().get("y").unwrap().value("value"),
            Some(&json!(2))
        );
        // Its own file was listed after b's and skipped, not fetched.
        let (own, _) = route.files.last().unwrap().clone();
        assert_eq!(a.cursor(), own.cursor);
        assert!(!a.listed(&own));
    }

    #[test]
    fn an_upload_is_retried_as_is_and_given_up_on_only_when_told() {
        let c = FakeCrypto::default();
        let mut a = device(&c, "a");
        a.edit("x", Kind::Setting, "value", json!(1), T0);
        let first = a.next_upload(&c, T0).unwrap();
        a.edit("x", Kind::Setting, "value", json!(2), T0 + 1);
        assert_eq!(a.next_upload(&c, T0 + 1), Some(first.clone()));
        a.upload_failed();
        let again = a.next_upload(&c, T0 + 2).unwrap();
        assert_ne!(again.name, first.name);
        let file = open_file(&c, &group(&c), &again.bytes).unwrap();
        assert_eq!(file.seq, 1);
        assert_eq!(
            file.records.get("x").unwrap().value("value"),
            Some(&json!(2))
        );
        a.uploaded(1);
        assert_eq!(a.merged().get("a"), Some(&1));
        // Confirming or giving up with nothing outgoing does nothing.
        a.uploaded(9);
        a.upload_failed();
        assert_eq!(a.cursor(), 1);
    }

    #[test]
    fn read_markers_follow_what_was_merged_but_not_too_often() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (device(&c, "a"), device(&c, "b"));
        assert_eq!(route.sync(&c, &mut a, T0), [UploadKind::Marker]);
        assert!(route.sync(&c, &mut a, T0 + MIN).is_empty());

        b.edit("x", Kind::Setting, "value", json!(1), T0);
        route.sync(&c, &mut b, T0);
        // Merged something new, but the last marker is too recent.
        assert!(route.sync(&c, &mut a, T0 + 5 * MIN).is_empty());
        assert_eq!(route.sync(&c, &mut a, T0 + 10 * MIN), [UploadKind::Marker]);
        // The old marker is deleted.
        let markers = a
            .files()
            .values()
            .filter(|k| matches!(k, Known::Marker { device, .. } if device == "a"))
            .count();
        assert_eq!(markers, 1);
        // Nothing new: renewed once a day.
        assert!(route.sync(&c, &mut a, T0 + 10 * MIN + DAY - 1).is_empty());
        assert_eq!(
            route.sync(&c, &mut a, T0 + 10 * MIN + DAY),
            [UploadKind::Marker]
        );
    }

    /// Makes `n` change files on `who`, each with one edit, synced as it goes.
    fn changes(c: &FakeCrypto, route: &mut Route, who: &mut Engine, n: usize, now: u64) {
        for i in 0..n {
            let id = format!("{}{i}", who.device());
            who.edit(
                &id,
                Kind::Bookmark,
                "title",
                json!(format!("{i} at {now}")),
                now,
            );
            route.sync(c, who, now);
        }
    }

    #[test]
    fn a_snapshot_comes_once_every_active_device_merged_enough() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (device(&c, "a"), device(&c, "b"));
        route.sync(&c, &mut b, T0);
        changes(&c, &mut route, &mut a, SNAPSHOT_AFTER_FILES, T0);
        // b hasn't merged them yet: no snapshot.
        assert!(!route
            .sync(&c, &mut a, T0 + MIN)
            .contains(&UploadKind::Snapshot));

        route.sync(&c, &mut b, T0 + 20 * MIN);
        // a also renews its marker, since it merged its own files since the last one.
        let kinds = route.sync(&c, &mut a, T0 + 21 * MIN);
        assert_eq!(kinds, [UploadKind::Marker, UploadKind::Snapshot]);
        // b merged the snapshot too: no second one.
        assert!(!route
            .sync(&c, &mut b, T0 + 22 * MIN)
            .contains(&UploadKind::Snapshot));
        assert!(!route
            .sync(&c, &mut a, T0 + 23 * MIN)
            .contains(&UploadKind::Snapshot));
        assert_eq!(change_files_of(&b, "a"), SNAPSHOT_AFTER_FILES);

        // 7 days later the covered change files go, on whichever device checks.
        route.sync(&c, &mut b, T0 + 21 * MIN + SNAPSHOT_GRACE_MILLIS - 1);
        assert_eq!(change_files_of(&b, "a"), SNAPSHOT_AFTER_FILES);
        route.sync(&c, &mut b, T0 + 21 * MIN + SNAPSHOT_GRACE_MILLIS);
        assert_eq!(change_files_of(&b, "a"), 0);
        let left = route.names().len();
        assert!(left <= 4, "{left} files left: a snapshot and markers");

        // A new device reads it all from the snapshot.
        let mut c3 = device(&c, "c");
        route.sync(&c, &mut c3, T0 + 8 * DAY);
        for i in 0..SNAPSHOT_AFTER_FILES {
            assert!(c3.records().get(&format!("a{i}")).is_some(), "a{i}");
        }
        assert_eq!(c3.merged().get("a"), Some(&(SNAPSHOT_AFTER_FILES as u64)));
    }

    #[test]
    fn a_newer_snapshot_replaces_an_older_one() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = device(&c, "a");
        changes(&c, &mut route, &mut a, SNAPSHOT_AFTER_FILES, T0);
        assert_eq!(
            a.files()
                .values()
                .filter(|k| matches!(k, Known::Snapshot { .. }))
                .count(),
            1
        );
        changes(&c, &mut route, &mut a, SNAPSHOT_AFTER_FILES, T0 + DAY);
        assert_eq!(
            a.files()
                .values()
                .filter(|k| matches!(k, Known::Snapshot { .. }))
                .count(),
            2
        );
        route.sync(&c, &mut a, T0 + DAY + SNAPSHOT_GRACE_MILLIS);
        assert_eq!(
            a.files()
                .values()
                .filter(|k| matches!(k, Known::Snapshot { .. }))
                .count(),
            1
        );
        assert_eq!(change_files_of(&a, "a"), 0);
    }

    #[test]
    fn an_inactive_device_no_longer_holds_snapshots_back() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (device(&c, "a"), device(&c, "b"));
        route.sync(&c, &mut b, T0);
        let later = T0 + INACTIVE_MILLIS;
        changes(&c, &mut route, &mut a, SNAPSHOT_AFTER_FILES, later);
        assert!(!a
            .files()
            .values()
            .any(|k| matches!(k, Known::Snapshot { .. })));
        let kinds = route.sync(&c, &mut a, later + MIN + 1);
        assert_eq!(kinds, [UploadKind::Snapshot]);
    }

    #[test]
    fn a_route_that_lost_everything_gets_a_snapshot_first() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = device(&c, "a");
        a.edit("x", Kind::Setting, "value", json!(1), T0);
        route.sync(&c, &mut a, T0);
        a.edit("y", Kind::Setting, "value", json!(2), T0 + 1);
        let held = a.next_upload(&c, T0 + 1).unwrap();
        assert_eq!(held.kind, UploadKind::Change);

        let mut empty = Route::default();
        a.route_lost();
        assert_eq!(a.cursor(), 0);
        assert!(a.files().is_empty());
        let kinds = empty.sync(&c, &mut a, T0 + 2);
        assert_eq!(kinds[0], UploadKind::Snapshot);
        assert!(kinds.contains(&UploadKind::Change));

        let mut b = device(&c, "b");
        empty.sync(&c, &mut b, T0 + 3);
        assert!(b.records().get("x").is_some());
        assert!(b.records().get("y").is_some());
    }

    #[test]
    fn key_files_add_epochs_or_say_the_device_was_removed() {
        let c = FakeCrypto::default();
        let a_key = DeviceKey::generate(&c);
        let mut a = Engine::new("a", a_key.clone(), group(&c));
        let entry = |n: u64| FileEntry {
            name: format!("k{n}"),
            cursor: n,
            size: 0,
        };

        let epoch2 = EpochKeys::generate(&c, 2);
        let sealed = keys::key_file(&c, &epoch2, &[a_key.public]);
        assert_eq!(a.received(&c, &entry(1), &sealed, T0), Received::Read);
        assert_eq!(a.current_keys().epoch, 2);
        assert_eq!(a.files().get("k1"), Some(&Known::Keys { epoch: 2 }));

        // Files of the new epoch are read with its keys.
        let file = SyncFile {
            device: "b".into(),
            seq: 1,
            time: T0,
            content: Content::Change,
            records: RecordSet::new(),
        };
        let bytes = seal_file(&c, &epoch2, &file);
        assert_eq!(a.received(&c, &entry(2), &bytes, T0), Received::Read);

        let other = DeviceKey::generate(&c);
        let old = keys::key_file(&c, &EpochKeys::generate(&c, 1), &[other.public]);
        assert_eq!(a.received(&c, &entry(3), &old, T0), Received::Read);
        let newer = keys::key_file(&c, &EpochKeys::generate(&c, 3), &[other.public]);
        assert_eq!(a.received(&c, &entry(4), &newer, T0), Received::Removed);
        assert!(matches!(
            a.received(&c, &entry(5), &[b'K', 9, 0, 0, 0, 1], T0),
            Received::Unreadable(_)
        ));
        assert_eq!(a.files().get("k5"), Some(&Known::Unreadable));
        assert_eq!(a.cursor(), 5);
    }

    #[test]
    fn files_it_cannot_read_are_left_alone() {
        let c = FakeCrypto::default();
        let mut a = device(&c, "a");
        let entry = |name: &str, cursor| FileEntry {
            name: name.into(),
            cursor,
            size: 0,
        };
        assert_eq!(
            a.received(&c, &entry("short", 1), &[1, 2, 3], T0),
            Received::Unreadable(FileError::Truncated)
        );
        let file = SyncFile {
            device: "b".into(),
            seq: 1,
            time: T0,
            content: Content::Change,
            records: RecordSet::new(),
        };
        let unknown_epoch = seal_file(&c, &EpochKeys::generate(&c, 5), &file);
        assert_eq!(
            a.received(&c, &entry("future", 2), &unknown_epoch, T0),
            Received::Unreadable(FileError::Epoch(5))
        );
        let other = SyncFile {
            content: Content::Other("later".into()),
            ..file
        };
        let later = seal_file(&c, &group(&c), &other);
        assert_eq!(
            a.received(&c, &entry("later", 3), &later, T0),
            Received::Read
        );
        for name in ["short", "future", "later"] {
            assert_eq!(a.files().get(name), Some(&Known::Unreadable));
        }
        assert!(!a.listed(&entry("later", 3)));
        a.gone(&entry("missing", 7));
        assert_eq!(a.cursor(), 7);
        a.deleted("later");
        assert!(a.listed(&entry("later", 3)));
    }

    #[test]
    fn received_says_whether_the_records_changed() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (device(&c, "a"), device(&c, "b"));
        a.edit("x", Kind::Setting, "value", json!(1), T0);
        route.sync(&c, &mut a, T0);
        let (change, bytes) = route.files[0].clone();
        assert_eq!(b.received(&c, &change, &bytes, T0), Received::Changed);
        let (marker, bytes) = route.files[1].clone();
        assert_eq!(b.received(&c, &marker, &bytes, T0), Received::Read);
    }

    #[test]
    fn a_device_never_reuses_its_own_numbers() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let key = DeviceKey::generate(&c);
        let mut before = Engine::new("a", key.clone(), group(&c));
        changes(&c, &mut route, &mut before, 3, T0);
        // The same device, its saved state lost.
        let mut after = Engine::new("a", key, group(&c));
        route.sync(&c, &mut after, T0 + 1);
        after.edit("z", Kind::Setting, "value", json!(1), T0 + 2);
        let up = after.next_upload(&c, T0 + 2).unwrap();
        assert_eq!(open_file(&c, &group(&c), &up.bytes).unwrap().seq, 4);
    }

    #[test]
    fn remote_stamps_move_the_clock() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (device(&c, "a"), device(&c, "b"));
        a.edit("x", Kind::Setting, "value", json!("a"), T0 + 1000);
        route.sync(&c, &mut a, T0 + 1000);
        route.sync(&c, &mut b, T0);
        // b's clock is behind, but its edit still beats the one it saw.
        b.edit("x", Kind::Setting, "value", json!("b"), T0);
        route.sync(&c, &mut b, T0);
        route.sync(&c, &mut a, T0 + 2000);
        assert_eq!(
            a.records().get("x").unwrap().value("value"),
            Some(&json!("b"))
        );
    }

    #[test]
    fn saved_state_loads_back_with_the_keys() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let key = DeviceKey::generate(&c);
        let mut a = Engine::new("a", key.clone(), group(&c));
        let mut b = device(&c, "b");
        changes(&c, &mut route, &mut b, SNAPSHOT_AFTER_FILES, T0);
        a.edit("x", Kind::Setting, "value", json!(1), T0);
        route.sync(&c, &mut a, T0);
        a.edit("y", Kind::Setting, "value", json!(2), T0 + 1);
        // An upload in flight when saving goes back to pending.
        a.next_upload(&c, T0 + 1).unwrap();
        a.route_lost();
        a.edit("z", Kind::Setting, "value", json!(3), T0 + 2);
        let keys_file = keys::key_file(&c, &group(&c), &[key.public]);
        a.received(
            &c,
            &FileEntry {
                name: "k".into(),
                cursor: 1,
                size: 0,
            },
            &keys_file,
            T0,
        );
        a.received(
            &c,
            &FileEntry {
                name: "bad".into(),
                cursor: 2,
                size: 0,
            },
            &[0],
            T0,
        );

        let saved = a.save();
        let loaded = Engine::load(&saved, key.clone(), vec![group(&c)]).unwrap();
        assert_eq!(loaded.save(), saved);
        assert_eq!(loaded.records(), a.records());
        assert_eq!(loaded.files(), a.files());
        assert!(loaded.has_pending());
        assert_eq!(loaded.device(), "a");

        let mut b_loaded = Engine::load(&b.save(), key.clone(), vec![group(&c)]).unwrap();
        assert_eq!(b_loaded.files(), b.files());
        assert_eq!(b_loaded.merged(), b.merged());
        // Its clock goes on after the saved one.
        b_loaded.edit("w", Kind::Setting, "value", json!(0), 0);
        assert!(
            b_loaded.records().get("w").unwrap().fields["value"]
                .stamp
                .millis
                >= T0
        );

        for (bad, why) in [
            ("nope", "not JSON"),
            (r#"{"version": 2}"#, "version"),
            (r#"{"version": 1}"#, "device"),
            (r#"{"version": 1, "device": "a"}"#, "clock"),
            (
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"]}"#,
                "records",
            ),
            (
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [{"id": 1}]}"#,
                "records",
            ),
            (
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [], "pending": []}"#,
                "files",
            ),
            (
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [], "pending": [], "files": {"f": {"type": "what"}}}"#,
                "files",
            ),
            (
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [], "pending": [], "files": {}}"#,
                "seq",
            ),
            (
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [], "pending": [], "files": {}, "seq": 0}"#,
                "cursor",
            ),
            (
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [], "pending": [], "files": {}, "seq": 0, "cursor": 0}"#,
                "merged",
            ),
            (
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [], "pending": [], "files": {}, "seq": 0, "cursor": 0, "merged": {}}"#,
                "snapshot_first",
            ),
        ] {
            let err = Engine::load(bad, key.clone(), vec![group(&c)]).unwrap_err();
            assert_eq!(err, LoadError(why.into()), "{bad}");
        }
        assert_eq!(
            Engine::load(&saved, key, vec![]).unwrap_err(),
            LoadError("no keys".into())
        );
    }

    #[test]
    fn known_files_round_trip_through_json() {
        let seqs: Seqs = [("a".to_string(), 2)].into();
        for k in [
            Known::Change {
                device: "a".into(),
                seq: 1,
                epoch: 1,
            },
            Known::Snapshot {
                device: "a".into(),
                covers: seqs.clone(),
                time: 5,
                epoch: 2,
            },
            Known::Marker {
                device: "a".into(),
                merged: seqs,
                time: 6,
                epoch: 3,
            },
            Known::Keys { epoch: 3 },
            Known::Unreadable,
        ] {
            assert_eq!(parse_known(&known_json(&k)), Some(k));
        }
        assert_eq!(
            parse_known(&json!({"type": "keys", "epoch": 1u64 << 40})),
            None
        );
        assert_eq!(parse_known(&json!({"type": "change", "seq": 1})), None);
    }

    /// A device with its own key that registered itself.
    fn registered(c: &FakeCrypto, name: &str, now: u64) -> Engine {
        let mut e = device(c, name);
        e.register(
            &format!("{name}'s device"),
            "macos",
            &format!("hash-{name}"),
            now,
        );
        e
    }

    /// Syncs every device in turn, `rounds` times, a minute apart from `now`.
    fn settle(
        c: &FakeCrypto,
        route: &mut Route,
        devices: &mut [&mut Engine],
        now: u64,
        rounds: u64,
    ) {
        for round in 0..rounds {
            for d in devices.iter_mut() {
                route.sync(c, d, now + round * 11 * MIN);
            }
        }
    }

    fn epoch_of(e: &Engine) -> u32 {
        e.current_keys().epoch
    }

    #[test]
    fn setting_the_same_value_writes_nothing() {
        let c = FakeCrypto::default();
        let mut e = device(&c, "a");
        assert!(e.edit("x", Kind::Setting, "value", json!(1), T0));
        let mut route = Route::default();
        route.sync(&c, &mut e, T0);
        assert!(!e.edit("x", Kind::Setting, "value", json!(1), T0 + 1));
        assert!(!e.has_pending());
        assert!(e.edit("x", Kind::Setting, "value", json!(2), T0 + 2));
        // A deleted record's field can still be written (it stays deleted).
        e.delete("x", Kind::Setting, T0 + 3);
        assert!(e.edit("x", Kind::Setting, "value", json!(2), T0 + 4));
    }

    #[test]
    fn mirror_edits_apply_as_local_edits() {
        use crate::sync::mirror::Edit;
        let c = FakeCrypto::default();
        let mut e = device(&c, "a");
        let edits = vec![
            Edit::Set {
                id: "b1".into(),
                kind: Kind::Bookmark,
                field: "title".into(),
                value: json!("T"),
            },
            Edit::Delete {
                id: "b2".into(),
                kind: Kind::Bookmark,
            },
        ];
        assert!(e.apply(&edits, T0));
        assert!(e.has_pending());
        assert_eq!(title(&e, "b1").as_deref(), Some("T"));
        assert!(e.records().get("b2").unwrap().is_deleted());
        assert!(!e.apply(&[], T0));
    }

    #[test]
    fn a_joined_device_has_every_epoch_it_was_given() {
        let c = FakeCrypto::default();
        let keys = vec![group(&c), EpochKeys::derive(&c, 2, [9; 32])];
        let key = DeviceKey::generate(&c);
        let e = Engine::joined("n", key.clone(), keys).unwrap();
        assert_eq!(e.device_key(), &key);
        assert_eq!(e.current_keys().epoch, 2);
        assert_eq!(e.all_keys().len(), 2);
        assert!(Engine::joined("n", DeviceKey::generate(&c), vec![]).is_none());
    }

    #[test]
    fn devices_are_listed_this_one_first() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        let list = b.devices(T0 + DAY);
        assert_eq!(list.len(), 2);
        assert_eq!(list[0].id, "b");
        assert!(list[0].this_device);
        assert_eq!(list[1].name, "a's device");
        assert_eq!(list[1].platform, "macos");
        assert!(list[1].last_synced.is_some());
        assert!(!list[1].inactive && !list[1].wrong_clock);
        // Ninety days later a looks inactive from b.
        let later = b.devices(T0 + INACTIVE_MILLIS + 12 * MIN);
        assert!(later[1].inactive);
    }

    #[test]
    fn a_device_can_be_named_from_any_device_and_every_device_shows_it() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        // b names a, and itself.
        assert!(b.rename_device("a", "  My   work laptop ", T0 + MIN));
        assert!(b.rename_device("b", "Phone", T0 + MIN));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + MIN, 2);
        let on_a = a.devices(T0 + MIN);
        assert_eq!(on_a[0].name, "My work laptop");
        assert!(on_a.iter().any(|d| d.id == "b" && d.name == "Phone"));
        // Nothing to name, or no such device: nothing changes.
        assert!(!b.rename_device("a", " \t ", T0 + 2 * MIN));
        assert!(!b.rename_device("nobody", "Ghost", T0 + 2 * MIN));
        assert_eq!(b.devices(T0 + 2 * MIN)[1].name, "My work laptop");
    }

    #[test]
    fn a_device_name_is_cleaned_and_cut() {
        assert_eq!(
            clean_device_name("My work laptop"),
            Some("My work laptop".into())
        );
        assert_eq!(clean_device_name(" a\n\tb\u{7}c "), Some("a b c".into()));
        assert_eq!(clean_device_name("   "), None);
        assert_eq!(clean_device_name(""), None);
        let long = "é".repeat(50);
        assert_eq!(
            clean_device_name(&long).unwrap().chars().count(),
            DEVICE_NAME_MAX
        );
        // A cut that ends on a space doesn't keep it.
        let spaced = format!("{} b", "a".repeat(DEVICE_NAME_MAX - 1));
        assert_eq!(
            clean_device_name(&spaced),
            Some("a".repeat(DEVICE_NAME_MAX - 1))
        );
    }

    #[test]
    fn a_device_whose_stamps_run_ahead_has_a_wrong_clock() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0 + 3 * DAY);
        let mut b = registered(&c, "b", T0);
        route.sync(&c, &mut a, T0 + 3 * DAY);
        route.sync(&c, &mut b, T0);
        let list = b.devices(T0);
        assert!(list.iter().any(|d| d.id == "a" && d.wrong_clock));
        assert!(list.iter().any(|d| d.id == "b" && !d.wrong_clock));
    }

    #[test]
    fn removing_a_device_starts_an_epoch_without_it() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut lost) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "c", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut lost], T0, 2);
        assert_eq!(a.remove("c", T0 + HOUR), Some("hash-c".into()));
        assert_eq!(a.remove("a", T0 + HOUR), None);
        assert_eq!(a.remove("nobody", T0 + HOUR), None);

        let kinds = route.sync(&c, &mut a, T0 + HOUR);
        assert_eq!(kinds[..2], [UploadKind::Keys, UploadKind::Snapshot]);
        assert_eq!(epoch_of(&a), 2);
        assert_eq!(a.all_keys().len(), 2);

        route.sync(&c, &mut b, T0 + HOUR + MIN);
        assert_eq!(epoch_of(&b), 2);
        assert_eq!(b.current_keys(), a.current_keys());
        assert!(b.devices(T0 + HOUR).iter().all(|d| d.id != "c"));

        // The removed device (on own storage it can still read the folder) learns it.
        let after = lost.cursor();
        let listed: Vec<_> = route
            .files
            .iter()
            .filter(|(f, _)| f.cursor > after)
            .cloned()
            .collect();
        let results: Vec<Received> = listed
            .iter()
            .map(|(entry, bytes)| lost.received(&c, entry, bytes, T0 + 2 * HOUR))
            .collect();
        assert!(results.contains(&Received::Removed));
        assert!(results.contains(&Received::Unreadable(FileError::Epoch(2))));

        // Once a and b both write in epoch 2, the files of epoch 1 go.
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR, 2);
        assert!(a
            .files()
            .values()
            .all(|k| k.file_epoch().is_none_or(|e| e == 2)));
        assert!(!a.files().values().any(|k| *k == Known::Keys { epoch: 1 }));
        // Nothing more to rotate.
        assert!(!route
            .sync(&c, &mut b, T0 + 3 * HOUR)
            .contains(&UploadKind::Keys));
    }

    #[test]
    fn a_removed_device_uploads_nothing() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        a.remove("b", T0 + HOUR);
        // b reads its own record's delete.
        b.edit("x", Kind::Setting, "value", json!(1), T0 + HOUR);
        let mut deletion = RecordSet::new();
        deletion.merge(a.records().get("b").unwrap());
        let file = SyncFile {
            device: "a".into(),
            seq: 9,
            time: T0,
            content: Content::Change,
            records: deletion,
        };
        let entry = FileEntry {
            name: "del".into(),
            cursor: 100,
            size: 0,
        };
        b.received(&c, &entry, &seal_file(&c, &group(&c), &file), T0 + HOUR);
        assert!(b.is_removed());
        assert_eq!(b.next_upload(&c, T0 + HOUR), None);
    }

    #[test]
    fn a_device_that_leaves_is_left_out_of_the_next_epoch() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        b.leave(T0 + HOUR);
        let kinds = route.sync(&c, &mut b, T0 + HOUR);
        // The leaving device doesn't start the new epoch itself.
        assert!(!kinds.contains(&UploadKind::Keys));
        assert_eq!(epoch_of(&b), 1);
        assert_eq!(a.devices(T0).len(), 2);
        let kinds = route.sync(&c, &mut a, T0 + HOUR + MIN);
        assert!(kinds.contains(&UploadKind::Keys));
        assert_eq!(epoch_of(&a), 2);
        assert_eq!(a.devices(T0 + HOUR).len(), 1);
        // b can't read the new epoch.
        let after = b.cursor();
        let results: Vec<Received> = route
            .files
            .clone()
            .iter()
            .filter(|(f, _)| f.cursor > after)
            .map(|(entry, bytes)| b.received(&c, entry, bytes, T0 + 2 * HOUR))
            .collect();
        assert!(results.contains(&Received::Removed));
    }

    #[test]
    fn two_devices_starting_the_same_epoch_end_up_writing_with_one_key() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut gone) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "c", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut gone], T0, 2);
        // Both remove c before either sees the other.
        a.remove("c", T0 + HOUR);
        b.remove("c", T0 + HOUR);
        let up_a = a.next_upload(&c, T0 + HOUR).unwrap();
        let up_b = b.next_upload(&c, T0 + HOUR).unwrap();
        assert_eq!(
            (up_a.kind.clone(), up_b.kind.clone()),
            (UploadKind::Keys, UploadKind::Keys)
        );
        let ca = route.put(&up_a.name, up_a.bytes);
        a.uploaded(ca);
        let cb = route.put(&up_b.name, up_b.bytes);
        b.uploaded(cb);
        assert_ne!(a.current_keys(), b.current_keys());
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR, 3);
        assert_eq!(a.current_keys(), b.current_keys());
        assert_eq!(a.all_keys().len(), 3);
        // Each one's edits under either key reach the other.
        a.edit("from-a", Kind::Setting, "value", json!(1), T0 + 3 * HOUR);
        b.edit("from-b", Kind::Setting, "value", json!(2), T0 + 3 * HOUR);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 3 * HOUR, 2);
        assert!(a.records().get("from-b").is_some());
        assert!(b.records().get("from-a").is_some());

        // Both keys come back from the keychain.
        let loaded = Engine::load(&a.save(), DeviceKey::generate(&c), a.all_keys()).unwrap();
        assert_eq!(loaded.current_keys(), a.current_keys());
        assert_eq!(loaded.all_keys().len(), 3);
    }

    #[test]
    fn a_device_admitted_by_another_counts_for_the_epoch_at_once() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        a.admit("new", T0);
        let record = a.records().get(&epoch_record_id(1)).unwrap();
        assert_eq!(record.value("member:new"), Some(&json!(true)));
        assert_eq!(record.value("member:a"), Some(&json!(true)));
        // Its record hasn't arrived: nothing to rotate yet.
        assert!(!a.rotation_due());
        a.records.set(
            "new",
            Kind::Device,
            DEVICE_LEFT,
            json!(true),
            Stamp::new(T0 + 1, 0, "new"),
        );
        assert!(a.rotation_due());
    }

    /// The epoch keys the holder of `key` can open from the route's key files.
    fn keys_for(c: &FakeCrypto, route: &Route, key: &DeviceKey) -> Vec<EpochKeys> {
        route
            .files
            .iter()
            .filter(|(_, bytes)| keys::is_key_file(bytes))
            .filter_map(|(_, bytes)| keys::open_key_file(c, key, bytes).ok())
            .collect()
    }

    #[test]
    fn a_recovery_phrase_brings_the_group_back() {
        use crate::sync::recovery::RecoveryPhrase;
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0);
        a.edit("b1", Kind::Bookmark, "title", json!("Kept"), T0);
        route.sync(&c, &mut a, T0);

        let phrase = RecoveryPhrase::generate(&c, [1; 16]);
        assert_eq!(
            a.set_recovery(&phrase.key(&c).public, "hash-r1", T0 + MIN),
            None
        );
        let kinds = route.sync(&c, &mut a, T0 + MIN);
        assert_eq!(kinds[..2], [UploadKind::Keys, UploadKind::Snapshot]);
        assert!(!route
            .sync(&c, &mut a, T0 + 2 * MIN)
            .contains(&UploadKind::Keys));

        // Every device lost: a new one with the phrase reads the key file sealed to it.
        let found = keys_for(&c, &route, &phrase.key(&c));
        assert_eq!(found.len(), 1);
        let mut back = Engine::joined("new", DeviceKey::generate(&c), found).unwrap();
        route.sync(&c, &mut back, T0 + HOUR);
        assert_eq!(title(&back, "b1").as_deref(), Some("Kept"));

        // A new phrase: the old one opens nothing newer, and its token goes.
        let newer = RecoveryPhrase::generate(&c, [1; 16]);
        assert_eq!(
            a.set_recovery(&newer.key(&c).public, "hash-r2", T0 + 2 * HOUR),
            Some("hash-r1".into())
        );
        route.sync(&c, &mut a, T0 + 2 * HOUR);
        let epoch = a.current_keys().epoch;
        assert!(keys_for(&c, &route, &phrase.key(&c))
            .iter()
            .all(|k| k.epoch < epoch));
        assert!(keys_for(&c, &route, &newer.key(&c))
            .iter()
            .any(|k| k.epoch == epoch));

        // Setting the same one again changes nothing.
        assert_eq!(
            a.set_recovery(&newer.key(&c).public, "hash-r2", T0 + 3 * HOUR),
            None
        );
        // Removing it: the next epoch isn't sealed to it.
        assert_eq!(a.remove_recovery(T0 + 3 * HOUR), Some("hash-r2".into()));
        assert_eq!(a.remove_recovery(T0 + 3 * HOUR), None);
        route.sync(&c, &mut a, T0 + 3 * HOUR);
        let last = a.current_keys().epoch;
        assert!(last > epoch);
        assert!(keys_for(&c, &route, &newer.key(&c))
            .iter()
            .all(|k| k.epoch < last));
    }
}

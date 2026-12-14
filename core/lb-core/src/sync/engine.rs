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
//!   enough change files (at least 20 adding up to half the newest snapshot's size, or 500), a
//!   device writes a snapshot of the merged state covering them; an hour later the covered
//!   change files and older snapshots are deleted ([`Engine::deletions`]).
//! - **Devices and epochs.** Each device has a device record (name, platform, public key, the
//!   hash of its store token). An epoch record lists the devices its key went to. When one of
//!   them left or was removed, the next remaining device to sync starts a new epoch: a key file
//!   sealed to the devices that remain and authenticated by the epoch before it (`keys`), then a
//!   snapshot under the new key. Files of older epochs go once every active device writes in the
//!   new one; key files stay. Two devices starting the same epoch at once each make a key, and
//!   every device writes with the later key file's. A second key file of an epoch counts only
//!   from a device the one before it went to, and to no one it left out; a file under a key that
//!   a key file before it replaced is refused; and a key a removed device wrote or received is
//!   never written with ([`Engine::received`], `rotation_due`). So a removed device, which still
//!   holds the old key, can neither hand the group a key of its own nor write records it merges.
//! - **A route that lost its data** ([`Engine::route_lost`]): the device starts over with a
//!   snapshot, and the others do the same when they notice.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use super::clock::{self, Clock};
use super::crypto::{Crypto, Key};
use super::file::{
    self, open_file, parse_record, parse_seqs, parse_stamp, record_json, seal_file,
    seal_file_compressed, seqs_json, stamp_json, Content, FileError, Seqs, SyncFile,
    COMPRESSED_FILE_VERSION, READS_FILE_VERSION,
};
use super::keys::{self, DeviceKey, EpochKeys, KeyFile};
use super::mirror::{self, Edit, LocalNode, Scope};
use super::pairing::Hello;
use super::records::{Kind, Record, RecordSet};
use super::store::{b64, new_file_name, unb64, FileEntry};

const DAY: u64 = 24 * 60 * 60 * 1000;
/// A device that hasn't synced for this long is inactive: snapshots stop waiting for it.
pub const INACTIVE_MILLIS: u64 = 90 * DAY;
/// How long after a snapshot the files it covers are deleted: time for a device that listed
/// them to fetch them. One that finds a file gone moves past it, and the snapshot has its records.
pub const SNAPSHOT_GRACE_MILLIS: u64 = 60 * 60 * 1000;
/// A snapshot is written once at least this many change files are merged everywhere and in
/// none yet, and they add up to half the newest snapshot's size: a snapshot is a copy of
/// everything, so writing one for every few small changes would fill the group with copies.
pub const SNAPSHOT_AFTER_FILES: usize = 20;
/// ... or once this many are, whatever their size, so a new device doesn't read too many files.
pub const SNAPSHOT_AFTER_FILES_ANY_SIZE: usize = 500;
/// The shortest time between two read markers of a device, when only what it merged changed.
pub const MARKER_MIN_MILLIS: u64 = 10 * 60 * 1000;
/// A device's read marker is renewed at least this often, so the others see it is active.
pub const MARKER_MAX_MILLIS: u64 = DAY;

/// Device record fields.
pub const DEVICE_NAME: &str = "name";
/// The longest name a device can be given, in characters.
pub const DEVICE_NAME_MAX: usize = 40;

/// A device name as typed or as a new device gave it, made fit to show and keep: control
/// characters go, and so do bidi controls and invisible characters, so a name can't pass for
/// another; runs of spaces become one, the ends are trimmed and it is cut to
/// [`DEVICE_NAME_MAX`] characters. `None` when nothing is left.
pub fn clean_device_name(name: &str) -> Option<String> {
    let shown: String = name.chars().filter(|&c| !hidden(c)).collect();
    let words: Vec<&str> = shown
        .split(|c: char| c.is_whitespace() || c.is_control())
        .filter(|w| !w.is_empty())
        .collect();
    let joined = words.join(" ");
    let cut: String = joined.chars().take(DEVICE_NAME_MAX).collect();
    let cut = cut.trim_end().to_string();
    (!cut.is_empty()).then_some(cut)
}

/// Bidi controls and characters that show nothing (the joiners stay: words and emoji need them).
fn hidden(c: char) -> bool {
    matches!(
        c,
        '\u{061c}'
            | '\u{200b}'
            | '\u{200e}'
            | '\u{200f}'
            | '\u{202a}'..='\u{202e}'
            | '\u{2060}'..='\u{2064}'
            | '\u{2066}'..='\u{2069}'
            | '\u{feff}'
    )
}

/// The longest platform name, in characters.
const DEVICE_PLATFORM_MAX: usize = 16;

/// A device's platform as a new device gave it ("macos", "android"): one word of small letters
/// and digits, or empty.
pub fn clean_device_platform(platform: &str) -> &str {
    let fits = platform.len() <= DEVICE_PLATFORM_MAX
        && platform
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit());
    if fits {
        platform
    } else {
        ""
    }
}
pub const DEVICE_PLATFORM: &str = "platform";
/// The device's X25519 public key, base64url.
pub const DEVICE_PUBLIC_KEY: &str = "public_key";
/// The hash of the device's sync store token, as `store::token_hash` gives it.
pub const DEVICE_TOKEN_HASH: &str = "token_hash";
/// `true` once the device turned sync off.
pub const DEVICE_LEFT: &str = "left";
/// The newest sync file format version the device reads (file.rs); missing on a device from
/// before compressed files, which reads only version 1.
pub const DEVICE_READS: &str = "reads";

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
    /// A sync file under a key that a key file before it on the route had replaced: a removed
    /// device's, or one written by a device that hadn't read the new key yet, which writes a
    /// snapshot under it once it has. It goes when the files of older epochs go.
    Refused,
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
    /// A new epoch's key file as this device reads it, whose keys it writes with once the key
    /// file is up.
    new_keys: Option<KeyFile>,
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
    /// An authentic key file of the next epoch isn't sealed to this device: it was removed from
    /// the group.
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

/// A key of the group this device holds, and what it knows of where the key came from.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Held {
    keys: EpochKeys,
    /// The route's cursor of its key file, once this device read or wrote it.
    cursor: Option<u64>,
    /// From a key file of version 3: the device that wrote it and the public keys it went to.
    writer: Option<Key>,
    recipients: Option<Vec<Key>>,
    /// Files under this key from this cursor on are refused: a key file there replaced it.
    retired: Option<u64>,
}

impl Held {
    fn new(keys: EpochKeys) -> Self {
        Held {
            keys,
            cursor: None,
            writer: None,
            recipients: None,
            retired: None,
        }
    }

    fn retire(&mut self, at: u64) {
        self.retired = Some(self.retired.map_or(at, |r| r.min(at)));
    }

    /// Whether a later key file of its epoch may stand beside this one's: it was written by a
    /// device this one went to, and goes to no one this one left out. A key file of version 2
    /// says neither, so nothing is known against it.
    fn allows(&self, later: &Held) -> bool {
        let Some(recipients) = &self.recipients else {
            return true;
        };
        later.writer.is_none_or(|w| recipients.contains(&w))
            && later
                .recipients
                .iter()
                .flatten()
                .all(|r| recipients.contains(r))
    }
}

/// One device's sync state for one group.
#[derive(Debug, Clone)]
pub struct Engine {
    clock: Clock,
    device_key: DeviceKey,
    /// Every epoch's keys this device has; more than one for an epoch two devices started at
    /// once.
    keys: BTreeMap<u32, Vec<Held>>,
    records: RecordSet,
    pending: RecordSet,
    outgoing: Option<Outgoing>,
    /// This device's last uploaded change file.
    seq: u64,
    cursor: u64,
    /// The cursor of this device's last upload.
    last_upload: u64,
    files: BTreeMap<String, Known>,
    /// The size on the route of each change file and snapshot in `files` whose size this device
    /// has seen: what the snapshot rule weighs ([`Engine::snapshot_due`]).
    sizes: BTreeMap<String, u64>,
    /// Per device, up to which change file this device has merged (itself included).
    merged: Seqs,
    /// Upload a snapshot before anything else: the route lost its data, or a new epoch began.
    snapshot_first: bool,
    /// The removed devices whose store tokens are known to be gone: the store kept only the
    /// group's after they were removed ([`Engine::tokens_to_keep`]).
    swept: BTreeSet<String>,
    /// When keeping the group's tokens again would take more off: a token the store kept for
    /// being new (wall-clock milliseconds).
    sweep_after: Option<u64>,
    /// The key file of the epoch a new recovery phrase starts, written with the phrase's own key
    /// as its writer while this device had it ([`Engine::anchor_recovery`]), until it is up.
    recovery_key_file: Option<Vec<u8>>,
    /// Each platform tree as it last went up ([`Engine::mirror_local`]), by its name.
    mirrors: BTreeMap<String, Vec<LocalNode>>,
}

impl Engine {
    /// A device joining a group (or starting it) with the keys of its current epoch.
    pub fn new(device: &str, device_key: DeviceKey, keys: EpochKeys) -> Self {
        Engine {
            clock: Clock::new(device),
            device_key,
            keys: [(keys.epoch, vec![Held::new(keys)])].into(),
            records: RecordSet::new(),
            pending: RecordSet::new(),
            outgoing: None,
            seq: 0,
            cursor: 0,
            last_upload: 0,
            files: BTreeMap::new(),
            sizes: BTreeMap::new(),
            merged: Seqs::new(),
            snapshot_first: false,
            swept: BTreeSet::new(),
            sweep_after: None,
            recovery_key_file: None,
            mirrors: BTreeMap::new(),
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

    /// The current epoch's keys: they encrypt what this device writes.
    pub fn current_keys(&self) -> &EpochKeys {
        &self.current().keys
    }

    /// The newest epoch's key from the latest key file on the route that no later one replaced.
    /// Of two keys whose key files this device hasn't read (a welcome's, the keychain's after
    /// state saved before keys had origins), the one that sorts first.
    fn current(&self) -> &Held {
        let (_, newest) = self.keys.iter().next_back().expect("an engine has keys");
        let order = |h: &&Held| {
            (
                h.retired.is_none(),
                h.cursor,
                std::cmp::Reverse(h.keys.sync_key),
            )
        };
        newest.iter().max_by_key(order).expect("an epoch has keys")
    }

    /// Every key this device has, for the shell to keep in the keychain after it changed.
    pub fn all_keys(&self) -> Vec<EpochKeys> {
        self.keys
            .values()
            .flatten()
            .map(|h| h.keys.clone())
            .collect()
    }

    /// This device's key pair, for the shell to keep in the keychain.
    pub fn device_key(&self) -> &DeviceKey {
        &self.device_key
    }

    /// Becomes the device with this key pair: restoring reads the route as the recovery key,
    /// then goes on as the new device it is.
    pub(super) fn use_device_key(&mut self, device_key: DeviceKey) {
        self.device_key = device_key;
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
                super::mirror::Edit::Revive { id, kind } => self.revive(id, kind.clone(), now),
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

    /// A platform tree's adds, moves and edits (`mirror::local_edits_since`), at wall-clock
    /// `now`: `mirror` names the tree (its kinds and scope), and `whole` says `nodes` are all of
    /// it, which the engine keeps (and saves) as what went up, so the next time only what changed
    /// on the platform since is written, never a change from another device it hasn't applied
    /// yet. `whole` false: `nodes` are only what changed (kinds kept by key send those), and go as
    /// they are. A node the platform removed is deleted with [`Engine::delete`], not here, so a
    /// tree that doesn't have other devices' nodes yet deletes nothing. Returns whether anything
    /// changed.
    pub fn mirror_local(
        &mut self,
        mirror: &str,
        nodes: &[LocalNode],
        kinds: &[Kind],
        scope: Option<Scope>,
        whole: bool,
        now: u64,
    ) -> bool {
        let base = self.mirrors.get(mirror).filter(|_| whole);
        let edits: Vec<Edit> = mirror::local_edits_since(
            nodes,
            &self.records,
            kinds,
            scope,
            base.map(Vec::as_slice),
            self.device(),
        )
        .into_iter()
        .filter(|e| !matches!(e, Edit::Delete { .. }))
        .collect();
        if whole {
            self.mirrors.insert(mirror.to_string(), nodes.to_vec());
        }
        self.apply(&edits, now)
    }

    /// A local re-creation of a deleted record, at wall-clock `now` (`RecordSet::revive`).
    /// Returns whether it changed anything: false for a record that isn't deleted.
    pub fn revive(&mut self, id: &str, kind: Kind, now: u64) -> bool {
        if !self.records.get(id).is_some_and(Record::is_deleted) {
            return false;
        }
        let stamp = self.clock.now(now);
        // The pending copy may lack the delete: the field alone carries the re-creation.
        self.pending.set(
            id,
            kind.clone(),
            super::records::REVIVED,
            json!(true),
            stamp.clone(),
        );
        self.records.revive(id, kind, stamp)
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
            (DEVICE_READS, json!(READS_FILE_VERSION)),
        ] {
            self.edit(&id, Kind::Device, field, value, now);
        }
        self.count_member(&id, now);
    }

    /// Says in this device's record which file versions it reads, for a device that joined
    /// before its record had `reads`: once, as the device is still in the group.
    fn say_what_this_device_reads(&mut self, now: u64) {
        let id = self.device().to_string();
        let in_group = self
            .records
            .get(&id)
            .is_some_and(|r| r.kind == Kind::Device && !r.is_deleted() && !device_left(r));
        if in_group {
            self.edit(
                &id,
                Kind::Device,
                DEVICE_READS,
                json!(READS_FILE_VERSION),
                now,
            );
        }
    }

    /// Whether every device of the group reads compressed files: only then does this one write
    /// them. A device whose record doesn't say (one from before them, or one just admitted
    /// whose own record hasn't come yet) reads only plain ones.
    fn group_reads_compressed(&self) -> bool {
        self.group_reads(COMPRESSED_FILE_VERSION)
    }

    /// Whether every device of the group says it reads `version` ([`READS_FILE_VERSION`]).
    fn group_reads(&self, version: u8) -> bool {
        self.records
            .live()
            .filter(|r| r.kind == Kind::Device && !device_left(r))
            .all(|r| {
                r.value(DEVICE_READS)
                    .and_then(Value::as_u64)
                    .is_some_and(|v| v >= u64::from(version))
            })
    }

    /// Lets in the device whose `hello` this device approved: writes its device record from the
    /// hello (name, platform, public key, its store token's hash) and counts it among the current
    /// epoch's devices, so a new epoch started before its own record arrives is sealed to it, and
    /// removing it starts a new epoch and takes its token off the store.
    pub fn admit(&mut self, crypto: &dyn Crypto, hello: &Hello, now: u64) {
        let token_hash = hello
            .token
            .map(|t| super::store::token_hash(crypto, &t))
            .unwrap_or_default();
        let name = clean_device_name(&hello.name).unwrap_or_default();
        for (field, value) in [
            (DEVICE_NAME, json!(name)),
            (
                DEVICE_PLATFORM,
                json!(clean_device_platform(&hello.platform)),
            ),
            (DEVICE_PUBLIC_KEY, json!(b64(&hello.public_key))),
            (DEVICE_TOKEN_HASH, json!(token_hash)),
            (DEVICE_LEFT, json!(false)),
        ] {
            self.edit(&hello.device, Kind::Device, field, value, now);
        }
        self.count_member(&hello.device, now);
    }

    /// Counts `device` among the current epoch's devices.
    fn count_member(&mut self, device: &str, now: u64) {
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
    ///
    /// A device can write any hash into its own record, another device's among them: a hash that
    /// is another's, or the recovery phrase's, isn't answered (an empty one is). Its real token
    /// goes when a device keeps only the group's ([`Engine::tokens_to_keep`]).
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
        if self.group_token_hashes().contains(&token_hash) {
            return Some(String::new());
        }
        Some(token_hash)
    }

    /// The store token hashes of the group's devices (those not removed and not left) and of its
    /// recovery phrase.
    fn group_token_hashes(&self) -> BTreeSet<String> {
        self.records
            .live()
            .filter(|r| r.kind == Kind::Device && !device_left(r))
            .filter_map(|r| r.text(DEVICE_TOKEN_HASH))
            .chain(self.recovery_token_hash().as_deref())
            .filter(|h| !h.is_empty())
            .map(str::to_string)
            .collect()
    }

    /// The removed devices, by id.
    fn removed_devices(&self) -> BTreeSet<String> {
        self.records
            .records()
            .filter(|r| r.kind == Kind::Device && r.is_deleted())
            .map(|r| r.id.clone())
            .collect()
    }

    /// The store token hashes to keep (`Group::keep_tokens`) at wall-clock `now`, once this
    /// device has read the group: when a device was removed since the store last kept only the
    /// group's, or a token the store kept then for being new may have grown old. A removed
    /// device may have let in tokens that no record names, or written another's hash into its
    /// record: those go only this way. Every device of the group asks this after reading, so a
    /// device removed by one that doesn't is shut out all the same.
    pub fn tokens_to_keep(&self, now: u64) -> Option<Vec<String>> {
        let removed = self.removed_devices();
        let due = !removed.is_subset(&self.swept) || self.sweep_after.is_some_and(|t| now >= t);
        due.then(|| self.group_token_hashes().into_iter().collect())
    }

    /// The store kept the tokens [`Engine::tokens_to_keep`] named, at wall-clock `now`:
    /// `again_after_ms`, when keeping them again later would take more off. Also on a store
    /// that can't (`None`): then only removing by hash shuts a device out.
    pub fn tokens_kept(&mut self, again_after_ms: Option<u64>, now: u64) {
        self.swept = self.removed_devices();
        self.sweep_after = again_after_ms.map(|ms| now.saturating_add(ms));
    }

    /// Puts this device's store token hash back into its record when it isn't there (another
    /// device wrote over it), so that keeping the group's tokens keeps this device's.
    pub fn keep_token_hash(&mut self, token_hash: &str, now: u64) {
        let id = self.device().to_string();
        let wrong = self.records.get(&id).is_some_and(|r| {
            r.kind == Kind::Device
                && !r.is_deleted()
                && !device_left(r)
                && r.text(DEVICE_TOKEN_HASH) != Some(token_hash)
        });
        if wrong {
            self.edit(&id, Kind::Device, DEVICE_TOKEN_HASH, json!(token_hash), now);
        }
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
        self.recovery_key_file = None;
        // A record an older version deleted to remove the phrase comes back.
        self.revive(RECOVERY_RECORD, Kind::Recovery, now);
        self.edit_together(
            RECOVERY_RECORD,
            Kind::Recovery,
            &[
                (RECOVERY_PUBLIC_KEY, json!(b64(public_key))),
                (RECOVERY_TOKEN_HASH, json!(token_hash)),
            ],
            now,
        );
        old.filter(|old| old != token_hash)
    }

    /// Removes the recovery phrase: the next epoch isn't sealed to it. Answers its token hash.
    /// The record stays, its fields `null`, so a phrase made later is the group's again.
    pub fn remove_recovery(&mut self, now: u64) -> Option<String> {
        self.recovery_key_file = None;
        let old = self.recovery_token_hash()?;
        self.edit_together(
            RECOVERY_RECORD,
            Kind::Recovery,
            &[
                (RECOVERY_PUBLIC_KEY, Value::Null),
                (RECOVERY_TOKEN_HASH, Value::Null),
            ],
            now,
        );
        Some(old)
    }

    /// Writes the key file of the epoch that the phrase [`Engine::set_recovery`] just set starts,
    /// with the phrase's own key (`recovery`, which only the phrase gives) as its writer: the key
    /// file restoring from that phrase trusts (`restore.rs`), since no other device could have
    /// written it. It goes up with the next check, as that epoch's key file, if the group's
    /// devices are still the ones it was sealed to; otherwise the epoch starts without it. Only
    /// once every device reads version 3 key files, which name their writer.
    pub fn anchor_recovery(&mut self, crypto: &dyn Crypto, recovery: &DeviceKey) {
        self.recovery_key_file = None;
        let ours = self.recovery_public_key() == Some(b64(&recovery.public).as_str());
        if !ours || !self.group_reads(keys::KEY_FILE_VERSION) {
            return;
        }
        let Some(epoch) = self.current_keys().epoch.checked_add(1) else {
            return;
        };
        let keys = EpochKeys::generate(crypto, epoch);
        let recipients = self.epoch_recipients();
        let bytes = keys::key_file(crypto, self.current_keys(), &keys, recovery, &recipients);
        self.recovery_key_file = Some(bytes);
    }

    /// Who a new epoch's key goes to: the remaining devices, and the recovery key if there is
    /// one.
    fn epoch_recipients(&self) -> Vec<Key> {
        let recovery_key: Option<Key> = self
            .recovery_public_key()
            .and_then(unb64)
            .and_then(|k| k.try_into().ok());
        self.remaining_devices()
            .iter()
            .map(|(_, key)| *key)
            .chain(recovery_key)
            .collect()
    }

    /// Local edits of several fields of one record under one stamp, so every device keeps all of
    /// them or none against another device's edits of the same fields. Writes nothing when the
    /// live record has them all already.
    fn edit_together(&mut self, id: &str, kind: Kind, fields: &[(&str, Value)], now: u64) {
        let same = self
            .records
            .get(id)
            .is_some_and(|r| !r.is_deleted() && fields.iter().all(|(f, v)| r.value(f) == Some(v)));
        if same {
            return;
        }
        let stamp = self.clock.now(now);
        for (field, value) in fields {
            self.pending
                .set(id, kind.clone(), field, value.clone(), stamp.clone());
            self.records
                .set(id, kind.clone(), field, value.clone(), stamp.clone());
        }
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

    /// Whether a new epoch is due: a device of the current epoch has left or was removed, the
    /// recovery key changed, or the current epoch has no record. The current key's own file
    /// counts too: a key that a removed device wrote, or that went to one, is never written
    /// with, whatever the epoch's record says, since anyone holding the key could write that.
    fn rotation_due(&self) -> bool {
        if self.has_left() || self.is_removed() {
            return false;
        }
        let gone = self.gone_devices();
        let held = self.current();
        if held
            .writer
            .iter()
            .chain(held.recipients.iter().flatten())
            .any(|k| gone.contains(k))
        {
            return true;
        }
        let current = self.current_keys().epoch;
        let epoch = epoch_record_id(current);
        let Some(record) = self.records.get(&epoch) else {
            // A key file of this epoch is up but its record never came (the device that made it
            // stopped right after uploading it): start the epoch again, so it has one.
            return self
                .files
                .values()
                .any(|k| *k == Known::Keys { epoch: current });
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

    /// The public keys of the devices that left or were removed.
    fn gone_devices(&self) -> Vec<Key> {
        self.records
            .records()
            .filter(|r| r.kind == Kind::Device && (r.is_deleted() || device_left(r)))
            .filter_map(|r| unb64(r.text(DEVICE_PUBLIC_KEY)?)?.try_into().ok())
            .collect()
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
    /// it read) is skipped, and the cursor moves past it: ask in cursor order, only once every
    /// file listed before it was read (or gone), or one that failed to come would be passed by.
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
            return self.received_keys(crypto, entry, bytes);
        }
        let file = file::file_epoch(bytes).and_then(|epoch| {
            let keys = self.keys.get(&epoch).ok_or(FileError::Epoch(epoch))?;
            let mut last = FileError::Decrypt;
            for k in keys {
                match open_file(crypto, &k.keys, bytes) {
                    Ok(file) => return Ok((epoch, file, k.retired)),
                    Err(err) => last = err,
                }
            }
            Err(last)
        });
        let (epoch, file) = match file {
            Ok((_, _, Some(retired))) if entry.cursor >= retired => {
                // Written under a key that a key file before it replaced: by a device removed
                // since, or by one that hadn't read the new key yet (it writes a snapshot under
                // the new key once it has).
                self.files.insert(entry.name.clone(), Known::Refused);
                return Received::Unreadable(FileError::Format("under a replaced key".into()));
            }
            Ok((epoch, file, _)) => (epoch, file),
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
        if matches!(known, Known::Change { .. } | Known::Snapshot { .. }) {
            self.sizes.insert(entry.name.clone(), entry.size);
        }
        self.files.insert(entry.name.clone(), known);
        if changed {
            Received::Changed
        } else {
            Received::Read
        }
    }

    /// Holds `keys`, got without their key file (a welcome, a restore, the keychain).
    fn add_keys(&mut self, keys: EpochKeys) {
        let have = self.keys.entry(keys.epoch).or_default();
        if !have.iter().any(|h| h.keys == keys) {
            have.push(Held::new(keys));
        }
    }

    /// Takes the keys of a key file this device read or wrote at `cursor` on the route: it
    /// replaces every key of an older epoch, and every key of its epoch from an earlier key
    /// file, from `cursor` on. A key of its epoch from a later key file (this device's own,
    /// uploaded meanwhile) stays only if this one allows it ([`Held::allows`]); otherwise it is
    /// replaced from its own key file on, so nothing under it counts. When the key this device
    /// wrote with is replaced while it uploaded after `cursor`, it writes a snapshot under the
    /// new one, since the others refuse what it wrote under the old.
    fn take_key_file(&mut self, file: KeyFile, cursor: u64) {
        let before = self.current().clone();
        let epoch = file.keys.epoch;
        let mut taken = Held {
            cursor: Some(cursor),
            writer: file.writer,
            recipients: file.recipients,
            ..Held::new(file.keys)
        };
        let have = self.keys.entry(epoch).or_default();
        if let Some(at) = have.iter().position(|h| h.keys == taken.keys) {
            taken.retired = have.remove(at).retired;
        }
        for later in have.iter_mut() {
            match later.cursor {
                Some(c) if c > cursor && !taken.allows(later) => later.retire(c),
                _ => {}
            }
        }
        if let Some(c) = have
            .iter()
            .filter(|h| h.retired.is_none())
            .filter_map(|h| h.cursor)
            .filter(|&c| c > cursor)
            .min()
        {
            taken.retire(c);
        }
        for held in self.keys.values_mut().flatten() {
            let older = held.keys.epoch < epoch
                || (held.keys.epoch == epoch && held.cursor.is_some_and(|c| c < cursor));
            if older {
                held.retire(cursor);
            }
        }
        self.keys.entry(epoch).or_default().push(taken);
        let replaced = self.current().keys != before.keys;
        if replaced && self.last_upload > cursor {
            self.snapshot_first = true;
        }
    }

    /// A key file counts only when it is authentic under a key of the epoch before it that this
    /// device holds (`keys` module): then it adds the epoch's keys, or, when none of its entries
    /// is sealed to this device and the epoch is newer than its own, says it was removed. A
    /// second key file of an epoch counts only when the one before it allows it
    /// ([`Held::allows`]), and a key file of version 2 only while the group's key files haven't
    /// gone to version 3. Any other key file (forged, changed, ahead of an epoch this device
    /// doesn't have, or from a device that was left out) is left alone as unreadable.
    fn received_keys(&mut self, crypto: &dyn Crypto, entry: &FileEntry, bytes: &[u8]) -> Received {
        let name = &entry.name;
        let unreadable = |engine: &mut Self, why: String| {
            engine.files.insert(name.to_string(), Known::Unreadable);
            Received::Unreadable(FileError::Format(format!("key file: {why}")))
        };
        let (epoch, version) = match keys::key_file_epoch(bytes)
            .and_then(|epoch| keys::key_file_version(bytes).map(|version| (epoch, version)))
        {
            Ok(found) => found,
            Err(err) => return unreadable(self, format!("{err:?}")),
        };
        let authentic = epoch
            .checked_sub(1)
            .and_then(|previous| self.keys.get(&previous))
            .is_some_and(|previous| {
                previous
                    .iter()
                    .any(|k| keys::key_file_authentic(crypto, &k.keys, bytes))
            });
        if !authentic {
            return unreadable(self, "not authentic".into());
        }
        // Once an epoch's key came in a key file of version 3, a removed device could still
        // write one of version 2 for it, which says nothing of who wrote it.
        let gone_to_v3 = self
            .keys
            .range(epoch - 1..)
            .flat_map(|(_, held)| held)
            .any(|h| h.recipients.is_some());
        if version == keys::LEGACY_KEY_FILE_VERSION && gone_to_v3 {
            return unreadable(self, "version 2 after version 3".into());
        }
        match keys::read_key_file(crypto, &self.device_key, bytes) {
            Ok(file) => {
                let candidate = Held {
                    writer: file.writer,
                    recipients: file.recipients.clone(),
                    ..Held::new(file.keys.clone())
                };
                let before = self
                    .keys
                    .get(&epoch)
                    .into_iter()
                    .flatten()
                    .filter(|h| h.cursor.is_some_and(|c| c < entry.cursor))
                    .max_by_key(|h| h.cursor);
                if before.is_some_and(|b| !b.allows(&candidate)) {
                    return unreadable(self, "not from the epoch's devices".into());
                }
                self.files.insert(name.to_string(), Known::Keys { epoch });
                self.take_key_file(file, entry.cursor);
                Received::Read
            }
            // A newer epoch than its own, or one whose only keys here came in later key files
            // (its own, which isn't allowed after this one): removed.
            Err(keys::KeyFileError::NotSealedToThisDevice)
                if epoch > self.current_keys().epoch
                    || self.keys.get(&epoch).is_some_and(|held| {
                        held.iter()
                            .all(|h| h.cursor.is_some_and(|c| c > entry.cursor))
                    }) =>
            {
                self.files.insert(name.to_string(), Known::Keys { epoch });
                Received::Removed
            }
            Err(keys::KeyFileError::NotSealedToThisDevice) => {
                self.files.insert(name.to_string(), Known::Keys { epoch });
                Received::Read
            }
            Err(err) => unreadable(self, format!("{err:?}")),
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
        self.say_what_this_device_reads(now);
        if self.rotation_due() {
            if let Some(outgoing) = self.new_epoch(crypto, now) {
                return Some(outgoing);
            }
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

    /// A new epoch: a key sealed to the remaining devices, and its record listing them. `None`
    /// after the last epoch number (only a broken or hostile key file makes one).
    fn new_epoch(&mut self, crypto: &dyn Crypto, now: u64) -> Option<Outgoing> {
        let epoch = self.current_keys().epoch.checked_add(1)?;
        let remaining = self.remaining_devices();
        let recovery = self.recovery_public_key().map(str::to_string);
        let recipients = self.epoch_recipients();
        // The phrase's own key file, when it is still this epoch's and for these devices.
        let anchored = self.recovery_key_file.clone().and_then(|bytes| {
            let file = keys::read_key_file(crypto, &self.device_key, &bytes).ok()?;
            let same = |list: &[Key]| list.iter().copied().collect::<BTreeSet<Key>>();
            let fits = file.keys.epoch == epoch
                && file
                    .recipients
                    .as_deref()
                    .is_some_and(|r| same(r) == same(&recipients));
            fits.then_some((bytes, file))
        });
        if anchored.is_none() {
            self.recovery_key_file = None;
        }
        let (bytes, file) = match anchored {
            Some(anchored) => anchored,
            None => {
                let keys = EpochKeys::generate(crypto, epoch);
                // Version 3 once every device reads it: a device that doesn't would never learn
                // the epoch's key.
                let bytes = if self.group_reads(keys::KEY_FILE_VERSION) {
                    keys::key_file(
                        crypto,
                        self.current_keys(),
                        &keys,
                        &self.device_key,
                        &recipients,
                    )
                } else {
                    keys::legacy_key_file(crypto, self.current_keys(), &keys, &recipients)
                };
                let file =
                    keys::read_key_file(crypto, &self.device_key, &bytes).unwrap_or(KeyFile {
                        keys,
                        writer: None,
                        recipients: None,
                    });
                (bytes, file)
            }
        };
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
        Some(Outgoing {
            upload: Upload {
                name: new_file_name(crypto),
                kind: UploadKind::Keys,
                bytes,
            },
            known: Known::Keys { epoch },
            taken: RecordSet::new(),
            new_keys: Some(file),
        })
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
            bytes: if self.group_reads_compressed() {
                seal_file_compressed(crypto, self.current_keys(), file)
            } else {
                seal_file(crypto, self.current_keys(), file)
            },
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
        if let Some(file) = outgoing.new_keys {
            // The phrase's own key file went up, or a key file made it out of date.
            self.recovery_key_file = None;
            self.take_key_file(file, cursor);
            // Everything is written again under the new key.
            self.snapshot_first = true;
        }
        self.last_upload = self.last_upload.max(cursor);
        // A cursor right after the last one read means nothing came in between.
        if cursor == self.cursor + 1 {
            self.cursor = cursor;
        }
        if matches!(
            outgoing.known,
            Known::Change { .. } | Known::Snapshot { .. }
        ) {
            self.sizes.insert(
                outgoing.upload.name.clone(),
                outgoing.upload.bytes.len() as u64,
            );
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

    /// The newest read marker of `device`: its file name, what it said, when, and its epoch. The
    /// newest is the one of the latest epoch that says the most was merged (then the latest
    /// time): a marker from a clock that ran ahead isn't newer for it.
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
            .max_by_key(|(name, merged, time, epoch)| (*epoch, total(merged), *time, *name))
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
                let order = |merged: &Seqs, time: u64, epoch: u32| (epoch, total(merged), time);
                if device != self.device()
                    && out
                        .get(device.as_str())
                        .is_none_or(|m| order(m.0, m.1, m.2) < order(merged, *time, *epoch))
                {
                    out.insert(device, (merged, *time, *epoch));
                }
            }
        }
        out
    }

    /// The snapshots on the route: file name, what each covers, when, and its epoch, oldest
    /// first: by epoch, then by how much they cover, then by time and name. Not by time first: a
    /// snapshot from a clock that ran ahead isn't newer for it.
    fn snapshots(&self) -> Vec<(&String, &Seqs, u64, u32)> {
        let mut out: Vec<_> = self
            .files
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
            .collect();
        out.sort_by_key(|&(name, covers, time, epoch)| (epoch, total(covers), time, name));
        out
    }

    /// The newest snapshot on the route ([`Engine::snapshots`]' order).
    fn newest_snapshot(&self) -> Option<(&String, &Seqs, u64, u32)> {
        self.snapshots().pop()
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
        let newest = self.newest_snapshot();
        let in_snapshot = newest.map(|(_, c, _, _)| c);
        let ready: Vec<&String> = self
            .files
            .iter()
            .filter(|(_, k)| match k {
                Known::Change { device, seq, .. } => {
                    covered(&covers, device, *seq)
                        && !in_snapshot.is_some_and(|s| covered(s, device, *seq))
                }
                _ => false,
            })
            .map(|(name, _)| name)
            .collect();
        let size = |name: &String| self.sizes.get(name).copied().unwrap_or(0);
        let ready_bytes = ready
            .iter()
            .fold(0u64, |sum, n| sum.saturating_add(size(n)));
        let snapshot_bytes = newest.map_or(0, |(name, _, _, _)| size(name));
        let due = ready.len() >= SNAPSHOT_AFTER_FILES_ANY_SIZE
            || (ready.len() >= SNAPSHOT_AFTER_FILES
                && ready_bytes.saturating_mul(2) >= snapshot_bytes);
        due.then_some(covers)
    }

    /// Files to delete at wall-clock `now`: once a snapshot is an hour old, the change files it
    /// covers and the older snapshots within it (the newest such snapshot is used, so newer
    /// snapshots since don't hold this back); once every active device writes in the current
    /// epoch and a snapshot of it is up, the files of older epochs (their change files once a
    /// snapshot covers them; never key files, which chain the epochs together); and this
    /// device's own superseded read markers.
    pub fn deletions(&self, now: u64) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        let epoch = self.current_keys().epoch;
        let covered =
            |covers: &Seqs, device: &str, seq: u64| covers.get(device).is_some_and(|&c| seq <= c);
        let snapshots = self.snapshots();
        let aged = snapshots
            .iter()
            .rposition(|(_, _, time, _)| time.saturating_add(SNAPSHOT_GRACE_MILLIS) <= now);
        if let Some(at) = aged {
            let (_, covers, _, _) = snapshots[at];
            let within = |seqs: &Seqs| seqs.iter().all(|(d, &n)| covered(covers, d, n));
            for (name, known) in &self.files {
                if let Known::Change { device, seq, .. } = known {
                    if covered(covers, device, *seq) {
                        out.push(name.clone());
                    }
                }
            }
            for (name, older, _, _) in &snapshots[..at] {
                if within(older) {
                    out.push(name.to_string());
                }
            }
        }
        let newest = snapshots.last();
        let moved_on = newest.is_some_and(|(_, _, _, e)| *e == epoch)
            && self
                .last_marker(self.device())
                .is_some_and(|m| m.3 == epoch)
            && self.active_markers(now).iter().all(|(_, e)| *e == epoch);
        if let (true, Some((_, covers, _, _))) = (moved_on, newest) {
            for (name, known) in &self.files {
                let old = match known {
                    // A late change file of an older epoch waits for a snapshot to cover it.
                    Known::Change {
                        device,
                        seq,
                        epoch: e,
                    } => *e < epoch && covered(covers, device, *seq),
                    Known::Keys { .. } => false,
                    Known::Refused => true,
                    k => k.file_epoch().is_some_and(|e| e < epoch),
                };
                if old && !out.contains(name) {
                    out.push(name.clone());
                }
            }
            // Key files stay: each authenticates the next, so a device that was away for long
            // still finds the whole chain from its epoch to the current one.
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
        self.sizes.remove(name);
    }

    /// The route lost this group's files (the sync store answered `no_group`, or the folder is
    /// empty): read it again from the start, and upload a snapshot of everything first.
    pub fn route_lost(&mut self) {
        self.upload_failed();
        // The old route's cursors mean nothing on the new one: a replaced key stays replaced.
        for held in self.keys.values_mut().flatten() {
            held.cursor = None;
            held.retired = held.retired.map(|_| 0);
        }
        self.last_upload = 0;
        self.cursor = 0;
        self.files.clear();
        self.sizes.clear();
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
        let mirrors: serde_json::Map<String, Value> = self
            .mirrors
            .iter()
            .map(|(name, nodes)| {
                let nodes = serde_json::from_str(&mirror::nodes_to_json(nodes))
                    .expect("nodes_to_json writes JSON");
                (name.clone(), nodes)
            })
            .collect();
        // Where each key came from, without the key: by its epoch and its place among the
        // epoch's keys in the order of their sync keys, which the keychain gives back.
        let held: Vec<Value> = self
            .keys
            .iter()
            .flat_map(|(epoch, held)| {
                sorted_by_key(held)
                    .into_iter()
                    .enumerate()
                    .map(move |(index, h)| {
                        let keys = |k: &Vec<Key>| k.iter().map(|k| b64(k)).collect::<Vec<_>>();
                        json!({
                            "epoch": epoch,
                            "index": index,
                            "cursor": h.cursor,
                            "writer": h.writer.map(|w| b64(&w)),
                            "recipients": h.recipients.as_ref().map(keys),
                            "retired": h.retired,
                        })
                    })
            })
            .collect();
        json!({
            "version": 1,
            "device": self.device(),
            "clock": stamp_json(&self.clock.last()),
            "records": records(&self.records),
            "pending": records(&pending),
            "seq": self.seq,
            "cursor": self.cursor,
            "last_upload": self.last_upload,
            "keys": held,
            "files": files,
            "sizes": self.sizes,
            "merged": seqs_json(&self.merged),
            "snapshot_first": self.snapshot_first,
            "swept": self.swept,
            "sweep_after": self.sweep_after,
            "recovery_key_file": self.recovery_key_file.as_deref().map(b64),
            "mirrors": mirrors,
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
        // Missing in state saved before the engine kept them: no size known yet.
        let sizes = match v.get("sizes") {
            None => BTreeMap::new(),
            Some(m) => serde_json::from_value(m.clone()).map_err(|_| bad("sizes"))?,
        };
        // Missing in state saved before the engine kept them: nothing known went up.
        let mirrors = match v.get("mirrors") {
            None => BTreeMap::new(),
            Some(m) => m
                .as_object()
                .ok_or_else(|| bad("mirrors"))?
                .iter()
                .map(|(name, nodes)| {
                    let nodes = mirror::nodes_from_json(&nodes.to_string())
                        .ok_or_else(|| bad("mirrors"))?;
                    Ok((name.clone(), nodes))
                })
                .collect::<Result<_, LoadError>>()?,
        };
        let mut engine = Engine {
            clock: Clock::resume(device, &clock),
            device_key,
            keys: BTreeMap::new(),
            records: merged_records,
            pending,
            outgoing: None,
            seq: v["seq"].as_u64().ok_or_else(|| bad("seq"))?,
            cursor: v["cursor"].as_u64().ok_or_else(|| bad("cursor"))?,
            // Missing in state saved before the engine kept it.
            last_upload: v["last_upload"].as_u64().unwrap_or(0),
            files,
            sizes,
            merged: parse_seqs(&v["merged"], "merged").map_err(|_| bad("merged"))?,
            snapshot_first: v["snapshot_first"]
                .as_bool()
                .ok_or_else(|| bad("snapshot_first"))?,
            // Missing in state saved before the engine kept them: no removed device's tokens
            // are known to be gone, so the next check keeps only the group's.
            swept: match v.get("swept") {
                None => BTreeSet::new(),
                Some(s) => serde_json::from_value(s.clone()).map_err(|_| bad("swept"))?,
            },
            sweep_after: match v.get("sweep_after") {
                None | Some(Value::Null) => None,
                Some(t) => Some(t.as_u64().ok_or_else(|| bad("sweep_after"))?),
            },
            recovery_key_file: match v.get("recovery_key_file") {
                None | Some(Value::Null) => None,
                Some(f) => Some(
                    f.as_str()
                        .and_then(unb64)
                        .ok_or_else(|| bad("recovery_key_file"))?,
                ),
            },
            mirrors,
        };
        keys.into_iter().for_each(|k| engine.add_keys(k));
        match v.get("keys") {
            Some(held) => engine.load_origins(held).ok_or_else(|| bad("keys"))?,
            None => {
                // State saved before the engine kept where its keys came from: every key of an
                // older epoch was replaced before what this device reads from now on.
                let newest = engine.current_keys().epoch;
                let cursor = engine.cursor;
                for held in engine.keys.values_mut().flatten() {
                    if held.keys.epoch < newest {
                        held.retire(cursor);
                    }
                }
            }
        }
        Ok(engine)
    }

    /// Puts back where each key came from ([`Engine::save`]). A key the keychain no longer
    /// gives back is skipped.
    fn load_origins(&mut self, saved: &Value) -> Option<()> {
        let key = |v: &Value| -> Option<Key> { unb64(v.as_str()?)?.try_into().ok() };
        for o in saved.as_array()? {
            let epoch = u32::try_from(o["epoch"].as_u64()?).ok()?;
            let index = usize::try_from(o["index"].as_u64()?).ok()?;
            let recipients = match &o["recipients"] {
                Value::Null => None,
                list => Some(
                    list.as_array()?
                        .iter()
                        .map(key)
                        .collect::<Option<Vec<_>>>()?,
                ),
            };
            let writer = match &o["writer"] {
                Value::Null => None,
                w => Some(key(w)?),
            };
            let Some(held) = self.keys.get_mut(&epoch) else {
                continue;
            };
            held.sort_by_key(|h| h.keys.sync_key);
            let Some(h) = held.get_mut(index) else {
                continue;
            };
            h.cursor = o["cursor"].as_u64();
            h.retired = o["retired"].as_u64();
            h.writer = writer;
            h.recipients = recipients;
        }
        Some(())
    }
}

/// An epoch's keys in the order of their sync keys: the order [`Engine::save`] numbers them in.
fn sorted_by_key(held: &[Held]) -> Vec<&Held> {
    let mut out: Vec<&Held> = held.iter().collect();
    out.sort_by_key(|h| h.keys.sync_key);
    out
}

/// How many change files `seqs` counts in all: how much a snapshot covers or a marker merged.
fn total(seqs: &Seqs) -> u64 {
    seqs.values().fold(0, |sum, &n| sum.saturating_add(n))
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
        Known::Refused => json!({"type": "refused"}),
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
        "refused" => Known::Refused,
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

        // An hour later the covered change files go, on whichever device checks.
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
        let sealed = keys::legacy_key_file(&c, &group(&c), &epoch2, &[a_key.public]);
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
        // Another key file of this epoch (two devices started it), not sealed to a: nothing.
        let other_two = EpochKeys::generate(&c, 2);
        let same = keys::legacy_key_file(&c, &group(&c), &other_two, &[other.public]);
        assert_eq!(a.received(&c, &entry(3), &same, T0), Received::Read);
        assert_eq!(a.files().get("k3"), Some(&Known::Keys { epoch: 2 }));
        assert_eq!(a.current_keys().epoch, 2);
        let newer =
            keys::legacy_key_file(&c, &epoch2, &EpochKeys::generate(&c, 3), &[other.public]);
        assert_eq!(a.received(&c, &entry(4), &newer, T0), Received::Removed);
        assert_eq!(a.files().get("k4"), Some(&Known::Keys { epoch: 3 }));
        assert!(matches!(
            a.received(&c, &entry(5), &[b'K', 9, 0, 0, 0, 1], T0),
            Received::Unreadable(_)
        ));
        assert_eq!(a.files().get("k5"), Some(&Known::Unreadable));
        assert_eq!(a.cursor(), 5);
        // No key file is ever written for a group's first epoch, or for epoch 0: none is
        // authentic, whatever key it was made with.
        let first =
            keys::legacy_key_file(&c, &EpochKeys::generate(&c, 0), &group(&c), &[a_key.public]);
        let mut zero = first.clone();
        zero[2..6].copy_from_slice(&0u32.to_be_bytes());
        for (n, bytes) in [(6, first), (7, zero)] {
            assert!(matches!(
                a.received(&c, &entry(n), &bytes, T0),
                Received::Unreadable(_)
            ));
        }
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
        let epoch2 = EpochKeys::generate(&c, 2);
        let keys_file = keys::key_file(&c, &group(&c), &epoch2, &key, &[key.public]);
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
        let loaded = Engine::load(&saved, key.clone(), a.all_keys()).unwrap();
        assert_eq!(loaded.save(), saved);
        assert_eq!(loaded.keys, a.keys);
        assert_eq!(loaded.records(), a.records());
        assert_eq!(loaded.files(), a.files());
        assert_eq!(loaded.files().get("k"), Some(&Known::Keys { epoch: 2 }));
        assert!(loaded.has_pending());
        assert_eq!(loaded.device(), "a");

        let mut b_loaded = Engine::load(&b.save(), key.clone(), vec![group(&c)]).unwrap();
        assert_eq!(b_loaded.files(), b.files());
        assert_eq!(b_loaded.merged(), b.merged());
        // Its clock goes on after the saved one (a wall clock set back an hour).
        b_loaded.edit("w", Kind::Setting, "value", json!(0), T0 - HOUR);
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
            (
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [], "pending": [], "files": {}, "seq": 0, "cursor": 0, "merged": {}, "snapshot_first": false, "mirrors": []}"#,
                "mirrors",
            ),
            (
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [], "pending": [], "files": {}, "seq": 0, "cursor": 0, "merged": {}, "snapshot_first": false, "mirrors": {"m": [{}]}}"#,
                "mirrors",
            ),
            (
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [], "pending": [], "files": {}, "seq": 0, "cursor": 0, "merged": {}, "snapshot_first": false, "keys": {}}"#,
                "keys",
            ),
            (
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [], "pending": [], "files": {}, "seq": 0, "cursor": 0, "merged": {}, "snapshot_first": false, "keys": [{"epoch": 1, "index": 0, "writer": "!"}]}"#,
                "keys",
            ),
            (
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [], "pending": [], "files": {}, "seq": 0, "cursor": 0, "merged": {}, "snapshot_first": false, "keys": [{"epoch": 1, "index": 0, "recipients": ["!"]}]}"#,
                "keys",
            ),
            (
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [], "pending": [], "files": {}, "seq": 0, "cursor": 0, "merged": {}, "snapshot_first": false, "keys": [{"index": 0}]}"#,
                "keys",
            ),
        ] {
            let err = Engine::load(bad, key.clone(), vec![group(&c)]).unwrap_err();
            assert_eq!(err, LoadError(why.into()), "{bad}");
        }
        assert_eq!(
            Engine::load(&saved, key.clone(), vec![]).unwrap_err(),
            LoadError("no keys".into())
        );
        // State saved before the engine kept its mirrors loads with none.
        let old = r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [], "pending": [], "files": {}, "seq": 0, "cursor": 0, "merged": {}, "snapshot_first": false}"#;
        assert!(Engine::load(old, key, vec![group(&c)])
            .unwrap()
            .mirrors
            .is_empty());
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

    fn pin(id: &str, title: &str) -> crate::sync::mirror::LocalNode {
        crate::sync::mirror::LocalNode {
            id: id.into(),
            kind: Kind::PinnedTab,
            parent: None,
            fields: [("title".to_string(), json!(title))].into(),
        }
    }

    const PINNED: [Kind; 2] = [Kind::PinnedGroup, Kind::PinnedTab];

    #[test]
    fn a_mirror_writes_only_what_changed_on_the_platform_even_after_a_restart() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        let mut route = Route::default();
        let tree = [pin("p1", "One"), pin("p2", "Two")];
        assert!(a.mirror_local("pinned", &tree, &PINNED, None, true, T0));
        route.sync(&c, &mut a, T0);
        route.sync(&c, &mut b, T0);
        // b renames p1; a merges it, restarts, and sends its tree up before applying it.
        b.edit("p1", Kind::PinnedTab, "title", json!("Uno"), T0 + MIN);
        route.sync(&c, &mut b, T0 + MIN);
        route.sync(&c, &mut a, T0 + 2 * MIN);
        let mut a = Engine::load(&a.save(), a.device_key().clone(), a.all_keys()).unwrap();
        assert!(!a.mirror_local("pinned", &tree, &PINNED, None, true, T0 + 3 * MIN));
        assert_eq!(title(&a, "p1").as_deref(), Some("Uno"));
        // A rename here still goes.
        let renamed = [pin("p1", "Uno"), pin("p2", "Dos")];
        assert!(a.mirror_local("pinned", &renamed, &PINNED, None, true, T0 + 4 * MIN));
        assert_eq!(title(&a, "p2").as_deref(), Some("Dos"));
        // Items sent a few at a time (kinds kept by key) go as they are.
        a.records.set(
            "p2",
            Kind::PinnedTab,
            "title",
            json!("Deux"),
            Stamp::new(T0 + 5 * MIN, 0, "b"),
        );
        assert!(a.mirror_local("x", &renamed[1..], &PINNED, None, false, T0 + 6 * MIN));
        assert_eq!(title(&a, "p2").as_deref(), Some("Dos"));
    }

    #[test]
    fn a_tab_pinned_again_after_another_device_unpinned_it_comes_back_everywhere() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        let mut route = Route::default();
        let tree = [pin("p1", "One")];
        a.mirror_local("pinned", &tree, &PINNED, None, true, T0);
        route.sync(&c, &mut a, T0);
        route.sync(&c, &mut b, T0);
        b.delete("p1", Kind::PinnedTab, T0 + MIN);
        route.sync(&c, &mut b, T0 + MIN);
        route.sync(&c, &mut a, T0 + 2 * MIN);
        // a applies it (the tab closes) and its tree goes up without it; then it is pinned again.
        assert!(!a.mirror_local("pinned", &[], &PINNED, None, true, T0 + 3 * MIN));
        assert!(a.mirror_local("pinned", &tree, &PINNED, None, true, T0 + 4 * MIN));
        assert!(!a.records().get("p1").unwrap().is_deleted());
        route.sync(&c, &mut a, T0 + 4 * MIN);
        route.sync(&c, &mut b, T0 + 5 * MIN);
        assert!(!b.records().get("p1").unwrap().is_deleted());
        assert_eq!(title(&b, "p1").as_deref(), Some("One"));
        // Reviving what isn't deleted changes nothing.
        assert!(!a.revive("p1", Kind::PinnedTab, T0 + 6 * MIN));
    }

    const DAYS: u64 = 24 * HOUR;

    fn change(device: &str, seq: u64, epoch: u32) -> Known {
        Known::Change {
            device: device.into(),
            seq,
            epoch,
        }
    }

    fn snap(device: &str, covers: u64, time: u64, epoch: u32) -> Known {
        Known::Snapshot {
            device: device.into(),
            covers: [("b".to_string(), covers)].into(),
            time,
            epoch,
        }
    }

    /// The device's files: b's change files 1 to `changes` in epoch 1, and `others`.
    fn with_files(e: &mut Engine, changes: u64, others: &[(&str, Known)]) {
        for seq in 1..=changes {
            e.files.insert(format!("c{seq:02}"), change("b", seq, 1));
        }
        for (name, known) in others {
            e.files.insert(name.to_string(), known.clone());
        }
        e.merged.insert("b".into(), changes);
    }

    fn sorted(mut names: Vec<String>) -> Vec<String> {
        names.sort();
        names
    }

    #[test]
    fn covered_files_go_an_hour_after_a_snapshot_even_with_newer_snapshots_since() {
        let c = FakeCrypto::default();
        let mut e = device(&c, "a");
        // A newer snapshot came within the hour: the older one still decides.
        with_files(
            &mut e,
            10,
            &[
                ("s1", snap("b", 5, T0, 1)),
                ("s2", snap("b", 10, T0 + 50 * MIN, 1)),
            ],
        );
        assert_eq!(e.deletions(T0 + HOUR - 1), Vec::<String>::new());
        let gone = sorted(e.deletions(T0 + HOUR));
        assert_eq!(gone, ["c01", "c02", "c03", "c04", "c05"]);
        // An hour after the newer one, it takes the rest and the older snapshot.
        let gone = sorted(e.deletions(T0 + 50 * MIN + HOUR));
        assert_eq!(gone.len(), 11);
        assert!(gone.contains(&"s1".to_string()) && !gone.contains(&"s2".to_string()));
    }

    #[test]
    fn a_snapshot_waits_until_the_changes_since_add_up_to_half_the_last_one() {
        let c = FakeCrypto::default();
        let mut e = device(&c, "a");
        with_files(&mut e, 30, &[("s", snap("b", 5, T0, 1))]);
        e.sizes.insert("s".into(), 1_000_000);
        // 25 change files since the snapshot, small ones: not yet.
        for seq in 6..=30 {
            e.sizes.insert(format!("c{seq:02}"), 4096);
        }
        assert_eq!(e.snapshot_due(T0 + HOUR), None);
        // Half the snapshot's size: due.
        for seq in 6..=30 {
            e.sizes.insert(format!("c{seq:02}"), 20_000);
        }
        assert!(e.snapshot_due(T0 + HOUR).is_some());
        // Big enough but too few files: not yet.
        let mut few = device(&c, "a");
        let n = 5 + SNAPSHOT_AFTER_FILES as u64;
        with_files(&mut few, n - 1, &[("s", snap("b", 5, T0, 1))]);
        few.sizes.insert("s".into(), 1_000_000);
        for seq in 6..n {
            few.sizes.insert(format!("c{seq:02}"), 1_000_000);
        }
        assert_eq!(few.snapshot_due(T0 + HOUR), None);
        // The twentieth: due.
        few.files.insert(format!("c{n:02}"), change("b", n, 1));
        few.merged.insert("b".into(), n);
        assert!(few.snapshot_due(T0 + HOUR).is_some());
    }

    #[test]
    fn a_snapshot_comes_after_enough_change_files_whatever_their_size() {
        let c = FakeCrypto::default();
        let mut e = device(&c, "a");
        let n = 5 + SNAPSHOT_AFTER_FILES_ANY_SIZE as u64;
        with_files(&mut e, n - 1, &[("s", snap("b", 5, T0, 1))]);
        e.sizes.insert("s".into(), u64::MAX);
        assert_eq!(e.snapshot_due(T0 + HOUR), None);
        e.files.insert("last".into(), change("b", n, 1));
        e.merged.insert("b".into(), n);
        assert!(e.snapshot_due(T0 + HOUR).is_some());
    }

    #[test]
    fn a_route_without_known_sizes_snapshots_every_twenty_files() {
        // State saved before sizes were kept: the snapshot's size counts as nothing.
        let c = FakeCrypto::default();
        let mut e = device(&c, "a");
        with_files(
            &mut e,
            5 + SNAPSHOT_AFTER_FILES as u64,
            &[("s", snap("b", 5, T0, 1))],
        );
        assert!(e.snapshot_due(T0 + HOUR).is_some());
    }

    #[test]
    fn the_size_of_every_change_file_and_snapshot_is_known_and_forgotten_when_it_goes() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (device(&c, "a"), device(&c, "b"));
        // What each device should weigh: the sizes on the route of the change files and
        // snapshots it knows of.
        let weighed = |r: &Route, e: &Engine| -> BTreeMap<String, u64> {
            r.files
                .iter()
                .filter(|(f, _)| {
                    matches!(
                        e.files.get(&f.name),
                        Some(Known::Change { .. } | Known::Snapshot { .. })
                    )
                })
                .map(|(f, _)| (f.name.clone(), f.size))
                .collect()
        };
        changes(&c, &mut route, &mut a, SNAPSHOT_AFTER_FILES, T0);
        route.sync(&c, &mut b, T0 + MIN);
        for e in [&a, &b] {
            assert_eq!(e.sizes, weighed(&route, e), "{}", e.device());
            // Its own uploads, a snapshot among them, and what it read.
            assert!(e.sizes.len() > SNAPSHOT_AFTER_FILES, "{}", e.device());
        }
        // Read markers come and go every day; none is kept.
        for day in 1..=5 {
            route.sync(&c, &mut a, T0 + day * DAY);
            route.sync(&c, &mut b, T0 + day * DAY + MIN);
        }
        assert!(b.files.values().any(|k| matches!(k, Known::Marker { .. })));
        assert_eq!(b.sizes, weighed(&route, &b));
        // Covered change files went: their sizes too.
        assert!(b.sizes.len() < SNAPSHOT_AFTER_FILES);
        b.route_lost();
        assert!(b.sizes.is_empty());
    }

    #[test]
    fn sizes_are_saved_and_state_saved_without_them_loads() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let key = DeviceKey::generate(&c);
        let mut a = Engine::new("a", key.clone(), group(&c));
        changes(&c, &mut route, &mut a, 3, T0);
        // The three change files, not a's read marker.
        assert_eq!(a.sizes.len(), 3);
        assert_eq!(a.files.len(), 4);
        let loaded = Engine::load(&a.save(), key.clone(), vec![group(&c)]).unwrap();
        assert_eq!(loaded.sizes, a.sizes);
        let mut old: Value = serde_json::from_str(&a.save()).unwrap();
        old.as_object_mut().unwrap().remove("sizes");
        let loaded = Engine::load(&old.to_string(), key.clone(), vec![group(&c)]).unwrap();
        assert!(loaded.sizes.is_empty());
        assert_eq!(loaded.files(), a.files());
        old["sizes"] = json!("not a map");
        assert!(Engine::load(&old.to_string(), key, vec![group(&c)]).is_err());
    }

    #[test]
    fn a_large_group_used_all_day_keeps_about_two_copies_of_itself() {
        // Many records make each snapshot large, and steady changes all day bring a new one
        // every few hours: an hour after each, the one before it and the change files it
        // covers go, so the group holds about two snapshots and the changes since.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        // Titles that compress little, as real ones do once a file is compressed.
        let title = |i: u64| {
            let mut x = i.wrapping_mul(0x9e37_79b9_7f4a_7c15) | 1;
            let noise: String = (0..50)
                .map(|_| {
                    x ^= x << 13;
                    x ^= x >> 7;
                    x ^= x << 17;
                    format!("{:04x}", x & 0xffff)
                })
                .collect();
            json!(format!("{i} {noise}"))
        };
        for i in 0..3000 {
            a.edit(&format!("r{i}"), Kind::Bookmark, "title", title(i), T0);
        }
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        let bytes = |r: &Route| r.files.iter().map(|(f, _)| f.size).sum::<u64>();
        let snapshot = |r: &Route, e: &Engine| {
            e.newest_snapshot().map_or(0, |(name, _, _, _)| {
                r.files
                    .iter()
                    .find(|(f, _)| &f.name == name)
                    .map_or(0, |(f, _)| f.size)
            })
        };
        let start = T0 + HOUR;
        let (mut most, mut largest, mut snapshots) = (0, 0, 0);
        for step in 0..(24 * 12) {
            let now = start + step * 5 * MIN;
            // 40 records a step: a change file of about 16 KB.
            for k in 0..40 {
                let i = (step * 40 + k) % 3000;
                a.edit(
                    &format!("r{i}"),
                    Kind::Bookmark,
                    "title",
                    title(now + k),
                    now,
                );
            }
            for (who, at) in [(&mut a, now), (&mut b, now + MIN)] {
                let kinds = route.sync(&c, who, at);
                snapshots += kinds.iter().filter(|k| **k == UploadKind::Snapshot).count();
            }
            most = most.max(bytes(&route));
            largest = largest.max(snapshot(&route, &a));
        }
        assert!(largest > 512 * 1024, "{largest}");
        assert!(snapshots >= 5, "{snapshots} snapshots");
        assert!(
            most <= 3 * largest,
            "{most} bytes at most, snapshots of {largest}"
        );
    }

    #[test]
    fn a_snapshot_dated_in_the_future_is_not_taken_for_the_newest() {
        let c = FakeCrypto::default();
        let mut e = device(&c, "a");
        // A device with a clock ten days fast wrote an old snapshot; a newer one covers more.
        with_files(
            &mut e,
            30,
            &[
                ("future", snap("b", 5, T0 + 10 * DAYS, 1)),
                ("newer", snap("b", 25, T0, 1)),
            ],
        );
        // Five files since the newer one: no snapshot due.
        assert_eq!(e.snapshot_due(T0 + HOUR), None);
        let gone = e.deletions(T0 + 8 * DAYS);
        assert!(gone.contains(&"future".to_string()));
        assert!(!gone.contains(&"newer".to_string()));
        assert!(gone.contains(&"c25".to_string()) && !gone.contains(&"c26".to_string()));
    }

    #[test]
    fn old_epoch_change_files_no_snapshot_covers_stay_after_the_epoch_changes() {
        let c = FakeCrypto::default();
        let mut e = device(&c, "a");
        e.add_keys(EpochKeys::derive(&c, 2, [9; 32]));
        // b's file 3, written under epoch 1 just before it changed, came after the snapshot.
        with_files(
            &mut e,
            3,
            &[
                ("s2", snap("b", 2, T0, 2)),
                ("k1", Known::Keys { epoch: 1 }),
                (
                    "m2",
                    Known::Marker {
                        device: "a".into(),
                        merged: Seqs::new(),
                        time: T0,
                        epoch: 2,
                    },
                ),
            ],
        );
        let gone = sorted(e.deletions(T0 + MIN));
        assert_eq!(gone, ["c01", "c02"]);
        // Once a snapshot covers it, it goes. The key file stays: it authenticates the next.
        e.files.insert("s3".into(), snap("b", 3, T0 + HOUR, 2));
        let gone = sorted(e.deletions(T0 + HOUR + MIN));
        assert_eq!(gone, ["c01", "c02", "c03"]);
    }

    #[test]
    fn a_device_that_stopped_right_after_uploading_a_key_file_starts_the_epoch_again() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut lost) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "c", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut lost], T0, 2);
        a.remove("c", T0 + HOUR);
        let saved = a.save();
        // The key file goes up, and the browser quits before anything else is saved.
        let upload = a.next_upload(&c, T0 + HOUR).unwrap();
        assert_eq!(upload.kind, UploadKind::Keys);
        route.put(&upload.name, upload.bytes);
        let mut a = Engine::load(&saved, a.device_key().clone(), vec![group(&c)]).unwrap();
        // It reads its own key file back: epoch 2, which no record lists.
        let kinds = route.sync(&c, &mut a, T0 + 2 * HOUR);
        assert_eq!(kinds[..2], [UploadKind::Keys, UploadKind::Snapshot]);
        let epoch = a.current_keys().epoch;
        assert_eq!(epoch, 3);
        assert!(a.records().get(&epoch_record_id(epoch)).is_some());
        route.sync(&c, &mut b, T0 + 3 * HOUR);
        assert_eq!(b.current_keys(), a.current_keys());
        // Nothing more to rotate, on either.
        assert!(!a.rotation_due() && !b.rotation_due());
    }

    #[test]
    fn the_last_epoch_number_starts_no_new_epoch() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        // A key file someone wrote with the largest epoch number.
        a.add_keys(EpochKeys::derive(&c, u32::MAX, [5; 32]));
        a.count_member("a", T0 + HOUR);
        a.count_member("b", T0 + HOUR);
        a.remove("b", T0 + HOUR);
        let kinds = route.sync(&c, &mut a, T0 + HOUR);
        assert!(!kinds.contains(&UploadKind::Keys));
        assert_eq!(a.current_keys().epoch, u32::MAX);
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
        // Bidi controls and invisible characters go, so a name can't pass for another.
        assert_eq!(
            clean_device_name("Think\u{202e}daP\u{202c}\u{200b} \u{2066}x\u{2069}\u{feff}"),
            Some("ThinkdaP x".into())
        );
        assert_eq!(clean_device_name("\u{200f}\u{2067}"), None);
        // Joiners stay: they are part of words and emoji.
        assert_eq!(
            clean_device_name("\u{1f469}\u{200d}\u{1f4bb}"),
            Some("\u{1f469}\u{200d}\u{1f4bb}".into())
        );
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
    fn a_platform_is_one_word_of_small_letters() {
        for known in ["macos", "android", "windows", "linux", "ios"] {
            assert_eq!(clean_device_platform(known), known);
        }
        for odd in ["", "macOS", "li\u{202e}nux", "mac os", &"a".repeat(17)] {
            assert_eq!(clean_device_platform(odd), "", "{odd:?}");
        }
    }

    #[test]
    fn an_admitted_device_keeps_its_name_and_platform_cleaned() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let key = DeviceKey::generate(&c);
        let mut odd = hello("new", &key);
        odd.name = "Ph\u{202e}one\n".into();
        odd.platform = "Android \u{202e}".into();
        a.admit(&c, &odd, T0);
        let listed = a.devices(T0).into_iter().find(|d| d.id == "new").unwrap();
        assert_eq!(
            (listed.name.as_str(), listed.platform.as_str()),
            ("Phone", "")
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
        let key = DeviceKey::generate(&c);
        a.admit(&c, &hello("new", &key), T0);
        let record = a.records().get(&epoch_record_id(1)).unwrap();
        assert_eq!(record.value("member:new"), Some(&json!(true)));
        assert_eq!(record.value("member:a"), Some(&json!(true)));
        // Listed at once, under the name it gave.
        assert!(a
            .devices(T0)
            .iter()
            .any(|d| d.id == "new" && d.name == "Phone"));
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

    fn hello(device: &str, key: &DeviceKey) -> crate::sync::pairing::Hello {
        crate::sync::pairing::Hello {
            device: device.into(),
            name: "Phone".into(),
            platform: "android".into(),
            public_key: key.public,
            token: Some([7; 32]),
        }
    }

    #[test]
    fn a_new_epoch_right_after_admitting_a_device_is_sealed_to_it() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        // a lets a new device in; before the new device's own record arrives, b is removed.
        let key = DeviceKey::generate(&c);
        a.admit(&c, &hello("new", &key), T0 + HOUR);
        a.remove("b", T0 + HOUR);
        let kinds = route.sync(&c, &mut a, T0 + HOUR);
        assert_eq!(kinds[0], UploadKind::Keys);
        let epoch = a.current_keys().epoch;
        assert_eq!(epoch, 2);
        assert!(keys_for(&c, &route, &key).iter().any(|k| k.epoch == epoch));
        // Its token hash is known at once, so removing it takes its token off the store.
        assert_eq!(
            a.remove("new", T0 + 2 * HOUR),
            Some(crate::sync::store::token_hash(&c, &[7; 32]))
        );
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
        assert!(!a.has_recovery());

        // A phrase made again after that: the group has one, and the next epoch opens with it.
        let third = RecoveryPhrase::generate(&c, [3; 16]);
        assert_eq!(
            a.set_recovery(&third.key(&c).public, "hash-r3", T0 + 4 * HOUR),
            None
        );
        assert!(a.has_recovery());
        route.sync(&c, &mut a, T0 + 4 * HOUR);
        assert!(a.current_keys().epoch > last);
        assert!(keys_for(&c, &route, &third.key(&c))
            .iter()
            .any(|k| k.epoch == a.current_keys().epoch));
    }

    /// What someone who can upload files but holds no key of the group can make: a key file
    /// for `epoch` with a key of their own, sealed to `recipients`.
    fn forged_key_file(c: &FakeCrypto, epoch: u32, recipients: &[Key]) -> (EpochKeys, Vec<u8>) {
        let theirs = EpochKeys::generate(c, epoch);
        let guessed = EpochKeys::generate(c, epoch - 1);
        let bytes = keys::key_file(c, &guessed, &theirs, &DeviceKey::generate(c), recipients);
        (theirs, bytes)
    }

    #[test]
    fn a_forged_key_file_for_the_next_epoch_is_ignored() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        // A key of the attacker's sealed to b's public key, which every device of the group knows.
        let (theirs, forged) = forged_key_file(&c, 2, &[b.device_key().public]);
        route.put("forged", forged);
        route.sync(&c, &mut b, T0 + HOUR);
        assert_eq!(b.files().get("forged"), Some(&Known::Unreadable));
        assert!(!b.all_keys().contains(&theirs));
        assert_eq!(b.current_keys(), a.current_keys());
        // b keeps writing under the group's key, and a reads it.
        b.edit("x", Kind::Setting, "value", json!(1), T0 + HOUR);
        route.sync(&c, &mut b, T0 + HOUR);
        route.sync(&c, &mut a, T0 + HOUR + MIN);
        assert!(a.records().get("x").is_some());
        assert_eq!(a.current_keys().epoch, 1);
    }

    #[test]
    fn a_forged_key_file_for_a_later_epoch_removes_no_one() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        // Random entries, for the next epoch and for one far ahead.
        let stranger = DeviceKey::generate(&c);
        for (name, epoch) in [("next", 2), ("ahead", 9)] {
            let (_, forged) = forged_key_file(&c, epoch, &[stranger.public]);
            route.put(name, forged);
        }
        for e in [&mut a, &mut b] {
            let after = e.cursor();
            let listed: Vec<_> = route
                .files
                .iter()
                .filter(|(f, _)| f.cursor > after)
                .cloned()
                .collect();
            for (entry, bytes) in listed {
                assert!(matches!(
                    e.received(&c, &entry, &bytes, T0 + HOUR),
                    Received::Unreadable(_)
                ));
            }
            assert_eq!(e.current_keys().epoch, 1);
        }
        a.edit("x", Kind::Setting, "value", json!(1), T0 + HOUR);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 2);
        assert!(b.records().get("x").is_some());
    }

    /// Three devices that synced, and `lost` removed from the group on `a`, whose new epoch is
    /// up. `lost` still holds epoch 1's key and its device key, and can still upload (a token
    /// it let in before it was removed, or own storage).
    fn removed_from_three(c: &FakeCrypto, route: &mut Route) -> (Engine, Engine, Engine) {
        let (mut a, mut b, mut lost) = (
            registered(c, "a", T0),
            registered(c, "b", T0),
            registered(c, "lost", T0),
        );
        settle(c, route, &mut [&mut a, &mut b, &mut lost], T0, 2);
        a.remove("lost", T0 + HOUR);
        assert_eq!(route.sync(c, &mut a, T0 + HOUR)[0], UploadKind::Keys);
        (a, b, lost)
    }

    /// The change file `who` would write under `keys` with one record in it.
    fn change_under(c: &FakeCrypto, keys: &EpochKeys, who: &str, id: &str, seq: u64) -> Vec<u8> {
        let mut records = RecordSet::new();
        records.set(
            id,
            Kind::Extension,
            "id",
            json!(id),
            Stamp::new(T0 + 10 * HOUR, 0, who),
        );
        let file = SyncFile {
            device: who.into(),
            seq,
            time: T0 + 10 * HOUR,
            content: Content::Change,
            records,
        };
        seal_file(c, keys, &file)
    }

    #[test]
    fn a_removed_device_cannot_hand_the_group_a_key_of_its_own() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, lost) = removed_from_three(&c, &mut route);
        assert_eq!(key_version_on(&route, 2), Some(keys::KEY_FILE_VERSION));
        // Holding epoch 1's key, it can write a key file for epoch 2 that is authentic under
        // it, with a key that sorts first, sealed to the devices that remain.
        let theirs = EpochKeys::derive(&c, 2, [0; 32]);
        let remaining = [a.device_key().public, b.device_key().public];
        let forged = keys::key_file(&c, &group(&c), &theirs, lost.device_key(), &remaining);
        assert!(keys::key_file_authentic(&c, &group(&c), &forged));
        route.put("forged", forged);
        // The version before says nothing of who wrote it.
        let legacy = keys::legacy_key_file(&c, &group(&c), &theirs, &remaining);
        route.put("legacy", legacy);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR, 2);
        for e in [&a, &b] {
            assert_eq!(e.files().get("forged"), Some(&Known::Unreadable));
            assert_eq!(e.files().get("legacy"), Some(&Known::Unreadable));
            assert!(!e.all_keys().contains(&theirs));
            assert_ne!(e.current_keys(), &theirs);
        }
        assert_eq!(a.current_keys(), b.current_keys());
        // What a and b write stays theirs.
        a.edit("secret", Kind::Setting, "value", json!(1), T0 + 3 * HOUR);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 3 * HOUR, 1);
        assert!(b.records().get("secret").is_some());
        let readable_by_theirs = route
            .files
            .iter()
            .filter(|(_, bytes)| !keys::is_key_file(bytes))
            .any(|(_, bytes)| open_file(&c, &theirs, bytes).is_ok());
        assert!(!readable_by_theirs);
    }

    /// The version of the key file of `epoch` on the route.
    fn key_version_on(route: &Route, epoch: u32) -> Option<u8> {
        route
            .files
            .iter()
            .find(|(_, bytes)| keys::is_key_file(bytes) && keys::key_file_epoch(bytes) == Ok(epoch))
            .and_then(|(_, bytes)| keys::key_file_version(bytes).ok())
    }

    #[test]
    fn a_removed_device_cannot_write_records_under_the_epoch_it_had() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, _lost) = removed_from_three(&c, &mut route);
        route.sync(&c, &mut b, T0 + HOUR);
        // After the new epoch's key file, a change file under epoch 1's key: an extension every
        // device would install.
        route.put(
            "planted",
            change_under(&c, &group(&c), "lost", "planted", 99),
        );
        let (entry, bytes) = route.files.last().unwrap().clone();
        assert!(matches!(
            b.received(&c, &entry, &bytes, T0 + 2 * HOUR),
            Received::Unreadable(_)
        ));
        assert_eq!(b.files().get("planted"), Some(&Known::Refused));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR, 2);
        for e in [&a, &b] {
            assert!(e.records().get("planted").is_none());
        }
        // Refused files go with the older epoch's files.
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 4 * HOUR, 3);
        assert!(!route.names().contains(&"planted"));
    }

    #[test]
    fn a_file_under_the_old_key_from_before_the_key_file_is_still_read() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut c3) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "c", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut c3], T0, 2);
        // b writes under epoch 1, then a removes c before reading it.
        b.edit("early", Kind::Setting, "value", json!(1), T0 + HOUR);
        route.sync(&c, &mut b, T0 + HOUR);
        a.remove("c", T0 + HOUR);
        let up = a.next_upload(&c, T0 + HOUR).unwrap();
        assert_eq!(up.kind, UploadKind::Keys);
        let at = route.put(&up.name, up.bytes);
        a.uploaded(at);
        route.sync(&c, &mut a, T0 + HOUR);
        assert!(a.records().get("early").is_some());
    }

    #[test]
    fn a_device_that_wrote_under_a_replaced_key_writes_it_again_under_the_new_one() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut c3) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "c", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut c3], T0, 2);
        a.remove("c", T0 + HOUR);
        route.sync(&c, &mut a, T0 + HOUR);
        // b uploads under epoch 1 before it read the new key file, which came first.
        b.edit("late", Kind::Setting, "value", json!(1), T0 + HOUR);
        let up = b.next_upload(&c, T0 + HOUR).unwrap();
        assert_eq!(up.kind, UploadKind::Change);
        let late = up.name.clone();
        let at = route.put(&up.name, up.bytes);
        b.uploaded(at);
        route.sync(&c, &mut a, T0 + HOUR + MIN);
        assert_eq!(a.files().get(&late), Some(&Known::Refused));
        assert!(a.records().get("late").is_none());
        // Once b reads the key file it writes a snapshot under the new key, which brings it.
        let kinds = route.sync(&c, &mut b, T0 + HOUR + 2 * MIN);
        assert_eq!(epoch_of(&b), 2);
        assert!(kinds.contains(&UploadKind::Snapshot));
        route.sync(&c, &mut a, T0 + HOUR + 3 * MIN);
        assert!(a.records().get("late").is_some());
    }

    #[test]
    fn a_key_a_removed_device_wrote_first_is_never_written_with() {
        // The device about to be removed starts the next epoch itself, before the removal
        // reaches the route: sealed to everyone, its epoch's record leaving itself out.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut lost) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "lost", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut lost], T0, 2);
        let theirs = EpochKeys::derive(&c, 2, [0; 32]);
        let everyone = [
            a.device_key().public,
            b.device_key().public,
            lost.device_key().public,
        ];
        let first = keys::key_file(&c, &group(&c), &theirs, lost.device_key(), &everyone);
        route.put("first", first);
        let mut members = RecordSet::new();
        for device in ["a", "b"] {
            members.set(
                &epoch_record_id(2),
                Kind::Epoch,
                &member_field(device),
                json!(true),
                Stamp::new(T0 + HOUR, 0, "lost"),
            );
        }
        let file = SyncFile {
            device: "lost".into(),
            seq: 50,
            time: T0 + HOUR,
            content: Content::Change,
            records: members,
        };
        route.put("members", seal_file(&c, &theirs, &file));
        a.remove("lost", T0 + HOUR);
        let kinds = route.sync(&c, &mut a, T0 + HOUR);
        // a reads the epoch the removed device started, and starts the next one at once.
        assert_eq!(kinds[0], UploadKind::Keys);
        assert_eq!(epoch_of(&a), 3);
        route.sync(&c, &mut b, T0 + HOUR + MIN);
        assert_eq!(b.current_keys(), a.current_keys());
        // Nothing went up under the removed device's key.
        let under_theirs = route
            .files
            .iter()
            .filter(|(e, _)| e.name != "members")
            .any(|(_, bytes)| open_file(&c, &theirs, bytes).is_ok());
        assert!(!under_theirs);
        // Nor does it get the next one: the key file it wrote first doesn't allow a later one
        // from it for epoch 3, which it can't authenticate anyway.
        assert!(!keys_for(&c, &route, lost.device_key())
            .iter()
            .any(|k| k.epoch == 3));
    }

    #[test]
    fn a_second_key_file_of_an_epoch_counts_only_from_a_device_the_first_went_to() {
        let c = FakeCrypto::default();
        let (one, two, three, outsider) = (
            DeviceKey::generate(&c),
            DeviceKey::generate(&c),
            DeviceKey::generate(&c),
            DeviceKey::generate(&c),
        );
        let entry = |n: u64| FileEntry {
            name: format!("k{n}"),
            cursor: n,
            size: 0,
        };
        let mut e = Engine::new("one", one.clone(), group(&c));
        // The first key sorts before the later one: still, the later one is written with.
        let first_keys = EpochKeys::derive(&c, 2, [0; 32]);
        let first = keys::key_file(
            &c,
            &group(&c),
            &first_keys,
            &two,
            &[one.public, two.public, three.public],
        );
        assert_eq!(e.received(&c, &entry(1), &first, T0), Received::Read);
        assert_eq!(e.current_keys(), &first_keys);
        // From a device it didn't go to: refused, even though it is authentic.
        let from_outsider = keys::key_file(
            &c,
            &group(&c),
            &EpochKeys::generate(&c, 2),
            &outsider,
            &[one.public, two.public],
        );
        assert!(matches!(
            e.received(&c, &entry(2), &from_outsider, T0),
            Received::Unreadable(_)
        ));
        // To someone it left out: refused.
        let wider = keys::key_file(
            &c,
            &group(&c),
            &EpochKeys::generate(&c, 2),
            &three,
            &[one.public, three.public, outsider.public],
        );
        assert!(matches!(
            e.received(&c, &entry(3), &wider, T0),
            Received::Unreadable(_)
        ));
        assert_eq!(e.current_keys(), &first_keys);
        // From one of its devices, to some of them: the later one is written with.
        let narrower_keys = EpochKeys::derive(&c, 2, [9; 32]);
        let narrower = keys::key_file(
            &c,
            &group(&c),
            &narrower_keys,
            &three,
            &[one.public, three.public],
        );
        assert_eq!(e.received(&c, &entry(4), &narrower, T0), Received::Read);
        assert_eq!(e.current_keys(), &narrower_keys);
        // Now the narrower one decides: two, left out, can't add one.
        let from_two = keys::key_file(
            &c,
            &group(&c),
            &EpochKeys::generate(&c, 2),
            &two,
            &[one.public],
        );
        assert!(matches!(
            e.received(&c, &entry(5), &from_two, T0),
            Received::Unreadable(_)
        ));
        // A later key file of the epoch not sealed to this device removes no one.
        let not_ours = keys::key_file(
            &c,
            &group(&c),
            &EpochKeys::generate(&c, 2),
            &three,
            &[three.public],
        );
        assert_eq!(e.received(&c, &entry(6), &not_ours, T0), Received::Read);
        assert_eq!(e.current_keys(), &narrower_keys);
        // Files under the first key from after the narrower key file are refused.
        let late = change_under(&c, &first_keys, "two", "x", 1);
        assert!(matches!(
            e.received(&c, &entry(7), &late, T0),
            Received::Unreadable(_)
        ));
        assert_eq!(e.files().get("k7"), Some(&Known::Refused));
    }

    #[test]
    fn its_own_key_file_that_an_earlier_one_doesnt_allow_is_dropped() {
        // a uploads a key file for epoch 2, then reads one that came before it which a isn't
        // allowed to follow: a doesn't write with its own key, which the others refuse.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        let earlier = EpochKeys::generate(&c, 2);
        let only_b = keys::key_file(
            &c,
            &group(&c),
            &earlier,
            b.device_key(),
            &[b.device_key().public],
        );
        route.put("only-b", only_b);
        a.set_recovery(&DeviceKey::generate(&c).public, "hash-r", T0 + HOUR);
        let up = a.next_upload(&c, T0 + HOUR).unwrap();
        assert_eq!(up.kind, UploadKind::Keys);
        let at = route.put(&up.name, up.bytes);
        a.uploaded(at);
        let (entry, bytes) = route.files[route.files.len() - 2].clone();
        assert_eq!(entry.name, "only-b");
        assert_eq!(a.received(&c, &entry, &bytes, T0 + HOUR), Received::Removed);
    }

    #[test]
    fn a_group_with_a_device_that_reads_only_the_version_before_gets_it() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut old) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "old", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut old], T0, 2);
        // What a device from before version 3 says in its record.
        a.records.set(
            "old",
            Kind::Device,
            DEVICE_READS,
            json!(2),
            Stamp::new(T0 + HOUR, 0, "old"),
        );
        a.remove("b", T0 + HOUR);
        route.sync(&c, &mut a, T0 + HOUR);
        assert_eq!(
            key_version_on(&route, 2),
            Some(keys::LEGACY_KEY_FILE_VERSION)
        );
        route.sync(&c, &mut old, T0 + HOUR + MIN);
        assert_eq!(old.current_keys(), a.current_keys());
    }

    #[test]
    fn state_saved_before_keys_had_origins_refuses_older_epochs_from_then_on() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, _lost) = removed_from_three(&c, &mut route);
        route.sync(&c, &mut b, T0 + HOUR);
        let mut saved: Value = serde_json::from_str(&b.save()).unwrap();
        saved.as_object_mut().unwrap().remove("keys");
        let mut loaded =
            Engine::load(&saved.to_string(), b.device_key().clone(), b.all_keys()).unwrap();
        assert_eq!(loaded.current_keys(), b.current_keys());
        route.put(
            "planted",
            change_under(&c, &group(&c), "lost", "planted", 99),
        );
        a.edit("new", Kind::Setting, "value", json!(1), T0 + 2 * HOUR);
        route.sync(&c, &mut a, T0 + 2 * HOUR);
        route.sync(&c, &mut loaded, T0 + 2 * HOUR);
        assert!(loaded.records().get("planted").is_none());
        assert!(loaded.records().get("new").is_some());
    }

    #[test]
    fn a_replaced_key_stays_replaced_when_the_route_loses_its_files() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (_a, mut b, _lost) = removed_from_three(&c, &mut route);
        route.sync(&c, &mut b, T0 + HOUR);
        b.route_lost();
        let planted = FileEntry {
            name: "planted".into(),
            cursor: 1,
            size: 0,
        };
        let bytes = change_under(&c, &group(&c), "lost", "planted", 99);
        assert!(matches!(
            b.received(&c, &planted, &bytes, T0 + 2 * HOUR),
            Received::Unreadable(_)
        ));
        assert!(b.records().get("planted").is_none());
        assert_eq!(b.files().get("planted"), Some(&Known::Refused));
    }

    /// A new epoch on `a`: a device it let in is removed again.
    fn rotate(c: &FakeCrypto, route: &mut Route, a: &mut Engine, who: &str, now: u64) {
        let before = a.current_keys().epoch;
        a.admit(c, &hello(who, &DeviceKey::generate(c)), now);
        a.remove(who, now);
        assert!(route.sync(c, a, now).contains(&UploadKind::Keys));
        assert_eq!(a.current_keys().epoch, before + 1);
    }

    #[test]
    fn rotations_reach_a_device_that_was_away_across_them() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut away) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "away", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut away], T0, 2);
        // Two epochs while it is away for longer than a device counts as active, so every
        // file of the older epochs goes.
        let later = T0 + INACTIVE_MILLIS + DAY;
        rotate(&c, &mut route, &mut a, "t1", later);
        rotate(&c, &mut route, &mut a, "t2", later + HOUR);
        a.edit("x", Kind::Setting, "value", json!(1), later + HOUR);
        settle(&c, &mut route, &mut [&mut a, &mut b], later + HOUR, 3);
        assert_eq!(b.current_keys(), a.current_keys());
        let old_files = |r: &Route| {
            r.files
                .iter()
                .filter(|(_, bytes)| !keys::is_key_file(bytes))
                .filter(|(_, bytes)| file::file_epoch(bytes).is_ok_and(|e| e < 3))
                .count()
        };
        assert_eq!(old_files(&route), 0);

        // A changed copy of the newest key file comes first: it is left alone.
        let (_, real) = route
            .files
            .iter()
            .rfind(|(_, bytes)| keys::is_key_file(bytes))
            .cloned()
            .unwrap();
        let mut tampered = real.clone();
        tampered[10] ^= 1;
        let entry = FileEntry {
            name: "tampered".into(),
            cursor: 0,
            size: 0,
        };
        assert!(matches!(
            away.received(&c, &entry, &tampered, later),
            Received::Unreadable(_)
        ));
        assert_eq!(away.current_keys().epoch, 1);

        // It comes back: each key file authenticates the next, up to the group's epoch.
        route.sync(&c, &mut away, later + 2 * HOUR);
        assert_eq!(away.current_keys(), a.current_keys());
        assert!(away.records().get("x").is_some());
        away.edit("y", Kind::Setting, "value", json!(2), later + 2 * HOUR);
        route.sync(&c, &mut away, later + 2 * HOUR);
        route.sync(&c, &mut a, later + 3 * HOUR);
        assert!(a.records().get("y").is_some());
    }

    #[test]
    fn a_device_that_joined_by_a_welcome_takes_later_epochs() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0);
        route.sync(&c, &mut a, T0);
        rotate(&c, &mut route, &mut a, "t1", T0 + HOUR);
        // It gets every key a has, as pairing's welcome brings them.
        let key = DeviceKey::generate(&c);
        a.admit(&c, &hello("new", &key), T0 + 2 * HOUR);
        let mut new = Engine::joined("new", key, a.all_keys()).unwrap();
        new.register("Phone", "android", "hash-new", T0 + 2 * HOUR);
        settle(&c, &mut route, &mut [&mut a, &mut new], T0 + 2 * HOUR, 2);
        rotate(&c, &mut route, &mut a, "t2", T0 + 3 * HOUR);
        route.sync(&c, &mut new, T0 + 3 * HOUR);
        assert_eq!(new.current_keys(), a.current_keys());
        assert_eq!(new.current_keys().epoch, 3);
        // And a removal ends it.
        a.remove("new", T0 + 4 * HOUR);
        route.sync(&c, &mut a, T0 + 4 * HOUR);
        let after = new.cursor();
        let results: Vec<Received> = route
            .files
            .clone()
            .iter()
            .filter(|(f, _)| f.cursor > after)
            .map(|(entry, bytes)| new.received(&c, entry, bytes, T0 + 5 * HOUR))
            .collect();
        assert!(results.contains(&Received::Removed));
    }

    #[test]
    fn a_recovery_record_deleted_by_an_older_version_comes_back_with_a_new_phrase() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        a.set_recovery(&[1; 32], "hash-r1", T0);
        a.delete(RECOVERY_RECORD, Kind::Recovery, T0 + 1);
        assert!(!a.has_recovery());
        a.set_recovery(&[2; 32], "hash-r2", T0 + 2);
        assert!(a.has_recovery());
        assert_eq!(a.recovery_token_hash().as_deref(), Some("hash-r2"));
    }

    /// The format version of `e`'s next upload.
    fn next_version(c: &FakeCrypto, e: &mut Engine, now: u64) -> u8 {
        let version = e.next_upload(c, now).expect("an upload").bytes[0];
        e.uploaded(e.cursor + 1);
        version
    }

    #[test]
    fn a_registered_device_says_it_reads_compressed_files() {
        let c = FakeCrypto::default();
        let a = registered(&c, "a", T0);
        let record = a.records.get(a.device()).expect("its record");
        assert_eq!(record.value(DEVICE_READS), Some(&json!(READS_FILE_VERSION)));
    }

    #[test]
    fn a_group_that_all_reads_them_gets_compressed_files() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        a.edit("r1", Kind::Bookmark, "title", json!("t"), T0 + HOUR);
        assert_eq!(next_version(&c, &mut a, T0 + HOUR), COMPRESSED_FILE_VERSION);
    }

    #[test]
    fn a_device_that_doesnt_say_it_reads_them_keeps_files_plain() {
        // A device from before compressed files has no `reads` in its record: the others write
        // plain files it can read, until it says otherwise.
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        a.edit("old", Kind::Device, DEVICE_NAME, json!("Old Mac"), T0);
        assert!(!a.group_reads_compressed());
        a.edit("r1", Kind::Bookmark, "title", json!("t"), T0 + 1);
        assert_eq!(next_version(&c, &mut a, T0 + 1), file::FILE_VERSION);
        a.edit("old", Kind::Device, DEVICE_READS, json!(1), T0 + 2);
        assert!(!a.group_reads_compressed());
        a.edit("old", Kind::Device, DEVICE_READS, json!(2), T0 + 3);
        assert!(a.group_reads_compressed());
        a.edit("r1", Kind::Bookmark, "title", json!("u"), T0 + 4);
        assert_eq!(next_version(&c, &mut a, T0 + 4), COMPRESSED_FILE_VERSION);
    }

    #[test]
    fn a_device_that_left_or_was_removed_holds_nothing_back() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        a.edit("left", Kind::Device, DEVICE_NAME, json!("Gone"), T0);
        a.edit("left", Kind::Device, DEVICE_LEFT, json!(true), T0);
        a.edit("removed", Kind::Device, DEVICE_NAME, json!("Removed"), T0);
        a.delete("removed", Kind::Device, T0);
        assert!(a.group_reads_compressed());
    }

    #[test]
    fn a_device_from_before_says_it_reads_them_in_its_next_upload() {
        // Its record was written without `reads`; updated, it adds it as it next writes.
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let id = a.device().to_string();
        a.edit(&id, Kind::Device, DEVICE_READS, Value::Null, T0);
        a.next_upload(&c, T0 + 1).expect("an upload");
        a.uploaded(a.cursor + 1);
        assert_eq!(
            a.records.get(&id).and_then(|r| r.value(DEVICE_READS)),
            Some(&json!(READS_FILE_VERSION))
        );
    }

    #[test]
    fn a_device_not_in_the_group_says_nothing() {
        let c = FakeCrypto::default();
        let mut a = device(&c, "a");
        a.say_what_this_device_reads(T0);
        assert!(a.records.get(a.device()).is_none());
    }

    #[test]
    fn after_a_removal_every_device_keeps_only_the_groups_store_tokens() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut c3) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "c", T0),
        );
        let mut left = registered(&c, "left", T0);
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut c3, &mut left],
            T0,
            2,
        );
        a.set_recovery(&[4; 32], "hash-r", T0 + MIN);
        left.leave(T0 + MIN);
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut left],
            T0 + MIN,
            2,
        );
        // No device was removed yet: nothing to keep.
        assert_eq!(b.tokens_to_keep(T0 + HOUR), None);

        a.remove("c", T0 + HOUR);
        let group = ["hash-a", "hash-b", "hash-r"].map(String::from).to_vec();
        assert_eq!(a.tokens_to_keep(T0 + HOUR), Some(group.clone()));
        // The others, once they read it, as much: the device that removed it may not ask.
        assert_eq!(b.tokens_to_keep(T0 + HOUR), None);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 1);
        assert_eq!(b.tokens_to_keep(T0 + 2 * HOUR), Some(group.clone()));

        // Kept: not again, until a token kept for being new grows old.
        b.tokens_kept(Some(MIN), T0 + 2 * HOUR);
        assert_eq!(b.tokens_to_keep(T0 + 2 * HOUR + MIN - 1), None);
        assert_eq!(b.tokens_to_keep(T0 + 2 * HOUR + MIN), Some(group));
        b.tokens_kept(None, T0 + 3 * HOUR);
        assert_eq!(b.tokens_to_keep(T0 + DAY), None);
        // Saved and loaded, that holds; another removal asks again.
        let loaded = Engine::load(&b.save(), b.device_key().clone(), b.all_keys()).unwrap();
        assert_eq!(loaded.tokens_to_keep(T0 + DAY), None);
        b.tokens_kept(Some(MIN), T0 + 3 * HOUR);
        let loaded = Engine::load(&b.save(), b.device_key().clone(), b.all_keys()).unwrap();
        assert_eq!(loaded.sweep_after, Some(T0 + 3 * HOUR + MIN));
        b.remove("a", T0 + DAY);
        assert_eq!(
            b.tokens_to_keep(T0 + DAY),
            Some(["hash-b", "hash-r"].map(String::from).to_vec())
        );
    }

    #[test]
    fn state_saved_before_tokens_were_kept_keeps_them_once_after_a_removal() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let mut saved: Value = serde_json::from_str(&a.save()).unwrap();
        let fields = saved.as_object_mut().unwrap();
        fields.remove("swept");
        fields.remove("sweep_after");
        let loaded =
            Engine::load(&saved.to_string(), a.device_key().clone(), a.all_keys()).unwrap();
        assert_eq!(loaded.tokens_to_keep(T0), None);
        let mut b = registered(&c, "b", T0);
        let mut route = Route::default();
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        a.remove("b", T0 + MIN);
        a.tokens_kept(None, T0 + MIN);
        let mut saved: Value = serde_json::from_str(&a.save()).unwrap();
        saved.as_object_mut().unwrap().remove("swept");
        let loaded =
            Engine::load(&saved.to_string(), a.device_key().clone(), a.all_keys()).unwrap();
        assert!(loaded.tokens_to_keep(T0 + MIN).is_some());
        for (field, value) in [("swept", json!("b")), ("sweep_after", json!("soon"))] {
            let mut bad: Value = serde_json::from_str(&a.save()).unwrap();
            bad[field] = value;
            let err = Engine::load(&bad.to_string(), a.device_key().clone(), a.all_keys());
            assert_eq!(err.err(), Some(LoadError(field.into())));
        }
    }

    #[test]
    fn removing_a_device_whose_record_names_anothers_token_takes_none_off() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        let mut lost = registered(&c, "lost", T0);
        let mut lost2 = registered(&c, "lost2", T0);
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut lost, &mut lost2],
            T0,
            2,
        );
        a.set_recovery(&[4; 32], "hash-r", T0 + MIN);
        // Before they were removed, stolen devices named b's token as their own, and the
        // recovery phrase's.
        lost.keep_token_hash("hash-b", T0 + MIN);
        lost2.keep_token_hash("hash-r", T0 + MIN);
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut lost, &mut lost2],
            T0 + MIN,
            2,
        );
        assert_eq!(a.remove("lost", T0 + HOUR), Some(String::new()));
        assert_eq!(a.remove("lost2", T0 + HOUR), Some(String::new()));
        // Its own: that one.
        assert_eq!(a.remove("b", T0 + HOUR), Some("hash-b".into()));
        assert_eq!(a.remove("nobody", T0 + HOUR), None);
    }

    #[test]
    fn a_device_puts_its_own_token_hash_back_into_its_record() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        // a writes over b's hash; b puts it back.
        a.edit(
            "b",
            Kind::Device,
            DEVICE_TOKEN_HASH,
            json!("forged"),
            T0 + MIN,
        );
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + MIN, 1);
        assert_eq!(
            b.records().get("b").unwrap().text(DEVICE_TOKEN_HASH),
            Some("forged")
        );
        b.keep_token_hash("hash-b", T0 + 2 * MIN);
        settle(&c, &mut route, &mut [&mut b, &mut a], T0 + 2 * MIN, 1);
        assert_eq!(
            a.records().get("b").unwrap().text(DEVICE_TOKEN_HASH),
            Some("hash-b")
        );
        // Nothing to write when it is right, or the device left.
        assert!(!b.has_pending());
        b.keep_token_hash("hash-b", T0 + HOUR);
        assert!(!b.has_pending());
        b.leave(T0 + HOUR);
        route.sync(&c, &mut b, T0 + HOUR);
        b.keep_token_hash("other", T0 + 2 * HOUR);
        assert!(!b.has_pending());
    }

    /// The writer of the key file `e` uploads next, as `e` reads it.
    fn next_key_file_writer(c: &FakeCrypto, e: &mut Engine, now: u64) -> Option<Key> {
        let upload = e.next_upload(c, now)?;
        assert_eq!(upload.kind, UploadKind::Keys);
        keys::read_key_file(c, e.device_key(), &upload.bytes)
            .unwrap()
            .writer
    }

    #[test]
    fn a_new_phrase_starts_its_epoch_with_a_key_file_its_own_key_wrote() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        let phrase = DeviceKey::generate(&c);
        a.set_recovery(&phrase.public, "hash-r", T0 + MIN);
        a.anchor_recovery(&c, &phrase);
        // Kept through a restart before it goes up.
        let mut a = Engine::load(&a.save(), a.device_key().clone(), a.all_keys()).unwrap();
        assert_eq!(
            next_key_file_writer(&c, &mut a, T0 + MIN),
            Some(phrase.public)
        );
        route.sync(&c, &mut a, T0 + MIN);
        assert_eq!(a.recovery_key_file, None);
        route.sync(&c, &mut b, T0 + MIN);
        assert_eq!(b.current_keys(), a.current_keys());
        assert!(!a.rotation_due() && !b.rotation_due());
    }

    #[test]
    fn a_phrases_key_file_for_devices_that_changed_since_isnt_used() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        let phrase = DeviceKey::generate(&c);
        a.set_recovery(&phrase.public, "hash-r", T0 + MIN);
        a.anchor_recovery(&c, &phrase);
        a.remove("b", T0 + MIN);
        let own = a.device_key().public;
        assert_eq!(next_key_file_writer(&c, &mut a, T0 + MIN), Some(own));
        assert_eq!(a.recovery_key_file, None);
    }

    #[test]
    fn a_phrases_own_key_file_needs_the_groups_phrase_and_devices_that_read_it() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        let phrase = DeviceKey::generate(&c);
        // Not the group's phrase.
        a.anchor_recovery(&c, &phrase);
        assert_eq!(a.recovery_key_file, None);
        // Replaced, or removed, before it went up.
        a.set_recovery(&phrase.public, "hash-r", T0 + MIN);
        a.anchor_recovery(&c, &phrase);
        a.set_recovery(&[5; 32], "hash-r2", T0 + MIN);
        assert_eq!(a.recovery_key_file, None);
        a.set_recovery(&phrase.public, "hash-r", T0 + MIN);
        a.anchor_recovery(&c, &phrase);
        a.remove_recovery(T0 + MIN);
        assert_eq!(a.recovery_key_file, None);
        // A device that reads only key files naming no writer.
        a.set_recovery(&phrase.public, "hash-r", T0 + MIN);
        a.edit("b", Kind::Device, DEVICE_READS, json!(2), T0 + MIN);
        a.anchor_recovery(&c, &phrase);
        assert_eq!(a.recovery_key_file, None);
        // State with a broken one doesn't load.
        let mut bad: Value = serde_json::from_str(&a.save()).unwrap();
        bad["recovery_key_file"] = json!("not base64!");
        let err = Engine::load(&bad.to_string(), a.device_key().clone(), a.all_keys());
        assert_eq!(err.err(), Some(LoadError("recovery_key_file".into())));
    }
}

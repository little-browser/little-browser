// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! One device's side of sync over a route (docs/design.md §8.4, §8.7), sans-IO. The engine
//! holds the merged records and decides what goes to the route and what to do with what comes
//! from it; the shell moves the bytes (the sync store through `store`, or a folder) and saves
//! the engine's state and keys.
//!
//! - **Change files.** Local edits ([`Engine::edit`], [`Engine::delete`]) wait in `pending` until
//!   [`Engine::next_upload`] seals them into the device's next change file. What came from other
//!   devices isn't uploaded again, except where this device changes it
//!   ([`Engine::convert_tabs`], [`Engine::renew_profile`]).
//! - **Mirrors.** The platform reports its trees, and the engine keeps each one's last report as
//!   its base, which tells a change made here from one that came from elsewhere
//!   ([`Engine::mirror_local`], [`Engine::settle_bases`]).
//! - **Reading.** The shell lists the route's files after [`Engine::cursor`], asks
//!   [`Engine::listed`] whether to fetch each, and hands each fetched file to
//!   [`Engine::received`], in cursor order. One that doesn't open is read again at the next checks
//!   ([`READ_TRIES`]); until the route was read to its end, nothing is decided for the group
//!   ([`Engine::read_through`]).
//! - **Read markers.** Each device keeps one marker file: up to which change file of each device
//!   it has merged, and when it last synced.
//! - **Snapshots.** Once a device has merged enough change files the newest snapshot doesn't
//!   cover (at least 20 adding up to half its size, or 500), it writes a snapshot of the merged
//!   state covering them, whatever the other devices merged: one that hasn't reads the snapshot
//!   instead. An hour later the covered change files and older snapshots are deleted
//!   ([`Engine::deletions`]).
//! - **Devices and epochs.** Each device has a device record (name, platform, public key, the
//!   hash of its store token). An epoch record lists the devices its key went to. When one of
//!   them left or was removed, the next remaining device to sync starts a new epoch: a key file
//!   sealed to the devices that remain and authenticated by the epoch before it (`keys`), then a
//!   snapshot under the new key. Files of older epochs go once every active device writes in the
//!   new one; key files stay. Two devices starting the same epoch at once each make a key, and
//!   the `keyring` module says which one every device goes by; a file under a key that a key file
//!   before it replaced is refused; and a key a removed device wrote or received is never written
//!   with (`rotation_due`). So a removed device, which still holds the old key, can neither hand
//!   the group a key of its own nor write records it merges. The recovery phrase goes with it,
//!   since it may have made the phrase ([`Engine::remove`]).
//! - **What a removed device may have written.** It could write every record before. So an epoch
//!   counts as told only by a field that names its key ([`Engine::is_told`]), no key goes to a
//!   device that the epoch before left out ([`Engine::epoch_devices`]) or whose public key another
//!   may have made up ([`Engine::is_unsure`]), and a phrase's token is the one its maker wrote with
//!   the phrase ([`Engine::note_phrase`]).
//! - **A device let in while an epoch begins** isn't among those its key goes to. The device that
//!   let it in seals it the key ([`Engine::give_again`]), and it waits for that
//!   ([`Engine::is_left_out`]).
//! - **A device that a key file cheats**, naming it without giving it the key, waits for the key
//!   from any other device, and replaces it if none gives it ([`Engine::replace_key`]).
//! - **Back after over a year** ([`Engine::came_back`]): the group has forgotten deletes this
//!   device missed, so it takes the group's records in place of its own.
//! - **A route that lost its data** ([`Engine::route_lost`]): the device starts over with a
//!   snapshot, and the others do the same when they notice.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use serde_json::{json, Value};

use super::clock::{self, Clock, Stamp};
use super::crypto::{Crypto, Key};
use super::file::{
    self, open_file, parse_record, parse_stamp, record_json, seal_file, seal_file_compressed,
    seqs_json, stamp_json, Content, FileError, Seqs, SyncFile, COMPRESSED_FILE_VERSION,
    READS_FILE_VERSION,
};
use super::keyring::{seals_again, KeyRing};
use super::keys::{self, DeviceKey, EpochKeys, KeyFile};
use super::mirror::{self, LocalNode, Scope};
use super::pairing::{GroupKey, Hello, KnownDevice, WELCOME_KEYS_MAX};
use super::profiles;
use super::records::{is_expired, Kind, Record, RecordSet, TOMBSTONE_MILLIS, VALUE};
use super::store::{b64, key_from, new_file_name, FileEntry};
use super::told::{Came, Maker, News, PhraseInfo, Told, LET_IN_BY_PHRASE};

const DAY: u64 = 24 * 60 * 60 * 1000;
/// A device that hasn't synced for this long is inactive: the files of older epochs stop waiting
/// for it to move on, and the device list shows it as away.
pub const INACTIVE_MILLIS: u64 = 90 * DAY;
/// How long after a snapshot the files it covers are deleted: time for a device that listed
/// them to fetch them. One that finds a file gone moves past it, and the snapshot has its records.
pub const SNAPSHOT_GRACE_MILLIS: u64 = 60 * 60 * 1000;
/// A snapshot is written once this device merged at least this many change files that are in none
/// yet, and they add up to half the newest snapshot's size: a snapshot is a copy of
/// everything, so writing one for every few small changes would fill the group with copies.
pub const SNAPSHOT_AFTER_FILES: usize = 20;
/// ... or once this many are, whatever their size, so a new device doesn't read too many files.
pub const SNAPSHOT_AFTER_FILES_ANY_SIZE: usize = 500;
/// How many checks a file that doesn't open is read in, before it is left alone as unreadable:
/// a download changed on the way, or a key this device gets later, reads at the next.
pub const READ_TRIES: u32 = 3;
/// The shortest time between two read markers of a device, when only what it merged changed.
pub const MARKER_MIN_MILLIS: u64 = 10 * 60 * 1000;
/// A device's read marker is renewed at least this often, so the others see it is active.
pub const MARKER_MAX_MILLIS: u64 = DAY;

/// How long a device waits for a key from the device that let it in ([`Engine::is_left_out`]).
pub const KEY_WAIT_MILLIS: u64 = 7 * DAY;
/// Files this device can't take that come at most this far apart are of one line
/// ([`Engine::is_left_out`]).
const STRANGE_GAP_MILLIS: u64 = 4 * DAY;

/// How long the sync store surely keeps a token it let in, whatever a device asks it to keep: the
/// store's day, less an hour for clocks that differ.
const TOKEN_NEW_MILLIS: u64 = DAY - 60 * 60 * 1000;

/// How far past the last change file of a device that this one knows of another's word on it is
/// taken: no device writes that many, and a device that breaks the rules could end the numbers
/// ([`file::MAX_SEQ`]) with one claim, after which nobody reads what the device writes.
const SEQ_AHEAD_MAX: u64 = 1 << 32;

/// The most token hashes the sync store takes in one `tokens/keep`.
const KEEP_TOKENS_MAX: usize = 64;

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
/// The id of the device that let this one in, or [`LET_IN_BY_PHRASE`] on one restored from the
/// recovery phrase; missing on a group's first device and on one let in by a device from before it
/// was written. Only that device seals it the key of an epoch that
/// began while it was being let in ([`Engine::give_again`]).
pub const DEVICE_LET_IN_BY: &str = "let_in_by";
/// The newest sync file format version the device reads (file.rs); missing on a device from
/// before compressed files, which reads only version 1.
pub const DEVICE_READS: &str = "reads";
/// `true` on a device that knows tab records (`super::tabs`): once every device of the group says
/// so, the group's tabs become tab records.
pub const DEVICE_TABS: &str = "tabs";

/// The recovery record's id, and its fields: the recovery key's public half (base64url) and its
/// store token's hash.
pub const RECOVERY_RECORD: &str = "recovery";
pub const RECOVERY_PUBLIC_KEY: &str = "public_key";
pub const RECOVERY_TOKEN_HASH: &str = "token_hash";
/// The epoch record's field naming the recovery key its key was sealed to (null: none).
const EPOCH_RECOVERY: &str = "recovery";

/// The epoch record's field that whoever started the epoch with the key `id` writes, right after
/// its key file. By key, since two devices may start an epoch at once, and others write in its
/// record too.
fn began_field(id: &Key) -> String {
    format!("began:{}", b64(id))
}

/// The id of epoch `n`'s record.
pub fn epoch_record_id(epoch: u32) -> String {
    format!("epoch-{epoch}")
}

/// The epoch that `id` is the id of the record of ([`epoch_record_id`]).
pub(super) fn epoch_of(id: &str) -> Option<u32> {
    id.strip_prefix("epoch-")?.parse().ok()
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
    /// know). It is left alone; one that may open later is read again in the next checks first
    /// ([`READ_TRIES`]).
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
    /// A key file: a new epoch's, or one sealing an epoch's key again.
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
    /// The id of the key it is sealed under; a key file, of the one it is authentic under.
    under: Key,
    /// An epoch's key file as this device reads it, whose keys it writes with once it is up.
    key_file: Option<KeyFile>,
    /// A key file sealing a key again to devices that don't have it.
    given: Option<Given>,
}

/// Whom a key file seals a key to again, by public key, the devices of the group among them with
/// their ids, and when it was made: once it is up, they count among the epoch's devices.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Given {
    /// The key's id.
    key: Key,
    to: Vec<Key>,
    devices: Vec<(String, Key)>,
    at: u64,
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
    /// Its clock runs more than a day ahead, as its newest read marker says.
    pub wrong_clock: bool,
    /// Who let it in, and when.
    pub added: Came,
}

/// Why saved state couldn't be loaded.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LoadError(pub String);

/// Whether a read marker this device wrote at `time` is from a clock that ran ahead of `now`, by
/// more than markers are apart anyway.
fn ahead_of(time: u64, now: u64) -> bool {
    time > now.saturating_add(MARKER_MIN_MILLIS)
}

/// Each platform tree's base, by the mirror's name: shared, since the saved ones are mostly the
/// same.
type Bases = BTreeMap<String, Arc<Vec<LocalNode>>>;

/// What [`Engine::settle_bases`] did.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Settled {
    /// The state changed: save it.
    pub save: bool,
    /// Call it again after a while.
    pub again: bool,
}

/// What a platform's report of its tree is ([`Engine::mirror_local`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Report {
    /// The tree changed here: all of it.
    Changed,
    /// The tree after applying the records' target: all of it.
    Applied,
    /// The items of a kind kept by key that changed here.
    Items,
}

/// Files that keep coming though this device can't take them ([`Engine::strange_file`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Strange {
    since: u64,
    last: u64,
    cursor: u64,
}

impl Strange {
    fn load(v: &Value) -> Option<Self> {
        Some(Strange {
            since: v[0].as_u64()?,
            last: v[1].as_u64()?,
            cursor: v[2].as_u64()?,
        })
    }
}

/// A device to let in, as its hello says: what its record gets.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Admitted {
    device: String,
    name: String,
    platform: String,
    public_key: Key,
    /// Its store token's hash; empty for own storage.
    token_hash: String,
    reads: Option<u8>,
}

impl Admitted {
    fn new(crypto: &dyn Crypto, hello: &Hello) -> Self {
        let token_hash = hello.token.map(|t| super::store::token_hash(crypto, &t));
        Admitted {
            device: hello.device.clone(),
            name: clean_device_name(&hello.name).unwrap_or_default(),
            platform: clean_device_platform(&hello.platform).to_string(),
            public_key: hello.public_key,
            token_hash: token_hash.unwrap_or_default(),
            reads: hello.reads,
        }
    }

    fn save(&self) -> Value {
        json!({"device": self.device, "name": self.name, "platform": self.platform,
               "public_key": b64(&self.public_key), "token_hash": self.token_hash,
               "reads": self.reads})
    }

    fn load(v: &Value) -> Option<Self> {
        let text = |name: &str| v[name].as_str().map(str::to_string);
        Some(Admitted {
            device: text("device")?,
            name: text("name")?,
            platform: text("platform")?,
            public_key: key_from(v["public_key"].as_str()?)?,
            token_hash: text("token_hash")?,
            reads: match &v["reads"] {
                Value::Null => None,
                reads => Some(u8::try_from(reads.as_u64()?).ok()?),
            },
        })
    }
}

/// The epoch that has to follow a removal made here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Removal {
    /// The id of its key, once this device made it.
    key: Option<Key>,
}

/// One device's sync state for one group.
#[derive(Debug, Clone)]
pub struct Engine {
    clock: Clock,
    device_key: DeviceKey,
    /// The group's keys this device has, and which of them the group goes by.
    keys: KeyRing,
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
    /// The id of the key that each change file and snapshot in `files` is under, as far as this
    /// device has seen: when two started an epoch at once, a device let in meanwhile only gets the
    /// key in use, so what is under the other is as good as of an older epoch
    /// ([`Engine::is_behind`]).
    under: BTreeMap<String, Key>,
    /// Files that didn't open, by name, and in how many checks: each is read again at the next
    /// check, up to [`READ_TRIES`] in all.
    retrying: BTreeMap<String, u32>,
    /// The cursor of the first file that didn't open in this check and is read again at the next:
    /// this device's cursor stays before it, and what is after it is read all the same.
    held_at: Option<u64>,
    /// The files read again for the key of an epoch that is still to come, by name: not fetched
    /// again until it came. Not saved.
    locked: BTreeMap<String, u32>,
    /// In this check: the cursor of the first key file that is read again at the next. Every sync
    /// file after it waits for it, since it may say that their key was replaced. Other key files
    /// don't: in whatever order this device reads them, it works out the same (`keyring`).
    early: Option<u64>,
    /// In this check, a file was read for the last time ([`READ_TRIES`]) and left alone.
    gave_up: bool,
    /// This device got a key since it left files alone as unreadable, which may open now, or learnt
    /// that the group went by a key for longer than it thought when it refused files under it: the
    /// next check reads them once more, and until then this one hasn't read everything.
    read_unreadable: bool,
    /// Who let this device in (its device's public key), as the welcome says: the one device
    /// that seals it the key of an epoch that began meanwhile ([`Engine::welcomed`]).
    admitter: Option<Key>,
    /// The cursor of the first file from another device that carried this device's record:
    /// from then on the group knows of it, and an epoch's key file not sealed to it means it was
    /// removed. `None` for a device just let in, until then.
    known_at: Option<u64>,
    /// Since when this device has seen that the group knows of it (wall clock).
    known_since: Option<u64>,
    /// The same by the key the file was written under: one that landed after its key was replaced
    /// is refused by the others, so it tells them nothing of this device.
    known_under: BTreeMap<Key, u64>,
    /// Since when this device waits for its admitter to seal it an epoch's key (wall clock).
    waiting_since: Option<u64>,
    /// Others' files of this device's epoch or a later one that it can't take: since when they
    /// keep coming, and when and where on the route the last one did.
    strange: Option<Strange>,
    /// When a file of each other device last opened under the current key.
    heard: BTreeMap<String, u64>,
    /// The newest file version it reads, as an older version of Little Browser would.
    #[cfg(test)]
    reads: u8,
    /// The cursor of the first key file of version 3 or later that this device knows of: from
    /// then on the group's key files are, and one of version 2 doesn't count.
    v3_at: Option<u64>,
    /// The key of the recovery phrase made here, for the key files this device writes until the
    /// phrase opens the group ([`Engine::keep_phrase`]). A secret, so not in the saved state: the
    /// shell keeps it with the group's keys ([`Engine::phrase`]).
    phrase: Option<DeviceKey>,
    /// When this device first read each key file, and each snapshot and read marker of another
    /// device, on its own clock: the time inside is the writer's, which may run fast or slow
    /// ([`Engine::seen_at`]).
    seen: BTreeMap<String, u64>,
    /// When this device last read the route through (wall clock, milliseconds): one that
    /// hasn't for longer than the group keeps deletes takes the group's records in place of its
    /// own ([`Engine::came_back`]). `None` until its first read.
    read_at: Option<u64>,
    /// While a device back after over a year reads the route again ([`Engine::came_back`]): the
    /// group's records as read so far. Its own stay as they were, for its platform, until it
    /// has read them all.
    away: Option<RecordSet>,
    /// What this device had when it took the group's records in place of its own, without what it
    /// had made since it last read: of each record, its kind and the fields that say which mirror
    /// it is in. Its platform still has them, over a year old, until it took the group's too, so
    /// none of them goes up as made or changed here ([`Engine::mirror_local`]).
    before_away: RecordSet,
    /// This device took the group's records in place of its own, for the shell to replace its
    /// models with them, until it has noted that ([`Engine::replacement_noted`]).
    replaced_after_away: bool,
    /// The store's latest time in this check, if it says ([`Engine::store_says`]).
    store_time: Option<u64>,
    /// Per device, the last change file this device has merged (itself included).
    merged: Seqs,
    /// The devices with a change file this one passed by though it merged later ones (refused, or
    /// left alone as unreadable): the last one up to which it merged them all, and the ones it
    /// merged since, until a snapshot covers the missed one ([`Engine::covers`]).
    missed: BTreeMap<String, (u64, BTreeSet<u64>)>,
    /// Each other device's public key and store token hash, base64url: as the device that let this
    /// one in knew them, else as its record first gave them here. A device keeps both for as long
    /// as its id, and any other can write over them in its record ([`Engine::public_key_of`]).
    device_keys: BTreeMap<String, String>,
    device_tokens: BTreeMap<String, String>,
    /// The devices whose public key and token hash above are surely theirs: those this device let
    /// in, and those that the one that let this one in knew.
    vouched: BTreeSet<String>,
    /// The other devices whose record gave two public keys: one of the two is another device's
    /// making, and which can't be told here ([`Engine::is_unsure`]).
    unsure: BTreeSet<String>,
    /// The store token's hash of each phrase the group's record names, by the phrase's public key,
    /// as whoever made it wrote them, both at once: any device can write another over it.
    phrase_tokens: BTreeMap<String, String>,
    /// When the phrase in `phrase` was made, on this device's clock.
    phrase_made: Option<u64>,
    /// The files left alone that open for no device ([`Engine::junk`]).
    junk: BTreeSet<String>,
    /// A removal made here, of a device or of the recovery phrase, until the group goes by an
    /// epoch that this device started since ([`Engine::removal_open`]).
    removal: Option<Removal>,
    /// The id of the key in use, and when this device first read the route with it (wall clock,
    /// milliseconds; [`Engine::abandoned`]).
    in_use_since: Option<(Key, u64)>,
    /// Sync is being turned off here ([`Engine::leave`]).
    leaving: bool,
    /// Upload a snapshot before anything else: the route lost its data, or a new epoch began.
    snapshot_first: bool,
    /// The devices removed or left whose store tokens are known to be gone: the store kept only the
    /// group's since ([`Engine::tokens_to_keep`]).
    swept: BTreeSet<String>,
    /// Those whose tokens the store is asked to take off now.
    sweeping: BTreeSet<String>,
    /// When keeping the group's tokens again would take more off: a token the store kept for
    /// being new (wall-clock milliseconds).
    sweep_after: Option<u64>,
    /// Each platform tree as it last went up ([`Engine::mirror_local`]), by its name.
    mirrors: Bases,
    /// Each tree as a version that kept no bases last sent it, for one with no base yet: what is
    /// unchanged here since isn't written over newer values (`mirror::local_edits_by`).
    sent: Bases,
    /// The bases the saved state has, and the ones it has next ([`Engine::settle_bases`]).
    settled: Bases,
    settling: Bases,
    /// The mirrors that reported a change since this session began.
    reported: BTreeSet<String>,
    /// The phrase and devices this device's user knows of ([`Engine::news`]); `None` until this
    /// device has read the group once: what is there then is no news.
    told: Option<Told>,
    /// The phrase made on this device last, and the devices it let in, as it knows itself: the
    /// group's records only say so ([`Engine::came`]).
    made_here: Told,
    /// The device that a welcome went out to, until it is known to have read it
    /// ([`Engine::welcoming`]).
    letting_in: Option<Admitted>,
    /// The same from the saved state: this device quit before it heard.
    quit_letting_in: Vec<Admitted>,
}

impl Engine {
    /// A device joining a group (or starting it) with the keys of its current epoch.
    pub fn new(device: &str, device_key: DeviceKey, keys: EpochKeys) -> Self {
        Engine {
            clock: Clock::new(device),
            device_key,
            keys: KeyRing::new(keys),
            records: RecordSet::new(),
            pending: RecordSet::new(),
            outgoing: None,
            seq: 0,
            cursor: 0,
            last_upload: 0,
            files: BTreeMap::new(),
            sizes: BTreeMap::new(),
            under: BTreeMap::new(),
            retrying: BTreeMap::new(),
            held_at: None,
            locked: BTreeMap::new(),
            early: None,
            gave_up: false,
            read_unreadable: false,
            admitter: None,
            known_at: Some(0),
            known_since: Some(0),
            known_under: BTreeMap::new(),
            waiting_since: None,
            strange: None,
            heard: BTreeMap::new(),
            #[cfg(test)]
            reads: READS_FILE_VERSION,
            v3_at: None,
            phrase: None,
            seen: BTreeMap::new(),
            read_at: None,
            away: None,
            before_away: RecordSet::new(),
            replaced_after_away: false,
            store_time: None,
            merged: Seqs::new(),
            missed: BTreeMap::new(),
            device_keys: BTreeMap::new(),
            device_tokens: BTreeMap::new(),
            vouched: BTreeSet::new(),
            unsure: BTreeSet::new(),
            phrase_tokens: BTreeMap::new(),
            phrase_made: None,
            junk: BTreeSet::new(),
            removal: None,
            in_use_since: None,
            leaving: false,
            snapshot_first: false,
            swept: BTreeSet::new(),
            sweeping: BTreeSet::new(),
            sweep_after: None,
            mirrors: Bases::new(),
            sent: Bases::new(),
            settled: Bases::new(),
            settling: Bases::new(),
            reported: BTreeSet::new(),
            told: None,
            made_here: Told::default(),
            letting_in: None,
            quit_letting_in: Vec::new(),
        }
    }

    /// A device that goes by these keys of the group, got without their key files. `None` without
    /// any.
    pub fn joined(device: &str, device_key: DeviceKey, keys: Vec<EpochKeys>) -> Option<Self> {
        let keys = keys.into_iter().map(GroupKey::new).collect();
        let mut engine = Engine::welcomed(device, device_key, keys, None)?;
        engine.known_at = Some(0);
        Some(engine)
    }

    /// A device a welcome just let in (pairing's `Welcome`), by the device whose public key is
    /// `admitter` (`None` from a version that doesn't say): an epoch's key file that leaves it
    /// out before the group knows of it doesn't mean it was removed, and the admitter seals it
    /// that epoch's key. `None` without any keys.
    pub fn welcomed(
        device: &str,
        device_key: DeviceKey,
        keys: Vec<GroupKey>,
        admitter: Option<Key>,
    ) -> Option<Self> {
        let first = keys.first()?.keys.clone();
        let mut engine = Engine::new(device, device_key, first);
        engine.keys = KeyRing::welcomed(keys)?;
        engine.admitter = admitter;
        engine.known_at = None;
        engine.known_since = None;
        Some(engine)
    }

    /// A device that restores the group from key files its recovery phrase vouches for, each with
    /// its cursor on the route: `device_key` is the phrase's own until it has read the group
    /// ([`Engine::use_device_key`]). `None` without any.
    pub fn restored(
        device: &str,
        device_key: DeviceKey,
        files: Vec<(KeyFile, u64)>,
    ) -> Option<Self> {
        let keys = KeyRing::from_files(files)?;
        let mut engine = Engine::new(device, device_key, keys.current_keys().clone());
        engine.keys = keys;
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
        self.keys.current_keys()
    }

    /// Every key this device has, for the shell to keep in the keychain after it changed.
    pub fn all_keys(&self) -> Vec<EpochKeys> {
        self.keys.all().into_iter().cloned().collect()
    }

    /// The group's keys for the welcome of the device with public key `to`, which has them from
    /// then on.
    pub fn give_keys(&mut self, to: &Key) -> Vec<GroupKey> {
        let keys = self.keys.to_give(WELCOME_KEYS_MAX, self.cursor);
        for given in &keys {
            self.keys.gave(&given.keys.id, [*to]);
        }
        keys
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
    /// the value a live record already has writes nothing, and neither does an edit to a deleted
    /// record (the group no longer has it: [`Engine::revive`] brings it back first).
    pub fn edit(&mut self, id: &str, kind: Kind, field: &str, value: Value, now: u64) -> bool {
        match self.records.get(id) {
            Some(r) if r.is_deleted() => false,
            Some(r) if r.value(field) == Some(&value) => false,
            _ => self.write(id, kind, field, value, now),
        }
    }

    /// Writes one field whatever the records have, stamped later than the field's current
    /// stamp and the record's delete, so a local edit always wins over what this device has
    /// seen (docs/design.md §8.3, Clocks).
    fn write(&mut self, id: &str, kind: Kind, field: &str, value: Value, now: u64) -> bool {
        let stamp = self.stamp_after(id, Some(field), now);
        self.write_at(id, kind, field, value, stamp)
    }

    /// Writes one field at `stamp`, for the others too if it wins here. It doesn't over the last
    /// stamp there is, which only a device that breaks the rules writes: sent all the same, it
    /// would be written again at every check.
    fn write_at(&mut self, id: &str, kind: Kind, field: &str, value: Value, stamp: Stamp) -> bool {
        let wins = self
            .records
            .set(id, kind.clone(), field, value.clone(), stamp.clone());
        if wins {
            self.pending.set(id, kind, field, value, stamp);
        }
        wins
    }

    /// A stamp for a local change of record `id` at `now`: of its field `field`, or, for `None`,
    /// of the record itself (a delete, a return). The clock's, or, when what it changes has a
    /// later one (from a device whose clock runs ahead, or because this device's was set back),
    /// just after it. So a delete is never older than what it deletes, and is remembered as long.
    fn stamp_after(&mut self, id: &str, field: Option<&str>, now: u64) -> Stamp {
        let stamp = self.clock.now(now);
        let Some(record) = self.records.get(id) else {
            return stamp;
        };
        let current = match field {
            None => record.newest_stamp(),
            Some(field) => record
                .fields
                .get(field)
                .map(|f| &f.stamp)
                .into_iter()
                .chain(record.deleted.as_ref())
                .chain(record.fields.get(super::records::REVIVED).map(|f| &f.stamp))
                .max(),
        };
        match current {
            Some(c) if *c >= stamp => c.next(self.device()),
            _ => stamp,
        }
    }

    /// Local edits from a mirror (`mirror::local_edits_since`), at wall-clock `now`. Returns
    /// whether any changed anything. The sets of a record revived or marked whole go up whole.
    pub fn apply(&mut self, edits: &[super::mirror::Edit], now: u64) -> bool {
        use super::mirror::Edit as E;
        let mut whole: BTreeSet<&str> = BTreeSet::new();
        let mut changed = false;
        for edit in edits {
            changed |= match edit {
                E::Set {
                    id,
                    kind,
                    field,
                    value,
                } if whole.contains(id.as_str()) => {
                    self.write(id, kind.clone(), field, value.clone(), now)
                }
                E::Set {
                    id,
                    kind,
                    field,
                    value,
                } => self.edit(id, kind.clone(), field, value.clone(), now),
                E::Delete { id, kind } if *kind == Kind::Space => self.delete_space(id, now),
                E::Delete { id, kind } => self.delete(id, kind.clone(), now),
                E::Revive { id, kind } => {
                    whole.insert(id);
                    self.revive(id, kind.clone(), now)
                }
                E::Whole { id, .. } => {
                    whole.insert(id);
                    false
                }
            };
        }
        changed
    }

    /// A local delete, at wall-clock `now`. A kind kept by key leaves its base too. What names a
    /// deleted profile isn't deleted (docs/design.md §8.3, Profiles): a device that keeps the
    /// profile keeps it.
    pub fn delete(&mut self, id: &str, kind: Kind, now: u64) -> bool {
        if kind.kept_by_key() {
            for base in self.mirrors.values_mut() {
                if base.iter().any(|n| n.id == id) {
                    Arc::make_mut(base).retain(|n| n.id != id);
                }
            }
        }
        // A sent page names the space it came from, and is its receiver's to delete.
        let of_none = matches!(kind, Kind::Profile | Kind::SentTab) || kind.keeps_keys();
        if !of_none && self.names_deleted_profile(id) {
            return false;
        }
        // Never dated before a time this device knows has passed, whatever its clock says now: a
        // delete is remembered for a year from its date.
        let passed = self.store_time.or(self.read_at).unwrap_or(0);
        let stamp = self.stamp_after(id, None, now.max(passed));
        let wins = self.records.delete(id, kind.clone(), stamp.clone());
        if wins {
            self.pending.delete(id, kind, stamp);
        }
        wins
    }

    /// Whether record `id` names a deleted profile, or a space of one ([`profiles::frozen`]).
    fn names_deleted_profile(&self, id: &str) -> bool {
        let profile = |record: &str| self.records.get(record)?.text(profiles::PROFILE);
        let space = |record: &str| self.records.get(record)?.text(profiles::SPACE);
        profile(id)
            .or_else(|| profile(space(id)?))
            .and_then(|p| self.records.get(p))
            .is_some_and(|p| p.kind == Kind::Profile && p.is_deleted())
    }

    /// Deletes space `id` and its tabs and tab groups (of every tab kind), at wall-clock `now`.
    fn delete_space(&mut self, id: &str, now: u64) -> bool {
        let tabs: Vec<(String, Kind)> = self
            .records
            .live()
            .filter(|r| {
                matches!(
                    r.kind,
                    Kind::Tab
                        | Kind::TabGroup
                        | Kind::PinnedTab
                        | Kind::PinnedGroup
                        | Kind::TodayTab
                        | Kind::TodayGroup
                ) && r.text(profiles::SPACE) == Some(id)
            })
            .map(|r| (r.id.clone(), r.kind.clone()))
            .collect();
        for (tab, kind) in tabs {
            self.delete(&tab, kind, now);
        }
        self.delete(id, Kind::Space, now)
    }

    /// A platform's report of its tree (docs/design.md §8.3, Mirrors), at wall-clock `now`.
    /// `mirror` names the tree (its kinds and scope); the engine keeps (and saves) each tree's
    /// last report as its base.
    ///
    /// - [`Report::Changed`]: the tree changed here; `nodes` are all of it. What changed since
    ///   the base goes up, deletes for nodes the base had included
    ///   ([`mirror::local_edits_since`]), and `nodes` become the base.
    /// - [`Report::Applied`]: the platform applied the records' target; `nodes` are what it has
    ///   now and become the base, and nothing goes up. A node the records never had (made here
    ///   meanwhile) stays out of the base, so the next report sends it.
    /// - [`Report::Items`]: a kind kept by key sends only the items that changed, which go up as
    ///   they are and join the base; one it removed is deleted with [`Engine::delete`].
    ///
    /// Returns whether anything changed.
    pub fn mirror_local(
        &mut self,
        mirror: &str,
        nodes: &[LocalNode],
        kinds: &[Kind],
        scope: Option<Scope>,
        report: Report,
        now: u64,
    ) -> bool {
        self.say_this_device_knows_tabs(now);
        let known: Vec<LocalNode>;
        let nodes = if self.before_away.is_empty() || report == Report::Applied {
            nodes
        } else {
            known = self.without_before_away(mirror, nodes);
            &known
        };
        match report {
            Report::Changed => {
                // Bookmarks are in a file of their own. One lost or reset since the last session
                // is empty, or a new one: they come back from the group, and none is deleted.
                let first = self.reported.insert(mirror.to_string());
                let lost = first
                    && kinds.contains(&Kind::Bookmark)
                    && self
                        .mirror_base(mirror)
                        .is_some_and(|base| mirror::lost(base, nodes))
                    && self.forget_base(mirror);
                let mut edits = mirror::local_edits_by(
                    nodes,
                    &self.records,
                    kinds,
                    scope,
                    self.mirror_base(mirror),
                    self.sent.get(mirror).map(|sent| sent.as_slice()),
                    self.device(),
                );
                // A profile takes its passwords and history along on every device: only the shell
                // saying that the user deleted it does that ([`Engine::delete`]).
                edits.retain(|e| {
                    !matches!(
                        e,
                        mirror::Edit::Delete {
                            kind: Kind::Profile,
                            ..
                        }
                    )
                });
                let edits = self.unfrozen(edits, nodes);
                let changed = self.apply(&edits, now);
                self.set_base(mirror, nodes);
                changed || lost
            }
            Report::Applied => {
                self.set_base(mirror, nodes);
                self.took_the_groups(nodes, kinds, scope)
            }
            Report::Items => {
                let device = self.device();
                let edits =
                    mirror::local_edits_by(nodes, &self.records, kinds, scope, None, None, device);
                let edits = self.unfrozen(edits, nodes);
                let changed = self.apply(&edits, now);
                let items: BTreeSet<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
                let base = Arc::make_mut(self.mirrors.entry(mirror.to_string()).or_default());
                // One past its time is gone from the platform too, by itself.
                base.retain(|n| {
                    !items.contains(n.id.as_str()) && !is_expired(&n.kind, n.fields.get(VALUE), now)
                });
                base.extend(nodes.iter().cloned());
                changed
            }
        }
    }

    /// `mirror`'s base is `nodes` from now on, but for those the group has no record of (made
    /// here since the records were applied, or in a deleted profile): they are still to go up.
    /// So is what changed in a deleted profile, once this device keeps it under a new id: what
    /// names one, and isn't as the records have it, stays as the base had it.
    /// The same as before, it stays shared. A space or profile the platform no longer has, or
    /// can't show yet, takes the bases of what was in it along: once it is back, its tabs and
    /// bookmarks meet the group's, and none is deleted.
    fn set_base(&mut self, mirror: &str, nodes: &[LocalNode]) {
        let gone: BTreeSet<String> = profiles::deleted(&self.records).into_iter().collect();
        let known: Vec<LocalNode> = nodes
            .iter()
            .filter(|n| self.records.get(&n.id).is_some())
            .filter_map(|n| {
                let as_recorded = |r: &Record| {
                    r.text(super::tree::PARENT) == n.parent.as_deref()
                        && n.fields.iter().all(|(field, v)| r.value(field) == Some(v))
                };
                if self.names_one_of(&gone, &n.id, Some(n))
                    && !self.records.get(&n.id).is_some_and(as_recorded)
                {
                    let base = self.mirror_base(mirror).unwrap_or_default();
                    return base.iter().find(|b| b.id == n.id).cloned();
                }
                Some(n.clone())
            })
            .collect();
        if self.mirror_base(mirror) == Some(&known[..]) {
            return;
        }
        let here: BTreeSet<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
        let left: BTreeSet<String> = self
            .mirror_base(mirror)
            .unwrap_or_default()
            .iter()
            .filter(|n| matches!(n.kind, Kind::Space | Kind::Profile))
            .filter(|n| !here.contains(n.id.as_str()))
            .map(|n| n.id.clone())
            .collect();
        if !left.is_empty() {
            for bases in self.every_base() {
                bases.retain(|name, _| !mirror_scope_id(name).is_some_and(|id| left.contains(&id)));
            }
        }
        self.mirrors.insert(mirror.to_string(), Arc::new(known));
    }

    /// `nodes` of `mirror` without those from before this device was away, but for those its base
    /// has: the platform took the group's since ([`Engine::came_back`]).
    fn without_before_away(&self, mirror: &str, nodes: &[LocalNode]) -> Vec<LocalNode> {
        let base: BTreeSet<&str> = self
            .mirror_base(mirror)
            .unwrap_or_default()
            .iter()
            .map(|n| n.id.as_str())
            .collect();
        nodes
            .iter()
            .filter(|n| base.contains(n.id.as_str()) || self.before_away.get(&n.id).is_none())
            .cloned()
            .collect()
    }

    /// The platform's tree of `kinds` within `scope` is the group's copy now: what it had from
    /// before this device was away is no more, but for what it couldn't remove (`nodes` has it,
    /// the records don't), which still never goes up. Returns whether that changed anything.
    fn took_the_groups(
        &mut self,
        nodes: &[LocalNode],
        kinds: &[Kind],
        scope: Option<Scope>,
    ) -> bool {
        if self.before_away.is_empty() {
            return false;
        }
        let here: BTreeSet<&str> = nodes.iter().map(|n| n.id.as_str()).collect();
        let done: BTreeSet<String> = self
            .before_away
            .records()
            .filter(|r| kinds.contains(&r.kind) && scope.is_none_or(|s| s.covers(r)))
            .filter(|r| !here.contains(r.id.as_str()) || self.records.get(&r.id).is_some())
            .map(|r| r.id.clone())
            .collect();
        self.before_away.drop_records(&done) > 0
    }

    /// Brings the saved bases up to date with the reports. A platform writes a model to disk a
    /// while after it changed; killed before that, it starts again with the older one, and
    /// against a newer base what is missing or old in it would look removed or edited here, and
    /// go up. So the saved state has a base only once its model is surely on disk: each call
    /// saves the bases as they were at the call before, and the shell calls again, longer after
    /// than any model takes to be written, while [`Settled::again`] says so. `written`: every
    /// model is, or is about to be (the browser quits), so the bases are saved as they are. An
    /// older base is safe: what was reported since is in the records.
    pub fn settle_bases(&mut self, written: bool) -> Settled {
        if written {
            self.settling = self.mirrors.clone();
        }
        let save = self.settled != self.settling;
        if save {
            self.settled = self.settling.clone();
            let settled = &self.settled;
            self.sent.retain(|name, _| !settled.contains_key(name));
        }
        let again = self.settling != self.mirrors;
        if again {
            self.settling = self.mirrors.clone();
        }
        Settled { save, again }
    }

    /// Drops the base of `mirror`, from the saved state too: its model isn't the one the base is
    /// of (the file it is in was lost or reset), so it meets the group again, deleting nothing.
    /// Returns whether there was one, to save.
    pub fn forget_base(&mut self, mirror: &str) -> bool {
        let mut had = false;
        for bases in self.every_base() {
            had |= bases.remove(mirror).is_some();
        }
        had
    }

    /// [`Engine::forget_base`] for every mirror: the platform's settings file was lost or reset,
    /// which has the ids every mirror goes by.
    pub fn forget_bases(&mut self) -> bool {
        let had = !self.mirrors.is_empty() || !self.settled.is_empty() || !self.sent.is_empty();
        for bases in self.every_base() {
            bases.clear();
        }
        had
    }

    /// The bases as they are, about to be saved and saved, and what [`Engine::sent`] has.
    fn every_base(&mut self) -> [&mut Bases; 4] {
        [
            &mut self.mirrors,
            &mut self.settling,
            &mut self.settled,
            &mut self.sent,
        ]
    }

    /// Whether record `id`, or `node` of a platform's tree, names one of the profiles `gone`, or
    /// a space of one ([`profiles::frozen`]).
    fn names_one_of(&self, gone: &BTreeSet<String>, id: &str, node: Option<&LocalNode>) -> bool {
        !gone.is_empty()
            && (self.records.get(id).is_some_and(|r| {
                profiles::frozen(&self.records, gone, id, |f| r.value(f).cloned())
            }) || node.is_some_and(|n| {
                profiles::frozen(&self.records, gone, id, |f| n.fields.get(f).cloned())
            }))
    }

    /// `edits` without those to what names a deleted profile (docs/design.md §8.3, Profiles):
    /// while its record is deleted, nothing of it changes, here or from here.
    fn unfrozen(&self, edits: Vec<mirror::Edit>, nodes: &[LocalNode]) -> Vec<mirror::Edit> {
        let gone: BTreeSet<String> = profiles::deleted(&self.records).into_iter().collect();
        if gone.is_empty() {
            return edits;
        }
        let by_id: BTreeMap<&str, &LocalNode> = nodes.iter().map(|n| (n.id.as_str(), n)).collect();
        edits
            .into_iter()
            .filter(|e| {
                let id = mirror::edit_id(e);
                !self.names_one_of(&gone, id, by_id.get(id).copied())
            })
            .collect()
    }

    /// The deleted profiles this device hasn't confirmed yet: it confirms each once it no
    /// longer has it ([`Engine::confirm_profile_gone`]), or keeps it under a new id
    /// ([`Engine::renew_profile`]).
    pub fn unconfirmed_profiles(&self) -> Vec<String> {
        profiles::deleted(&self.records)
            .into_iter()
            .filter(|id| {
                !self
                    .records
                    .get(id)
                    .is_some_and(|r| profiles::confirmed(r, self.device()))
            })
            .collect()
    }

    /// Confirms on deleted profile `id`'s record that this device no longer has it. False for a
    /// profile that isn't deleted, or one confirmed already.
    pub fn confirm_profile_gone(&mut self, id: &str, now: u64) -> bool {
        let Some(deleted) = self
            .records
            .get(id)
            .filter(|r| r.kind == Kind::Profile)
            .and_then(Record::delete_stamp)
            .cloned()
        else {
            return false;
        };
        if self
            .records
            .get(id)
            .is_some_and(|r| profiles::confirmed(r, self.device()))
        {
            return false;
        }
        // With the delete, so a device that never had the record gets a tombstone, not a
        // profile with no name.
        self.pending.delete(id, Kind::Profile, deleted);
        // And with the others' confirmations: a device that dropped the profile already reads of
        // it again only from here, and asks for none that this device knows of.
        let confirmations: Vec<(String, super::records::Field)> = self
            .records
            .get(id)
            .into_iter()
            .flat_map(|r| &r.fields)
            .filter(|(field, _)| field.starts_with(profiles::DONE))
            .map(|(field, f)| (field.clone(), f.clone()))
            .collect();
        for (field, f) in confirmations {
            self.pending
                .set(id, Kind::Profile, &field, f.value, f.stamp);
        }
        let field = format!("{}{}", profiles::DONE, self.device());
        self.write(id, Kind::Profile, &field, json!(true), now)
    }

    /// The id each of this device's profiles (`local`) has from now on, once this device has read
    /// the group: the one [`profiles::adopted_ids`] says, but for one whose record was deleted.
    /// That one is
    ///
    /// - deleted here too ([`Engine::unconfirmed_profiles`]), with its own id, if the group's
    ///   profile was this device's when it was deleted;
    /// - kept under a new id ([`Engine::renew_profile`]) if not: this device had left the group
    ///   and joins it again with the profile;
    /// - under the new id it was already kept under, if this browser ended before that was saved
    ///   with the profile.
    ///
    /// Returns whether the records changed, too.
    pub fn meet_profiles(
        &mut self,
        crypto: &dyn Crypto,
        local: &[profiles::Profile],
        now: u64,
    ) -> (Vec<String>, bool) {
        let mut local = local.to_vec();
        let mut changed = false;
        for i in 0..local.len() {
            let id = local[i].id.clone();
            let record = self.records.get(&id);
            if record.is_some_and(|r| !r.is_deleted()) {
                continue;
            }
            let confirmed = record.map(|r| profiles::confirmed(r, self.device()));
            let new = self.renewed_id(crypto, &id);
            if local.iter().any(|p| p.id == new) {
                continue;
            }
            if confirmed != Some(false) && self.records.get(&new).is_some() {
                local[i].id = new;
            } else if confirmed == Some(true) || (confirmed.is_some() && !self.had_profile(&id)) {
                changed |= self.renew_profile(crypto, &id, now).is_some();
                local[i].id = new;
            }
        }
        let synced = profiles::from_nodes(&mirror::target(&self.records, &[Kind::Profile], None));
        let had = self
            .records
            .records()
            .filter(|r| r.kind == Kind::Profile)
            .map(|r| r.id.clone())
            .collect();
        (profiles::adopted_ids(&local, &synced, &had), changed)
    }

    /// Whether profile `id` synced here since this device joined the group.
    fn had_profile(&self, id: &str) -> bool {
        self.before_away.get(id).is_some()
            || self
                .mirrors
                .values()
                .chain(self.sent.values())
                .flat_map(|base| base.iter())
                .any(|n| n.kind == Kind::Profile && n.id == id)
    }

    /// The id deleted profile `old` is kept under: derived from it, and on from there while that
    /// one was deleted since.
    fn renewed_id(&self, crypto: &dyn Crypto, old: &str) -> String {
        let mut new = super::ids::derived(crypto, old);
        while self.records.get(&new).is_some_and(Record::is_deleted) {
            new = super::ids::derived(crypto, &new);
        }
        new
    }

    /// Keeps deleted profile `old`, which this device can't delete, under a new id derived from
    /// it (`ids::derived`, the same on every device that keeps it), in one step: the new
    /// profile's record whole, with the old one's name; every bookmark, folder and space of the
    /// old one moved to it, whole; and this device's confirmation of the old one. Returns the new
    /// id, for the shell to give the profile; `None` for a profile that isn't deleted.
    pub fn renew_profile(&mut self, crypto: &dyn Crypto, old: &str, now: u64) -> Option<String> {
        let record = self
            .records
            .get(old)
            .filter(|r| r.kind == Kind::Profile && r.is_deleted())?;
        let name = record.value("name").cloned().unwrap_or(json!(""));
        let new = self.renewed_id(crypto, old);
        self.write(&new, Kind::Profile, "name", name, now);
        let moving: Vec<Record> = self
            .records
            .live()
            .filter(|r| {
                matches!(r.kind, Kind::Bookmark | Kind::BookmarkFolder | Kind::Space)
                    && r.text(profiles::PROFILE) == Some(old)
            })
            .cloned()
            .collect();
        for r in moving {
            for (field, f) in &r.fields {
                let value = if field == profiles::PROFILE {
                    json!(new)
                } else {
                    f.value.clone()
                };
                if field != super::records::REVIVED {
                    self.write(&r.id, r.kind.clone(), field, value, now);
                }
            }
        }
        // Each base that had the old profile has the new one in its place: the profile itself
        // was renamed here, not made and deleted.
        for base in self.every_base().into_iter().flat_map(|b| b.values_mut()) {
            for node in Arc::make_mut(base) {
                if node.id == old {
                    node.id = new.clone();
                }
                if node.fields.get(profiles::PROFILE).and_then(Value::as_str) == Some(old) {
                    node.fields.insert(profiles::PROFILE.into(), json!(new));
                }
            }
        }
        self.confirm_profile_gone(old, now);
        Some(new)
    }

    /// What every device does at the end of a check that read everything the route has, at
    /// wall-clock `now`: turns the older tab kinds into tab records once the group knows them
    /// ([`Engine::convert_tabs`]) and drops what sync no longer keeps ([`Engine::prune`]). Nothing
    /// while a file waits to be read again: it may have a device this one doesn't know of yet.
    /// Returns whether anything changed.
    pub fn after_merge(&mut self, now: u64) -> bool {
        if !self.has_read_all() {
            return false;
        }
        let closed = self.close_reopened_tabs(now);
        let converted = self.convert_tabs(now);
        self.prune(now) > 0 || converted || closed
    }

    /// Closes the today tabs of the older kind that another device closed and one then brought
    /// back: a tab opened again is always a new one, with an id of its own, so that was a device
    /// of an older version reporting its tabs before it had applied the close. Returns whether it
    /// closed any.
    fn close_reopened_tabs(&mut self, now: u64) -> bool {
        let reopened: Vec<String> = self
            .records
            .live()
            .filter(|r| r.kind == Kind::TodayTab)
            .filter(|r| {
                let back = r.fields.get(super::records::REVIVED);
                let by = |stamp: Option<&Stamp>| stamp.map(|s| s.device.clone());
                r.deleted.is_some() && by(back.map(|f| &f.stamp)) != by(r.deleted.as_ref())
            })
            .map(|r| r.id.clone())
            .collect();
        let mut closed = false;
        for id in reopened {
            closed |= self.delete(&id, Kind::TodayTab, now);
        }
        closed
    }

    /// Whether the last check left nothing of the route unread: no file to read again
    /// ([`Engine::start_reading`]), and no group still read beside this device's own records
    /// ([`Engine::came_back`]).
    pub fn has_read_all(&self) -> bool {
        self.away.is_none() && self.read_to_the_end()
    }

    /// Whether this check read the route to its end. A file to read again doesn't count once one
    /// before it was given up on in this check: a device that keeps writing files this one can't
    /// open would hold it up for good. One whose key is still to come does, whatever came before.
    fn read_to_the_end(&self) -> bool {
        let only_unreadable = self.keys.lacking().is_none();
        !self.read_unreadable && (self.held_at.is_none() || (self.gave_up && only_unreadable))
    }

    /// Whether files wait to be read again at the next check, so that most of what the route
    /// lists then is known here already.
    pub fn reads_again(&self) -> bool {
        !self.retrying.is_empty() || self.keys.lacking().is_some()
    }

    /// The store's own time, as an answer of it in this check says.
    pub fn store_says(&mut self, time: u64) {
        self.store_time = self.store_time.max(Some(time));
    }

    /// The time to go by for how old something is, at wall-clock `now`: the store's when that is
    /// earlier. This device's clock may run ahead, and it would drop what the others still keep,
    /// or take itself for one that was away.
    pub fn age_from(&self, now: u64) -> u64 {
        self.store_time.map_or(now, |t| t.min(now))
    }

    /// Drops what sync no longer keeps (docs/design.md §8.4, Tombstones), the same on every
    /// device: tombstones older than a year (`RecordSet::prune`), and a deleted profile every
    /// device of the group has confirmed, with every record that names it or one of its spaces,
    /// once this device's own delete or confirmation of it went up. Returns how many records it
    /// dropped.
    pub fn prune(&mut self, now: u64) -> usize {
        let devices: Vec<String> = self
            .records
            .live()
            .filter(|r| r.kind == Kind::Device && !self.has_left(r))
            .map(|r| r.id.clone())
            .collect();
        let drop = profiles::droppable(&self.records, &devices, |id| self.went_up(id));
        let dropped = self.drop_with_bases(&drop);
        dropped + self.records.prune(self.age_from(now))
    }

    /// Whether nothing of record `id` waits to go up.
    fn went_up(&self, id: &str) -> bool {
        self.pending.get(id).is_none()
            && self
                .outgoing
                .as_ref()
                .is_none_or(|o| o.taken.get(id).is_none())
    }

    /// Drops records `ids` (a deleted profile's) and what the mirrors' bases have of them.
    fn drop_with_bases(&mut self, ids: &BTreeSet<String>) -> usize {
        if ids.is_empty() {
            return 0;
        }
        self.pending.drop_records(ids);
        for bases in self.every_base() {
            bases.retain(|name, _| !mirror_scope_id(name).is_some_and(|id| ids.contains(&id)));
            for base in bases.values_mut() {
                if base.iter().any(|n| ids.contains(&n.id)) {
                    Arc::make_mut(base).retain(|n| !ids.contains(&n.id));
                }
            }
        }
        self.records.drop_records(ids)
    }

    /// Whether the engine has a base for `mirror`: it reported its tree since sync was turned on
    /// or this device joined. Without one, the platform meets the group ([`Engine::mirror_local`]
    /// adds and deletes nothing).
    #[cfg(test)]
    fn has_mirror_base(&self, mirror: &str) -> bool {
        self.mirrors.contains_key(mirror)
    }

    /// The base of `mirror`: its last report.
    pub fn mirror_base(&self, mirror: &str) -> Option<&[LocalNode]> {
        self.mirrors.get(mirror).map(|base| base.as_slice())
    }

    /// A local re-creation of a deleted record, at wall-clock `now` (`RecordSet::revive`).
    /// Returns whether it changed anything: false for a record that isn't deleted. Its fields
    /// go up whole after it ([`Engine::apply`]), so a device that dropped them gets them back.
    pub fn revive(&mut self, id: &str, kind: Kind, now: u64) -> bool {
        if !self.records.get(id).is_some_and(Record::is_deleted) {
            return false;
        }
        let stamp = self.stamp_after(id, None, now);
        let wins = self.records.revive(id, kind.clone(), stamp.clone());
        if wins {
            let revived = super::records::REVIVED;
            self.pending.set(id, kind, revived, json!(true), stamp);
        }
        wins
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
            (DEVICE_READS, json!(self.reads())),
            (DEVICE_TABS, json!(true)),
        ] {
            self.edit(&id, Kind::Device, field, value, now);
        }
        self.count_member(&id, now);
    }

    /// Says in this device's record that it knows tab records, for a device that joined before
    /// its record said so, as long as it is still in the group.
    fn say_this_device_knows_tabs(&mut self, now: u64) {
        let id = self.device().to_string();
        let in_group = self
            .records
            .get(&id)
            .is_some_and(|r| r.kind == Kind::Device && !r.is_deleted() && !self.has_left(r));
        if in_group {
            self.edit(&id, Kind::Device, DEVICE_TABS, json!(true), now);
        }
    }

    /// Whether the group keeps its tabs as tab records, and the older kinds are no longer read:
    /// once it has one, for good (a device let in since says that it knows them only in its own
    /// first upload); before that, when every device (not left) says so and there is nothing left
    /// to turn into tab records ([`Engine::convert_tabs`]).
    pub fn group_knows_tabs(&self) -> bool {
        self.has_tab_records()
            || (self.every_device_knows_tabs()
                && !self
                    .records
                    .live()
                    .any(|r| super::tabs::OLD_KINDS.iter().any(|(k, _, _)| *k == r.kind)))
    }

    fn has_tab_records(&self) -> bool {
        self.records
            .records()
            .any(|r| matches!(r.kind, Kind::Tab | Kind::TabGroup))
    }

    /// Whether every device of the group (not left) says it knows tab records.
    fn every_device_knows_tabs(&self) -> bool {
        let mut devices = self
            .records
            .live()
            .filter(|r| r.kind == Kind::Device && !self.has_left(r))
            .peekable();
        devices.peek().is_some() && devices.all(|r| r.value(DEVICE_TABS) == Some(&json!(true)))
    }

    /// Once the whole group knows tab records, turns every live
    /// record of the older tab kinds into a tab or tab group record under the same id, whole and
    /// with `pinned` set, and each base of the older tabs' mirrors into the new mirrors' base, so
    /// the shells go on from where they were (docs/design.md §8.3, Tabs). Returns whether it
    /// changed anything. The same on every device. Each field keeps its stamp, so an edit not
    /// merged here yet wins as it would have; `pinned` takes the record's oldest stamp, so a pin
    /// made since, on a device that converted earlier, wins whatever else changed. A device
    /// of an older version let in later reads only the older kinds, so its tabs stay in them, or
    /// they would close there, until it is updated and says it knows tab records.
    pub fn convert_tabs(&mut self, now: u64) -> bool {
        self.say_this_device_knows_tabs(now);
        let all_know = self.every_device_knows_tabs();
        if !all_know && !self.has_tab_records() {
            return false;
        }
        let old: Vec<Record> = self
            .records
            .live()
            .filter(|r| all_know && super::tabs::OLD_KINDS.iter().any(|(k, _, _)| *k == r.kind))
            .cloned()
            .collect();
        for r in &old {
            let (_, kind, pinned) = super::tabs::OLD_KINDS
                .iter()
                .find(|(k, _, _)| *k == r.kind)
                .expect("old kinds");
            let fields = r
                .fields
                .iter()
                .filter(|(field, _)| *field != super::records::REVIVED);
            let oldest = fields.clone().map(|(_, f)| &f.stamp).min().cloned();
            let fields =
                fields.map(|(field, f)| (field.as_str(), f.value.clone(), f.stamp.clone()));
            let pinned = oldest.map(|stamp| (super::tabs::PINNED, json!(pinned), stamp));
            for (field, value, stamp) in fields.chain(pinned) {
                self.pending
                    .set(&r.id, kind.clone(), field, value.clone(), stamp.clone());
                self.records.set(&r.id, kind.clone(), field, value, stamp);
            }
        }
        let mut converted = !old.is_empty();
        for bases in [&mut self.mirrors, &mut self.sent] {
            converted |= convert_tabs_bases(bases);
        }
        converted
    }

    /// Puts right what this device's record says, as long as it is in the group: which file
    /// versions it reads (one that joined before its record had `reads` says so once), its public
    /// key, and that it hasn't left. Any other device can write over those.
    fn keep_own_record(&mut self, now: u64) {
        let public_key = json!(b64(&self.device_key.public));
        let id = self.device().to_string();
        let in_group = self
            .records
            .get(&id)
            .is_some_and(|r| r.kind == Kind::Device && !r.is_deleted() && !self.has_left(r));
        if in_group {
            self.edit(&id, Kind::Device, DEVICE_READS, json!(self.reads()), now);
            self.edit(&id, Kind::Device, DEVICE_PUBLIC_KEY, public_key, now);
            self.edit(&id, Kind::Device, DEVICE_LEFT, json!(false), now);
        }
        // So is the token of the phrase made here.
        let made_here = self.phrase.as_ref().map(|p| b64(&p.public));
        let made_here = made_here.filter(|key| self.recovery_public_key() == Some(key));
        let token = made_here.and_then(|key| Some((self.phrase_tokens.get(&key)?.clone(), key)));
        if let Some((token, key)) = token {
            let fields = [
                (RECOVERY_PUBLIC_KEY, json!(key)),
                (RECOVERY_TOKEN_HASH, json!(token)),
            ];
            self.edit_together(RECOVERY_RECORD, Kind::Recovery, &fields, now);
        }
    }

    /// Whether every device of the group reads compressed files: only then does this one write
    /// them. A device whose record doesn't say (one from before them, or one just admitted
    /// whose own record hasn't come yet) reads only plain ones.
    /// The time that a wait starts at and is measured by, at wall-clock `now`: the store's where it
    /// said one, so that neither a clock set right meanwhile nor one that is behind changes how long
    /// the wait is.
    fn time_now(&self, now: u64) -> u64 {
        self.store_time.unwrap_or(now)
    }

    fn group_reads_compressed(&self) -> bool {
        self.group_reads(COMPRESSED_FILE_VERSION)
    }

    #[cfg(not(test))]
    fn reads(&self) -> u8 {
        READS_FILE_VERSION
    }

    #[cfg(test)]
    fn reads(&self) -> u8 {
        self.reads
    }

    /// Whether every device of the group says it reads `version` ([`READS_FILE_VERSION`]). What a
    /// record says with the last stamp there is, no device says of itself: it doesn't hold the
    /// group on an older version for good.
    fn group_reads(&self, version: u8) -> bool {
        let mut devices = self.records.live();
        let in_group = |r: &&Record| r.kind == Kind::Device && !self.has_left(r);
        self.reads() >= version
            && devices.by_ref().filter(in_group).all(|r| {
                self.has_last_stamp(r, DEVICE_READS)
                    || r.value(DEVICE_READS)
                        .and_then(Value::as_u64)
                        .is_some_and(|v| v >= u64::from(version))
            })
    }

    /// Whether the device whose `hello` this is can sync with the group: once its key files are of
    /// version 5, one that doesn't read those would never get another key.
    pub(super) fn can_let_in(&self, hello: &Hello) -> bool {
        let reads = hello.reads.unwrap_or(0);
        !self.keys.current().firm || reads >= keys::KEY_FILE_VERSION
    }

    /// Whether the group goes over to key files of version 5 with a new epoch: every device reads
    /// them, and none would be shut out for its key not being sure. Not before this device's own
    /// record is there: the key wouldn't go to it.
    fn goes_over(&self) -> bool {
        let sure = |id: &str| !self.records.get(id).is_some_and(|r| self.is_unsure(r));
        let devices = self.remaining_devices();
        !self.keys.current().firm
            && self.group_reads(keys::KEY_FILE_VERSION)
            && devices.iter().any(|(id, _)| id == self.device())
            && devices.iter().all(|(id, _)| sure(id))
    }

    /// Lets in the device whose `hello` this device approved: writes its device record from the
    /// hello (name, platform, public key, its store token's hash, what it reads) and counts it
    /// among the current epoch's devices, so a new epoch started before its own record arrives is
    /// sealed to it, and removing it starts a new epoch and takes its token off the store.
    pub fn admit(&mut self, crypto: &dyn Crypto, hello: &Hello, now: u64) {
        self.admitted(Admitted::new(crypto, hello), now);
    }

    fn admitted(&mut self, new: Admitted, now: u64) {
        let reads = new.reads.map(|reads| (DEVICE_READS, json!(reads)));
        let fields = [
            (DEVICE_NAME, json!(new.name)),
            (DEVICE_PLATFORM, json!(new.platform)),
            (DEVICE_PUBLIC_KEY, json!(b64(&new.public_key))),
            (DEVICE_TOKEN_HASH, json!(new.token_hash)),
            (DEVICE_LEFT, json!(false)),
            (DEVICE_LET_IN_BY, json!(self.device())),
        ];
        for (field, value) in fields.into_iter().chain(reads) {
            self.edit(&new.device, Kind::Device, field, value, now);
        }
        self.count_member(&new.device, now);
        self.note_device(&new.device);
        self.letting_in = None;
        self.vouched.insert(new.device.clone());
        self.made_here.devices.insert(new.device.clone());
        self.tell_devices(std::slice::from_ref(&new.device));
    }

    /// The welcome for the device that said `hello` is about to go out: once it reads that, it is
    /// in the group. The state is to be saved first: a device that quits before it hears of that
    /// lets the new one in when it is back, as if the answer said so. One that never read it is
    /// then in the list, and never syncs.
    pub(super) fn welcoming(&mut self, crypto: &dyn Crypto, hello: &Hello) {
        self.letting_in = Some(Admitted::new(crypto, hello));
    }

    /// The welcome came to nothing: the new device's token is taken off again.
    pub(super) fn welcomed_nobody(&mut self) {
        self.letting_in = None;
    }

    /// Nobody waits any more to hear whether the new device read its welcome: it may have.
    pub(super) fn stop_letting_in(&mut self, now: u64) {
        if let Some(new) = self.letting_in.take() {
            self.may_be_in(new, now);
        }
    }

    /// Counts a device in that has had its welcome sent. It may have written its record, and left
    /// or been removed, since: what that says of it stays.
    fn may_be_in(&mut self, mut new: Admitted, now: u64) {
        if let Some(r) = self.records.get(&new.device) {
            if r.kind != Kind::Device || r.is_deleted() || self.has_left(r) {
                return;
            }
            let said = |field: &str, ours: String| r.text(field).map_or(ours, str::to_string);
            new.name = said(DEVICE_NAME, new.name);
            new.platform = said(DEVICE_PLATFORM, new.platform);
            let reads = r.value(DEVICE_READS).and_then(Value::as_u64);
            new.reads = reads.and_then(|v| u8::try_from(v).ok()).or(new.reads);
        }
        self.admitted(new, now);
    }

    /// Whether a welcome went out, and it isn't known yet that the new device read it.
    pub fn is_letting_in(&self) -> bool {
        self.letting_in.is_some()
    }

    /// Notes the public key and the store token's hash of the device whose record is `id`, each
    /// when its record gives a usable one for the first time that no other device had before: a
    /// device could keep its own in the group past its removal, in the record of a made-up one.
    fn note_device(&mut self, id: &str) {
        let own = b64(&self.device_key.public);
        let device = self.records.get(id).filter(|r| r.kind == Kind::Device);
        let Some(r) = device.filter(|r| r.id != self.device()) else {
            return;
        };
        for (field, first) in [
            (DEVICE_PUBLIC_KEY, &mut self.device_keys),
            (DEVICE_TOKEN_HASH, &mut self.device_tokens),
        ] {
            let said = r.text(field).filter(|text| key_from(text).is_some());
            let differs = said.is_some() && first.get(id).is_some_and(|have| said != Some(have));
            if differs && field == DEVICE_PUBLIC_KEY && !self.vouched.contains(id) {
                self.unsure.insert(id.to_string());
            }
            let anothers = |said: &str| said == own || first.values().any(|v| v == said);
            if let Some(said) = said.filter(|said| !first.contains_key(id) && !anothers(said)) {
                first.insert(id.to_string(), said.to_string());
            }
        }
    }

    /// What this device knows of the group's devices, itself among them, for the welcome of one it
    /// lets in: at most `max`, those whose record another device wrote over first, then those
    /// that synced last.
    pub(super) fn known_devices(&self, max: usize, now: u64) -> Vec<KnownDevice> {
        let mut out: Vec<(bool, KnownDevice)> = Vec::new();
        for r in self.by_last_synced(now) {
            let Some(public_key) = self.public_key_of(r) else {
                continue;
            };
            let token_hash = self.token_hash_of(r).and_then(key_from);
            let said = |field| r.text(field).and_then(key_from);
            let as_said = said(DEVICE_PUBLIC_KEY) == Some(public_key)
                && said(DEVICE_TOKEN_HASH) == token_hash;
            let id = r.id.clone();
            out.push((
                as_said,
                KnownDevice {
                    id,
                    public_key,
                    token_hash,
                },
            ));
        }
        out.sort_by_key(|(as_said, _)| *as_said);
        out.into_iter().map(|(_, known)| known).take(max).collect()
    }

    /// Goes by what the device that let this one in knows of the group's devices
    /// ([`Engine::known_devices`]), whatever their records say.
    pub(super) fn take_known_devices(&mut self, devices: &[KnownDevice]) {
        // Never of this one: it knows its own.
        let own = self.device().to_string();
        for known in devices.iter().filter(|known| known.id != own) {
            let key = b64(&known.public_key);
            self.device_keys.insert(known.id.clone(), key);
            if let Some(hash) = &known.token_hash {
                self.device_tokens.insert(known.id.clone(), b64(hash));
            }
            self.vouched.insert(known.id.clone());
            self.unsure.remove(&known.id);
        }
    }

    /// Whether another device may have made up the public key that this one has for the device
    /// whose record is `r`: its record gave two, or gives one with the last stamp there is, which
    /// the device itself can't write over. First read isn't first written: a device that was away
    /// may read a snapshot written since. No epoch's key goes to it from here; the device that let
    /// it in, which knows, gives it that ([`Engine::give_again`]). It is sure once the group's
    /// current key went to it from a device that is still in the group.
    fn is_unsure(&self, r: &Record) -> bool {
        r.id != self.device()
            && !self.vouched.contains(&r.id)
            && !self.has_current_key(r)
            && (self.unsure.contains(&r.id) || self.has_last_stamp(r, DEVICE_PUBLIC_KEY))
    }

    /// Whether `field` of `r` has the last stamp there is: no device gives one, and none can write
    /// over it.
    fn has_last_stamp(&self, r: &Record, field: &str) -> bool {
        let last = |f: &super::records::Field| f.stamp.next(self.device()) <= f.stamp;
        r.fields.get(field).is_some_and(last)
    }

    /// Whether another device may have made up the token hash that this one has for the device
    /// whose record is `r`. Its record gives another by now: either may be the device's own, which
    /// it puts back ([`Engine::keep_token_hash`]).
    fn has_two_tokens(&self, r: &Record) -> bool {
        r.id != self.device()
            && !self.vouched.contains(&r.id)
            && self.token_hash_of(r).is_some()
            && r.text(DEVICE_TOKEN_HASH) != self.token_hash_of(r)
            && !self.has_last_stamp(r, DEVICE_TOKEN_HASH)
    }

    /// Whether what this device has for the token hash of the device whose record is `r` is surely
    /// made up, so that it doesn't know that one's own.
    fn lacks_its_token(&self, r: &Record) -> bool {
        r.id != self.device()
            && !self.vouched.contains(&r.id)
            && r.text(DEVICE_TOKEN_HASH) == self.token_hash_of(r)
            && self.has_last_stamp(r, DEVICE_TOKEN_HASH)
    }

    /// Notes every device ([`Engine::note_device`]), the removed ones first: which of two had a key
    /// first can't be told here, and one that was removed may not get it back.
    fn note_devices(&mut self) {
        let devices = self.records.records().filter(|r| r.kind == Kind::Device);
        let mut ids: Vec<(bool, String)> =
            devices.map(|r| (!r.is_deleted(), r.id.clone())).collect();
        ids.sort();
        ids.iter().for_each(|(_, id)| self.note_device(id));
    }

    /// The public key of the device whose record is `r`: the one its record gave first, whatever
    /// it says now ([`Engine::note_device`]). A device of the group could write a key of its own
    /// into another's record, to get the keys of the epochs after its removal, or an unknown one
    /// into its own, so that none would start.
    fn public_key_of(&self, r: &Record) -> Option<Key> {
        if r.id == self.device() {
            return Some(self.device_key.public);
        }
        key_from(self.device_keys.get(&r.id)?)
    }

    /// Whether the device whose record is `r` has the current key, and the first of the epochs in a
    /// row that went to it is from a device still in the group, or from the group's phrase, which a
    /// removal ends: whoever started a later one may only have gone by that.
    fn has_current_key(&self, r: &Record) -> bool {
        let first = |key| self.keys.first_sealed_by(&key);
        let writer = self.public_key_of(r).and_then(first);
        let in_group = |w: Key| {
            w == self.device_key.public || self.is_remaining(&w) || self.phrase_key() == Some(w)
        };
        writer.is_some_and(in_group)
    }

    /// Whether `key` is the public key of a device that hasn't left or been removed.
    fn is_remaining(&self, key: &Key) -> bool {
        self.remaining_devices().iter().any(|(_, k)| k == key)
    }

    /// The hash of the store token of the device whose record is `r`, in the same way: another
    /// device could write its own there, to keep it on the store when it is removed.
    fn token_hash_of<'a>(&'a self, r: &'a Record) -> Option<&'a str> {
        let known = self.device_tokens.get(&r.id).map(String::as_str);
        // This device's is known from its first check on.
        let own = r.id == self.device();
        known.or_else(|| r.text(DEVICE_TOKEN_HASH).filter(|_| own))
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
            .any(|r| r.kind == Kind::Device && r.id == id && !self.has_left(r));
        known && self.edit(id, Kind::Device, DEVICE_NAME, json!(name), now)
    }

    /// The group's devices, this one first, then by name.
    pub fn devices(&self, now: u64) -> Vec<DeviceInfo> {
        let mut out: Vec<DeviceInfo> = self
            .records
            .live()
            .filter(|r| r.kind == Kind::Device && !self.has_left(r))
            .map(|r| {
                let last_synced = self
                    .last_marker(&r.id, now)
                    .map(|(name, _, time, _)| self.written_by(name, time));
                DeviceInfo {
                    id: r.id.clone(),
                    name: r.text(DEVICE_NAME).unwrap_or_default().to_string(),
                    platform: r.text(DEVICE_PLATFORM).unwrap_or_default().to_string(),
                    this_device: r.id == self.device(),
                    last_synced,
                    inactive: last_synced.is_some_and(|t| t.saturating_add(INACTIVE_MILLIS) < now),
                    wrong_clock: self.clock_ahead(&r.id, now),
                    added: self.device_came(r, now),
                }
            })
            .collect();
        out.sort_by(|a, b| (!a.this_device, &a.name, &a.id).cmp(&(!b.this_device, &b.name, &b.id)));
        out
    }

    /// Whether `device`'s clock runs more than a day ahead, as its newest read marker says: the
    /// time it wrote in it against when this device first read it (this device's own, against
    /// `now`). Not by stamps: an edit to a field stamped by a clock running ahead takes a stamp
    /// just after it, whatever the editing device's clock.
    fn clock_ahead(&self, device: &str, now: u64) -> bool {
        self.last_marker(device, now)
            .is_some_and(|(name, _, time, _)| {
                let read = if device == self.device() {
                    now
                } else {
                    self.seen_at(name, now)
                };
                clock::is_ahead(&Stamp::new(time, 0, device), read)
            })
    }

    /// Removes another device (lost, stolen, sold): deletes its record, and this device starts a
    /// new epoch without it. The group's recovery phrase ends with it: any device can make one, and
    /// write its record under any device's name, so whoever has a stolen one could have made it
    /// there, to read the group with it after this. Answers the device's store token's hash, for
    /// the shell to take off the sync store (`Group::remove_token`); `None`, and nothing changes,
    /// when there is no such device, it was removed already (the phrase the group has since is a
    /// newer one), or it is this one. One that left by itself is removed all the same: it may have
    /// made the phrase before.
    ///
    /// A device can write anything as the hash into its own record, another device's among it:
    /// what isn't a hash, or is another's, isn't answered (an empty one is). Its real token goes
    /// when a device keeps only the group's ([`Engine::tokens_to_keep`]).
    pub fn remove(&mut self, device: &str, now: u64) -> Option<String> {
        if device == self.device() {
            return None;
        }
        let record = self
            .records
            .get(device)
            .filter(|r| r.kind == Kind::Device && !r.is_deleted())?;
        let token_hash = self.token_hash_of(record).unwrap_or_default().to_string();
        self.delete(device, Kind::Device, now);
        self.end_phrase();
        self.removal = Some(Removal::default());
        let gone = self.is_gone_token(&token_hash, now);
        Some(if gone { token_hash } else { String::new() })
    }

    /// [`Engine::remove`] for a device a notice is about: `None`, and nothing changes, also when it
    /// left by itself meanwhile, as the notice may be older than the phrase the group has.
    pub fn remove_told_of(&mut self, device: &str, now: u64) -> Option<String> {
        self.records.get(device).filter(|r| !self.has_left(r))?;
        self.remove(device, now)
    }

    // ------------------------------------------------------------------- what the user knows

    /// What the group has now, as a device whose user knows of all of it.
    fn all_there_is(&self) -> Told {
        Told {
            phrase: self.recovery_public_key().map(str::to_string),
            devices: self.other_devices(),
        }
    }

    fn other_devices(&self) -> BTreeSet<String> {
        let others = self.records.live().filter(|r| r.id != self.device());
        others
            .filter(|r| r.kind == Kind::Device && !self.has_left(r))
            .map(|r| r.id.clone())
            .collect()
    }

    /// After reading the group whole: the first time, everything there is known; later, a device
    /// that is gone is known no more, so one that comes back is news.
    fn settle_told(&mut self, now: u64) {
        if !self.has_read_all() {
            return;
        }
        let there = self.other_devices();
        self.made_here.devices.retain(|id| there.contains(id));
        if let Some(told) = &mut self.told {
            told.devices.retain(|id| there.contains(id));
        } else if !self.awaits_group(now) {
            self.told = Some(self.all_there_is());
        }
    }

    /// Whether this device was let in while the one that let it in is still uploading the group: it
    /// finds nobody there, or only others let in then. Not for longer than a day after the group
    /// knew of it: that device's record may have gone for good.
    fn awaits_group(&self, now: u64) -> bool {
        self.awaits_group_for(DAY, now)
    }

    /// [`Engine::awaits_group`], up to `at_most` after the group knew of this device.
    fn awaits_group_for(&self, at_most: u64, now: u64) -> bool {
        let long_known = self
            .known_since
            .is_some_and(|since| self.time_now(now) >= since.saturating_add(at_most));
        let mut devices = self.records.records().filter(|r| r.kind == Kind::Device);
        self.was_let_in()
            && (devices.all(|r| r.id == self.device())
                || (!long_known && self.admitter_records().next().is_none()))
    }

    /// The recovery phrase made and the devices let in elsewhere that this device's user hasn't
    /// been told of ([`Engine::tell_phrase`], [`Engine::tell_devices`]). Of a phrase, only one that
    /// counts here ([`Engine::has_recovery`]): another opens nothing newer. None once this device
    /// is out of the group or on its way.
    pub fn news(&self, now: u64) -> News {
        let Some(told) = self.told.as_ref().filter(|_| !self.leaving) else {
            return News::default();
        };
        if self.is_removed() {
            return News::default();
        }
        let phrase = self.phrase_info(now);
        let mut devices = self.devices(now);
        devices.retain(|d| !d.this_device && !told.devices.contains(&d.id));
        devices.sort_by_key(|d| d.added.at.unwrap_or(u64::MAX));
        News {
            phrase: phrase.filter(|p| told.phrase.as_ref() != Some(&p.key)),
            devices,
        }
    }

    /// The user knows of the phrase whose public key is `key`, base64url. Nothing changes if the
    /// group has another by now, whose own notice is due. Returns whether anything did.
    pub fn tell_phrase(&mut self, key: &str) -> bool {
        let is_it = self.recovery_public_key() == Some(key);
        let key = Some(key.to_string());
        match &mut self.told {
            Some(told) if is_it && told.phrase != key => {
                told.phrase = key;
                true
            }
            _ => false,
        }
    }

    /// The user knows of the devices with these ids. Returns whether anything changed.
    pub fn tell_devices(&mut self, ids: &[String]) -> bool {
        let there = self.other_devices();
        let Some(told) = &mut self.told else {
            return false;
        };
        let known = ids.iter().filter(|id| there.contains(*id)).cloned();
        let before = told.devices.len();
        told.devices.extend(known);
        told.devices.len() != before
    }

    /// The group's recovery phrase, if it has one ([`Engine::has_recovery`]), with where and when
    /// it was made: by the stamp of its key, which only the device that made it writes.
    pub fn phrase_info(&self, now: u64) -> Option<PhraseInfo> {
        let key = self.recovery_public_key().filter(|_| self.has_recovery())?;
        let stamp = &self
            .recovery_record()?
            .fields
            .get(RECOVERY_PUBLIC_KEY)?
            .stamp;
        let here = self.made_here.phrase.as_deref() == Some(key);
        Some(PhraseInfo {
            key: key.to_string(),
            came: self.came(&stamp.device, stamp, here, now),
        })
    }

    /// Who let in the device whose record is `r`, and when.
    fn device_came(&self, r: &Record, now: u64) -> Came {
        let Some(field) = r.fields.get(DEVICE_LET_IN_BY) else {
            return Came::default();
        };
        let Some(by) = field.value.as_str() else {
            return Came::default();
        };
        let here = self.made_here.devices.contains(&r.id);
        self.came(by, &field.stamp, here, now)
    }

    /// Something that the device `by`, or one restored from the phrase ([`LET_IN_BY_PHRASE`]), did
    /// at `stamp`, as its record says. Any device can say that it was this one: only what was made
    /// `here` is ([`Engine::made_here`]). Nor does a time that is still to come say when.
    fn came(&self, by: &str, stamp: &Stamp, here: bool, now: u64) -> Came {
        let device = |r: &Record| {
            Some(Maker::Device {
                name: clean_device_name(r.text(DEVICE_NAME)?)?,
                here: !r.is_deleted() && !self.has_left(r),
            })
        };
        let record = self.records.get(by).filter(|r| r.kind == Kind::Device);
        let maker = if by == LET_IN_BY_PHRASE {
            Maker::Phrase
        } else if by != self.device() {
            record.and_then(device).unwrap_or_default()
        } else if here {
            Maker::ThisDevice
        } else {
            Maker::Unknown
        };
        let at = Some(stamp.millis).filter(|at| *at <= now.saturating_add(clock::MAX_AHEAD_MILLIS));
        Came { by: maker, at }
    }

    /// This device was restored from the recovery phrase: its record says so, in place of a device
    /// that let it in.
    pub fn say_restored(&mut self, now: u64) {
        let id = self.device().to_string();
        let by = json!(LET_IN_BY_PHRASE);
        self.edit(&id, Kind::Device, DEVICE_LET_IN_BY, by, now);
    }

    /// Whether `hash`, which the record of a device or phrase that was just removed gave, is one
    /// to take off the store: any device can write anything there, a remaining device's among it.
    fn is_gone_token(&self, hash: &str, now: u64) -> bool {
        let kept = self.group_token_hashes(usize::MAX, now);
        key_from(hash).is_some() && !kept.iter().any(|k| k == hash)
    }

    /// The store token hashes of the group's devices (those not removed and not left) and of its
    /// recovery phrase, at most `max`: what `tokens/keep` names, and what a group made again lets
    /// in. The store refuses a list with one that isn't a hash, or with too many, so a device
    /// that wrote anything else into its record is left out, and so are, past `max`, the devices
    /// that synced longest ago.
    pub fn group_token_hashes(&self, max: usize, now: u64) -> Vec<String> {
        let recovery = self
            .recovery_token_hash()
            .filter(|_| self.phrase_key().is_some());
        let devices = self.by_last_synced(now);
        // Of a device that this one isn't sure of, or whose record gave two, the one it gives now
        // as well, unless another device had it: it would lose the group with its token.
        let said = |r: &Record| {
            let hash = r.text(DEVICE_TOKEN_HASH)?;
            let had = self.device_tokens.values().any(|known| known == hash);
            let in_doubt = self.is_unsure(r) || self.has_two_tokens(r);
            (in_doubt && !had).then(|| hash.to_string())
        };
        let hashes = devices.iter().flat_map(|r| {
            let known = self.token_hash_of(r).map(str::to_string);
            known.into_iter().chain(said(r))
        });
        let mut out: Vec<String> = Vec::new();
        for hash in recovery.into_iter().chain(hashes) {
            if key_from(&hash).is_some() && out.len() < max && !out.contains(&hash) {
                out.push(hash);
            }
        }
        out
    }

    /// The records of the group's devices (those not removed and not left): this one's first, then
    /// the one that synced last.
    fn by_last_synced(&self, now: u64) -> Vec<&Record> {
        let synced = |r: &Record| {
            let marker = self
                .last_marker(&r.id, now)
                .map_or(0, |(name, _, time, _)| self.written_by(name, time));
            // One just let in hasn't synced yet: its record says when it was.
            marker.max(r.newest_stamp().map_or(0, |s| s.millis))
        };
        let live = self.records.live();
        let devices = live.filter(|r| r.kind == Kind::Device && !self.has_left(r));
        let mut out: Vec<(&Record, u64)> = devices.map(|r| (r, synced(r))).collect();
        out.sort_by_key(|(r, synced)| (r.id != self.device(), std::cmp::Reverse(*synced)));
        out.into_iter().map(|(r, _)| r).collect()
    }

    /// The devices that were removed or left, by id.
    fn gone_devices(&self) -> BTreeSet<String> {
        let left = self.records.live().filter(|r| r.kind == Kind::Device);
        let left = left.filter(|r| self.has_left(r)).map(|r| r.id.clone());
        self.removed_devices().into_iter().chain(left).collect()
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
    /// device has read the group: when a device was removed or left since the store last kept only
    /// the group's, or a token the store kept then for being new may have grown old. A removed
    /// device may have let in tokens that no record names, or written another's hash into its
    /// record: those go only this way. One that left takes its own off, unless it only says that it
    /// did, to be gone from the list and stay on the store. Every device of the group asks this
    /// after reading, so a device removed by one that doesn't is shut out all the same.
    pub fn tokens_to_keep(&mut self, now: u64) -> Option<Vec<String>> {
        // Not before this device has read the whole group: its records may lack devices, or not say
        // yet that one was removed. For its own removal it doesn't wait: the removed device could
        // have started an epoch and told nobody, or named one that isn't there. The store keeps the
        // tokens let in lately.
        let knows = self.knows_the_group() || self.abandoned(now);
        // What this device just uploaded may have landed after files that it hasn't read, such as
        // the last ones of a device that left. A removed device's token doesn't wait for those.
        let removed = !self.removed_devices().is_subset(&self.swept);
        let whole = knows && !self.epoch_untold() && (removed || self.last_upload <= self.cursor);
        if !self.has_read_all() || !(whole || self.removal_open()) {
            return None;
        }
        // It would take the token off of a device that stays: the others know better.
        let devices = self.by_last_synced(now);
        if devices.into_iter().any(|r| self.lacks_its_token(r)) {
            return None;
        }
        let gone = self.gone_devices();
        // One may come back, and leave again.
        self.swept.retain(|id| gone.contains(id));
        let due = !gone.is_subset(&self.swept) || self.sweep_after.is_some_and(|t| now >= t);
        due.then(|| {
            self.sweeping = gone;
            self.group_token_hashes(KEEP_TOKENS_MAX, now)
        })
    }

    /// The store kept the tokens [`Engine::tokens_to_keep`] named, at wall-clock `now`:
    /// `again_after_ms`, when keeping them again later would take more off. Also on a store
    /// that can't (`None`): then only removing by hash shuts a device out.
    pub fn tokens_kept(&mut self, again_after_ms: Option<u64>, now: u64) {
        // Of a device whose record gave two tokens both are there: once more when it had the time
        // to put its own back.
        let first = !self.sweeping.is_subset(&self.swept);
        let doubt = first && self.records.live().any(|r| self.has_two_tokens(r));
        let again_after_ms = again_after_ms.into_iter().chain(doubt.then_some(DAY)).min();
        self.swept = std::mem::take(&mut self.sweeping);
        self.sweep_after = again_after_ms.map(|ms| now.saturating_add(ms));
    }

    /// Puts this device's store token hash back into its record when it isn't there (another
    /// device wrote over it), so that keeping the group's tokens keeps this device's.
    pub fn keep_token_hash(&mut self, token_hash: &str, now: u64) {
        let id = self.device().to_string();
        self.device_tokens
            .insert(id.clone(), token_hash.to_string());
        let wrong = self.records.get(&id).is_some_and(|r| {
            r.kind == Kind::Device
                && !r.is_deleted()
                && !self.has_left(r)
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
        self.leaving = true;
        let id = self.device().to_string();
        self.edit(&id, Kind::Device, DEVICE_LEFT, json!(true), now);
    }

    /// Whether sync is being turned off here ([`Engine::leave`]), since a restart too: the shell
    /// then goes on with that.
    pub fn is_leaving(&self) -> bool {
        self.leaving
    }

    /// Makes `recovery` the group's recovery key (a new phrase, or one replacing the old), and
    /// keeps it ([`Engine::keep_phrase`]): this device starts an epoch at once, which goes to it
    /// too, so the old phrase opens nothing newer. Answers the old phrase's token hash, for the
    /// shell to take off the sync store.
    pub fn set_recovery(
        &mut self,
        recovery: &DeviceKey,
        token_hash: &str,
        now: u64,
    ) -> Option<String> {
        let had = self.recovery_names_one();
        let old = self.recovery_token_hash();
        // A record an older version deleted to remove the phrase comes back.
        self.revive(RECOVERY_RECORD, Kind::Recovery, now);
        self.edit_together(
            RECOVERY_RECORD,
            Kind::Recovery,
            &[
                (RECOVERY_PUBLIC_KEY, json!(b64(&recovery.public))),
                (RECOVERY_TOKEN_HASH, json!(token_hash)),
            ],
            now,
        );
        self.phrase_tokens
            .insert(b64(&recovery.public), token_hash.to_string());
        self.keep_phrase(recovery);
        self.made_here.phrase = Some(b64(&recovery.public));
        self.tell_phrase(&b64(&recovery.public));
        self.phrase_made = Some(now);
        let old = old.filter(|old| old != token_hash);
        self.gone_phrase_token(had, old, now)
    }

    /// Removes the recovery phrase: this device starts a new epoch, which isn't sealed to it.
    /// Answers its token hash, for the shell to take off the sync store. The record stays, its
    /// fields `null`, so a phrase made later is the group's again.
    pub fn remove_recovery(&mut self, now: u64) -> Option<String> {
        if !self.recovery_names_one() {
            return None;
        }
        let old = self.recovery_token_hash();
        self.end_phrase();
        self.removal = Some(Removal::default());
        self.gone_phrase_token(true, old, now)
    }

    /// The token hash `old` that the record of a phrase replaced or removed here gave, if there
    /// was one (`had`) and it is one to take off the store. When it isn't, the phrase's token goes
    /// once this device keeps only the group's.
    fn gone_phrase_token(&mut self, had: bool, old: Option<String>, now: u64) -> Option<String> {
        let gone = old.filter(|old| self.is_gone_token(old, now));
        if had && gone.is_none() {
            self.sweep_after = Some(now);
        }
        gone
    }

    /// Ends the recovery phrase the group has, as far as this device has heard: its record's
    /// fields are `null` from just after that phrase, not from now, and before anything a device
    /// writes then. So one made on another device since, which this one hasn't heard of, stays, and
    /// that device starts an epoch that goes to it.
    fn end_phrase(&mut self) {
        self.phrase = None;
        let fields = [RECOVERY_PUBLIC_KEY, RECOVERY_TOKEN_HASH];
        let record = self.recovery_record();
        let stamps = fields
            .iter()
            .filter_map(|field| Some(&record?.fields.get(*field)?.stamp));
        let Some(end) = stamps.max().map(|stamp| stamp.next("")) else {
            return;
        };
        for field in fields {
            let (id, kind) = (RECOVERY_RECORD, Kind::Recovery);
            self.write_at(id, kind, field, Value::Null, end.clone());
        }
    }

    /// Keeps the key of the group's recovery phrase, `recovery`, which only the phrase gives: the
    /// one just made here, or the one [`Engine::phrase`] gave before a restart; none if it isn't
    /// the group's. It writes the key file of the epoch the phrase starts, and of every one this
    /// device starts until the phrase opens the group: the key file that restoring from the phrase
    /// trusts (`restore.rs`), since no other device could have written it.
    pub fn keep_phrase(&mut self, recovery: &DeviceKey) {
        let ours = self.recovery_key() == Some(recovery.public);
        self.phrase = ours.then(|| recovery.clone());
    }

    /// The key of the phrase made here, for the shell to keep with this device's other secrets for
    /// as long as this gives it.
    pub fn phrase(&self) -> Option<&DeviceKey> {
        self.phrase.as_ref()
    }

    /// Forgets the phrase's key once it isn't needed: the phrase was replaced or ended, or it opens
    /// the group for good. Then a copy of everything has been up under the current key for a while,
    /// so restoring from it brings the group back, and every active device writes under that key,
    /// so none starts an epoch any more that doesn't go to the phrase because it hadn't heard of
    /// it.
    ///
    /// Once a device is gone, the others keep only the group's tokens on the store: one that hasn't
    /// heard of the phrase, or that goes by an epoch which left it out, takes the phrase's off as
    /// soon as it is no longer new ([`TOKEN_NEW_MILLIS`]). So a phrase that still lacks the key by
    /// then ends, rather than look as if it brought the group back. While the current epoch's
    /// record is still to come, no device does that, and only the key file can say that the phrase
    /// lacks the key.
    fn forget_phrase(&mut self, now: u64) {
        let Some(phrase) = self.phrase.as_ref().map(|p| p.public) else {
            return;
        };
        if self.recovery_key() != Some(phrase) {
            self.phrase = None;
            return;
        }
        // Not by its record's stamp, which runs ahead when the phrase before it had one that did.
        // State saved before the engine kept this doesn't say; nor may a clock set back stretch it.
        let made = *self
            .phrase_made
            .insert(self.phrase_made.map_or(now, |at| at.min(now)));
        let is_new = now.saturating_sub(made) < TOKEN_NEW_MILLIS;
        let gone = !self.gone_devices().is_empty();
        let has_key = match self.epoch_untold() {
            true => self.phrase_listed(&phrase),
            false => self.phrase_got_key(&phrase),
        };
        if !is_new && !has_key && gone {
            self.end_phrase();
            return;
        }
        let epoch = self.current_keys().epoch;
        let copy_is_up = self
            .newest_snapshot()
            .is_some_and(|(name, _, time, in_use)| {
                in_use && now.saturating_sub(self.seen_at(name, time)) >= MARKER_MIN_MILLIS
            });
        let all_there = self.active_markers(now).iter().all(|(_, e)| *e == epoch);
        if copy_is_up && all_there && self.keys.opens_since_its_own(&phrase) {
            self.phrase = None;
        }
    }

    /// The key file of epoch `keys.epoch` for the whole group (`to`), under `before`, the key in
    /// use in the epoch before it: of version 5 if `firm`. It names its writer once every device
    /// reads that: the phrase made here, if it goes to it, so that restoring from the phrase trusts
    /// it.
    fn epoch_key_file(
        &self,
        crypto: &dyn Crypto,
        before: &EpochKeys,
        keys: &EpochKeys,
        to: &[Key],
        firm: bool,
    ) -> Vec<u8> {
        if !firm && !self.writes_v3() {
            // A device that reads only this version would never learn the epoch's key.
            return keys::legacy_key_file(crypto, before, keys, to);
        }
        let phrase = self.phrase.as_ref().filter(|p| to.contains(&p.public));
        let writer = phrase.unwrap_or(&self.device_key);
        if !firm && !self.group_reads(keys::KEY_FILE_V4) {
            return keys::key_file_v3(crypto, before, keys, writer, to);
        }
        // How far this device had read the route. Devices of the group that the key doesn't go to
        // from here weren't removed, as far as this one knows: it says no more than the current
        // key's file did.
        let live = self.remaining_devices();
        let read_to = if live.iter().any(|(_, key)| !to.contains(key)) {
            let current = self.keys.current();
            current.read_to.unwrap_or(0).min(self.cursor)
        } else {
            self.cursor
        };
        if firm {
            keys::key_file(crypto, before, keys, writer, to, read_to)
        } else {
            keys::key_file_v4(crypto, before, keys, writer, to, read_to)
        }
    }

    /// Whether an epoch's key file names its writer (version 3 or later): once every device reads
    /// those, and for good once one did, since the others refuse an older one from then on
    /// ([`Engine::received_keys`]).
    fn writes_v3(&self) -> bool {
        self.group_reads(keys::KEY_FILE_V3) || self.v3_at.is_some()
    }

    /// Notes an epoch's key file of version 3 or later at `at` on the route.
    fn goes_to_v3(&mut self, at: u64) {
        self.v3_at = Some(self.v3_at.map_or(at, |have| have.min(at)));
    }

    /// Who a new epoch's key goes to: its devices, and the recovery phrase if the group has one.
    fn epoch_recipients(&self) -> Vec<Key> {
        let devices = self.epoch_devices().into_iter().map(|(_, key)| key);
        devices.chain(self.phrase_key()).collect()
    }

    /// The devices a new epoch's key goes to: the remaining ones that the current key went to, as
    /// far as its key file and, once it came, the epoch's record say. Another one may have been
    /// removed by a device that stopped before it could tell. One that was let in as the current
    /// epoch began gets both keys from the device that let it in ([`Engine::give_again`]), and so
    /// does one whose public key isn't sure ([`Engine::is_unsure`]).
    fn epoch_devices(&self) -> Vec<(String, Key)> {
        let current = self.keys.current();
        let told = !self.epoch_untold();
        let has = |id: &str, key: &Key| {
            current.recipients.is_none() || current.went_to(key) || (told && self.is_member(id))
        };
        let sure = |id: &str| !self.records.get(id).is_some_and(|r| self.is_unsure(r));
        let mut devices = self.remaining_devices();
        devices.retain(|(id, key)| id == self.device() || (has(id, key) && sure(id)));
        devices
    }

    /// The public key of the group's recovery phrase. Every device can write the phrase's record,
    /// a removed one's last upload among them, so it takes more than that: the phrase was made
    /// here, or the current key went to it, and to no removed device. Its maker starts an epoch
    /// that goes to it ([`Engine::phrase_left_out`]); the others wait for that. No phrase has a
    /// device's key: that would keep giving a device that is gone the group's keys.
    pub(super) fn phrase_key(&self) -> Option<Key> {
        let phrase = self.recovery_key()?;
        if self.device_public_keys().contains(&phrase) {
            return None;
        }
        let made_here = self.phrase.as_ref().is_some_and(|p| p.public == phrase);
        let vouched = || {
            self.phrase_got_key(&phrase)
                && !self.removal_open()
                && !self.gone_has_key(Record::is_deleted)
        };
        (made_here || vouched()).then_some(phrase)
    }

    /// Whether the current key went to `phrase`: its epoch's record says so, which only a device
    /// that has the key can write, and so does its key file, if that says whom it went to. The key
    /// file alone is enough if no device it left out could send it again with more recipients: one
    /// of version 5 from a device of the group. Its record may never come, and the device that
    /// lost a race for the epoch writes its own phrase there, or none.
    fn phrase_got_key(&self, phrase: &Key) -> bool {
        let held = self.keys.current();
        let ours = |w: Key| w == self.device_key.public || w == *phrase || self.is_remaining(&w);
        let sure = held.firm && !held.doubted && held.writer.is_some_and(ours);
        self.phrase_listed(phrase)
            && (self.epoch_phrase() == Some(*phrase) || (sure && held.went_to(phrase)))
    }

    /// Whether the current key's file says that the key went to `phrase`, or doesn't say whom it
    /// went to.
    fn phrase_listed(&self, phrase: &Key) -> bool {
        let current = self.keys.current();
        current.recipients.is_none() || current.went_to(phrase)
    }

    /// The current epoch's record, once it came.
    fn epoch_record(&self) -> Option<&Record> {
        self.records
            .get(&epoch_record_id(self.current_keys().epoch))
    }

    /// Whether the current epoch's record is still to come from the device that started it, which
    /// writes it right after the key file.
    fn epoch_untold(&self) -> bool {
        let keys = self.current_keys();
        self.keys.current().cursor.is_some() && !self.is_told(keys.epoch, &keys.id)
    }

    /// Whether the device that started `epoch` with the key `id` told of it in the epoch's record.
    /// The record alone doesn't say so: a device writes there whom it lets in, and one that started
    /// the same epoch at once wrote its own. A device from before the field only wrote the phrase.
    fn is_told(&self, epoch: u32, id: &Key) -> bool {
        self.records.get(&epoch_record_id(epoch)).is_some_and(|r| {
            let mut began = r
                .fields
                .keys()
                .filter(|f| f.starts_with("began:"))
                .peekable();
            match began.peek() {
                Some(_) => r.value(&began_field(id)) == Some(&json!(true)),
                None => r.fields.contains_key(EPOCH_RECOVERY),
            }
        })
    }

    /// The recovery phrase the current epoch went to, as its record says.
    fn epoch_phrase(&self) -> Option<Key> {
        key_from(self.epoch_record()?.text(EPOCH_RECOVERY)?)
    }

    /// Whether a removal made here still waits for the epoch this device starts after it. One is
    /// due until then, whoever the current key's file and the epoch's record say has the key: the
    /// removed device may have written both, to keep the phrase it made in the group.
    pub(super) fn removal_open(&self) -> bool {
        self.removal
            .as_ref()
            .is_some_and(|removal| !removal.key.is_some_and(|key| self.keys.goes_by(&key)))
    }

    /// Whether another device whose record is `gone` has the current key, as far as this one
    /// knows.
    fn gone_has_key(&self, gone: impl Fn(&Record) -> bool) -> bool {
        // Its writer is among those it went to (`keyring::seals_again`).
        let has = |key: Key| self.keys.current().went_to(&key);
        self.records
            .records()
            .filter(|r| r.kind == Kind::Device && r.id != self.device() && gone(r))
            .any(|r| self.is_member(&r.id) || self.public_key_of(r).is_some_and(has))
    }

    /// Whether the current epoch's record lists `device`: its key went to it, or was given to it
    /// since.
    fn is_member(&self, device: &str) -> bool {
        self.epoch_record()
            .is_some_and(|r| r.value(&member_field(device)) == Some(&json!(true)))
    }

    /// The recovery key's public half, if the group's record names one.
    fn recovery_key(&self) -> Option<Key> {
        key_from(self.recovery_public_key()?)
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
        // Later than every field's own (an older version may have stamped them apart).
        let Some(stamp) = fields
            .iter()
            .map(|(field, _)| self.stamp_after(id, Some(field), now))
            .max()
        else {
            return;
        };
        for (field, value) in fields {
            self.write_at(id, kind.clone(), field, value.clone(), stamp.clone());
        }
    }

    fn recovery_record(&self) -> Option<&Record> {
        self.records
            .get(RECOVERY_RECORD)
            .filter(|r| !r.is_deleted())
    }

    /// The store token's hash of the group's phrase: as whoever made that wrote it, if this device
    /// read that, else as the record says.
    fn recovery_token_hash(&self) -> Option<String> {
        let made = self
            .recovery_public_key()
            .map(|k| self.phrase_tokens.get(k));
        if let Some(hash) = made.flatten() {
            return Some(hash.clone());
        }
        Some(
            self.recovery_record()?
                .text(RECOVERY_TOKEN_HASH)?
                .to_string(),
        )
    }

    /// The recovery key's public half, base64url, if the group's record names one.
    fn recovery_public_key(&self) -> Option<&str> {
        self.recovery_record()?.text(RECOVERY_PUBLIC_KEY)
    }

    /// Whether the group's record names a recovery phrase, by its key or its token's hash.
    fn recovery_names_one(&self) -> bool {
        self.recovery_public_key().is_some() || self.recovery_token_hash().is_some()
    }

    /// Whether the group has a recovery phrase (made on any of its devices), as far as this one can
    /// tell ([`Engine::phrase_key`]). Until the current epoch's record comes, its key file says:
    /// nothing is decided by this, and the phrase works meanwhile.
    pub fn has_recovery(&self) -> bool {
        let listed = |phrase| self.epoch_untold() && self.keys.current().went_to(&phrase);
        self.phrase_key().is_some() || self.recovery_key().is_some_and(listed)
    }

    /// Whether the group's recovery phrase, as far as this device can tell
    /// ([`Engine::has_recovery`]), is the one whose public key is `phrase`.
    pub(super) fn is_the_phrase(&self, phrase: &Key) -> bool {
        self.has_recovery() && self.recovery_key() == Some(*phrase)
    }

    /// Whether another device removed this one (its record is deleted).
    pub fn is_removed(&self) -> bool {
        self.records
            .get(self.device())
            .is_some_and(Record::is_deleted)
    }

    /// Whether the device whose record is `device` left the group. This one knows that by itself:
    /// any device can write it into its record, and a removal made here would then start no epoch.
    fn has_left(&self, device: &Record) -> bool {
        if device.id == self.device() {
            return self.leaving;
        }
        device.value(DEVICE_LEFT) == Some(&json!(true))
    }

    /// Whether a new epoch is due at wall-clock `now`: a device or the phrase was removed here, the
    /// current key went to a device that is gone or to a phrase that isn't the group's any more, or
    /// it lacks the phrase made here. The key's own file counts, not only the epoch's record: a
    /// key that a removed device wrote is never written with, whatever the record says, since
    /// anyone holding the key could write that.
    fn rotation_due(&self, now: u64) -> bool {
        if self.leaving || self.is_removed() || !self.keys.next_may_count() {
            return false;
        }
        if self.removal_open() {
            return true;
        }
        // The key would go to this device alone, or to others let in with it, and shut out the
        // group.
        if self.awaits_group_for(KEY_WAIT_MILLIS, now) {
            return false;
        }
        let held = self.keys.current();
        // Made by a device that is gone, or by one that hides behind another's name: nothing is to
        // be written with it, and nothing that comes will say more.
        let by_gone = |w: Key| {
            let devices = self.records.records().filter(|r| r.kind == Kind::Device);
            let mut its = devices
                .filter(|r| self.public_key_of(r) == Some(w))
                .peekable();
            w != self.device_key.public
                && its.peek().is_some()
                && its.all(|r| r.is_deleted() || self.has_left(r))
        };
        if held.doubted || held.writer.is_some_and(by_gone) {
            return true;
        }
        let abandoned = self.abandoned(now);
        if !self.knows_the_group() {
            // Restored from the phrase, or let in: it would shut out the devices that the key went
            // to and that it hasn't heard of yet, which may only be off.
            let held_for = self
                .in_use_since
                .map_or(0, |(_, since)| now.saturating_sub(since));
            let named = held.went_to(&self.device_key.public);
            if !abandoned || (!named && held_for <= KEY_WAIT_MILLIS) {
                return false;
            }
        }
        let own = self.device_key.public;
        if self.epoch_untold() {
            // Written here, but this device stopped before it saved what it wrote.
            let phrase = self.phrase.as_ref().map(|p| p.public);
            if held.writer.is_some_and(|w| w == own || Some(w) == phrase) {
                return true;
            }
            // The record may say why the epoch began: another one now could go to a device that
            // this one removed. If it doesn't come, only a key file that doesn't say whom it went
            // to needs another.
            if !abandoned {
                return false;
            }
            if held.recipients.is_none() {
                return true;
            }
        }
        // From no device of the group: a removed one may have made up another's name.
        let known = |w: Key| w == own || self.is_remaining(&w) || self.phrase_key() == Some(w);
        if held.writer.is_some_and(|w| !known(w)) && abandoned {
            return true;
        }
        let gone_phrase = self
            .epoch_phrase()
            .filter(|phrase| self.phrase_key() != Some(*phrase) && self.phrase_got_key(phrase));
        self.gone_has_key(|r| r.is_deleted() || self.has_left(r))
            || self.phrase_left_out()
            || gone_phrase.is_some()
            || self.goes_over()
    }

    /// Whether this device has heard of every device the current key went to, as far as its key
    /// file says: one just let in, or behind the others, may not have read their records yet. What
    /// it decided for the group then, such as whom a new epoch's key goes to, would shut them out.
    /// It waits for them only so long ([`Engine::abandoned`]): a removed device may have sent the
    /// key to one that isn't there.
    fn knows_the_group(&self) -> bool {
        let Some(recipients) = &self.keys.current().recipients else {
            return true;
        };
        let known = self.device_public_keys();
        // The last may be a recovery phrase's (`epoch_recipients`), replaced since.
        let devices = recipients.split_last().map_or(&[][..], |(_, rest)| rest);
        devices.iter().all(|key| known.contains(key))
    }

    /// The public keys of every device this one has heard of, itself among them.
    fn device_public_keys(&self) -> BTreeSet<Key> {
        let devices = self.records.records().filter(|r| r.kind == Kind::Device);
        let mut known: BTreeSet<Key> = devices.filter_map(|r| self.public_key_of(r)).collect();
        known.insert(self.device_key.public);
        known
    }

    /// Whether what the current key's file lacks (the epoch's record, or its writer's own) won't
    /// come soon: this device has had the key for a while, and it goes up right after it, so the
    /// device that started the epoch stopped in between. By the key, not by the files that give
    /// it: a removed device could send another again and again.
    fn abandoned(&self, now: u64) -> bool {
        let current = self.current_keys().id;
        self.in_use_since.is_some_and(|(id, since)| {
            id == current && now.saturating_sub(since) >= MARKER_MIN_MILLIS
        })
    }

    /// Whether the recovery phrase made here doesn't open the group: another device may have
    /// started an epoch before it heard of the phrase, or after a removal, without a phrase it
    /// can't vouch for. The phrase must open every epoch since one that it wrote, which is where
    /// restoring starts.
    fn phrase_left_out(&self) -> bool {
        let Some(phrase) = self.phrase.as_ref().map(|p| p.public) else {
            return false;
        };
        let opens = self.phrase_got_key(&phrase)
            && (!self.writes_v3() || self.keys.opens_since_its_own(&phrase));
        self.phrase_key() == Some(phrase) && !opens
    }

    /// Every device that hasn't left or been removed, with its public key.
    fn remaining_devices(&self) -> Vec<(String, Key)> {
        self.records
            .live()
            .filter(|r| r.kind == Kind::Device && !self.has_left(r))
            .filter_map(|r| Some((r.id.clone(), self.public_key_of(r)?)))
            .collect()
    }

    // ------------------------------------------------------------------------- reading

    /// A check starts reading the route: a file that didn't open in the last one is read again,
    /// and once this device has a key it lacked, the ones it left alone as unreadable are too.
    pub fn start_reading(&mut self) {
        self.held_at = None;
        self.early = None;
        self.gave_up = false;
        self.store_time = None;
        if !std::mem::take(&mut self.read_unreadable) {
            return;
        }
        let unreadable = |(name, known): (&String, &Known)| left_alone(known).then(|| name.clone());
        let again: Vec<String> = self.files.iter().filter_map(unreadable).collect();
        for name in again {
            self.files.remove(&name);
            self.junk.remove(&name);
            // In this check only.
            self.retrying.insert(name, READ_TRIES - 1);
        }
        self.cursor = 0;
    }

    /// Whether to fetch a listed file. A file the device already knows (its own uploads, files
    /// it read) is skipped, and the cursor moves past it: ask in cursor order, only once every
    /// file listed before it was read (or gone), or one that failed to come would be passed by.
    /// Once a file waits to be read again at the next check, the cursor stays before it until
    /// then. One that waits for a key ([`Engine::waits_for`]) isn't fetched again before it came,
    /// nor a sync file after a key file that waits.
    pub fn listed(&mut self, entry: &FileEntry) -> bool {
        if self.files.contains_key(&entry.name) {
            self.read_up_to(entry.cursor);
            return false;
        }
        if let Some(epoch) = self.locked.get(&entry.name).copied() {
            if self.waits_for(epoch) {
                self.hold(entry.cursor);
                return false;
            }
            self.locked.remove(&entry.name);
        }
        // No sync file is as small as the key file of the largest group.
        !self.after_early(entry.cursor) || entry.size < file::MIN_FILE_LEN as u64
    }

    /// The file at `cursor` is read again at the next check.
    fn hold(&mut self, cursor: u64) {
        self.held_at = Some(self.held_at.map_or(cursor, |held| held.min(cursor)));
    }

    /// Whether `cursor` comes after a key file that is read again at the next check.
    fn after_early(&self, cursor: u64) -> bool {
        self.early.is_some_and(|at| cursor > at)
    }

    /// A listed file was gone when fetched (deleted after a snapshot): move past it, unless a
    /// file before it is read again at the next check ([`Engine::listed`]).
    pub fn gone(&mut self, entry: &FileEntry) {
        self.retrying.remove(&entry.name);
        self.locked.remove(&entry.name);
        self.read_up_to(entry.cursor);
    }

    /// Moves the cursor past a file at `cursor`, unless that one or one before it is read again
    /// at the next check.
    fn read_up_to(&mut self, cursor: u64) {
        if !self.held_at.is_some_and(|at| cursor >= at) {
            self.cursor = self.cursor.max(cursor);
        }
    }

    /// A sync file that didn't open: whether to read it again at the next check rather than
    /// leave it alone now. One of an epoch whose key this device waits for from the device that
    /// let it in ([`Engine::received_keys`]) is, for as long as it waits. Any other that may open
    /// later (its tag didn't match, as a download changed on the way; or a newer epoch whose key
    /// file this device hasn't seen) is in [`READ_TRIES`] checks.
    fn read_again(&mut self, entry: &FileEntry, err: &FileError) -> bool {
        match err {
            FileError::Epoch(epoch) if self.waits_for(*epoch) => {
                self.locked.insert(entry.name.clone(), *epoch);
                true
            }
            // The key of an older epoch than its own never comes.
            FileError::Epoch(epoch) if *epoch < self.current_keys().epoch => false,
            FileError::Epoch(_) | FileError::Decrypt => self.try_again(&entry.name),
            _ => false,
        }
    }

    /// Counts a check in which file `name` didn't open: whether the next one tries again.
    fn try_again(&mut self, name: &str) -> bool {
        let tries = self.retrying.entry(name.to_string()).or_default();
        *tries += 1;
        let again = *tries < READ_TRIES;
        if !again {
            self.retrying.remove(name);
            self.gave_up = true;
        }
        again
    }

    /// Reads a fetched file, at wall-clock `now`. Files must come in cursor order.
    pub fn received(
        &mut self,
        crypto: &dyn Crypto,
        entry: &FileEntry,
        bytes: &[u8],
        now: u64,
    ) -> Received {
        let received = if keys::is_key_file(bytes) {
            self.received_keys(crypto, entry, bytes, now)
        } else if self.after_early(entry.cursor) {
            // Its key may be one that the key file to read again replaced.
            Received::Read
        } else {
            self.received_file(crypto, entry, bytes, now)
        };
        self.read_up_to(entry.cursor);
        received
    }

    fn received_file(
        &mut self,
        crypto: &dyn Crypto,
        entry: &FileEntry,
        bytes: &[u8],
        now: u64,
    ) -> Received {
        let file = file::file_epoch(bytes).and_then(|epoch| {
            let held = self.keys.of(epoch);
            for (keys, retired) in &held {
                match open_file(crypto, keys, bytes) {
                    Err(FileError::Decrypt) => {}
                    opened => return Ok((epoch, opened?, *retired, keys.id)),
                }
            }
            // A key of the epoch the group refuses isn't the one to wait for.
            Err(if held.is_empty() || self.waits_for(epoch) {
                FileError::Epoch(epoch)
            } else {
                FileError::Decrypt
            })
        });
        let (epoch, file, under) = match file {
            Ok((epoch, file, Some(retired), _)) if entry.cursor >= retired => {
                // Written under a key that a key file before it replaced: by a device removed
                // since, or by one that hadn't read the new key yet (it writes a snapshot under
                // the new key once it has).
                self.files.insert(entry.name.clone(), Known::Refused);
                let counts = self.came_since(entry.cursor) || epoch >= self.current_keys().epoch;
                if counts && file.device != self.device() {
                    self.strange_file(entry.cursor, now);
                }
                return Received::Unreadable(FileError::Format("under a replaced key".into()));
            }
            Ok((epoch, file, _, under)) => (epoch, file, under),
            Err(err) => {
                if self.read_again(entry, &err) {
                    self.hold(entry.cursor);
                } else {
                    // Not one of a newer version, which others read, nor one of an epoch from
                    // before this device was let in. One of an earlier epoch that came after this
                    // device's key did counts: the others may go on without that key.
                    let current = self.current_keys().epoch;
                    let since = self.came_since(entry.cursor);
                    let opens_for_none = match err {
                        FileError::Epoch(epoch) => epoch > current,
                        FileError::Decrypt => {
                            since || file::file_epoch(bytes).is_ok_and(|epoch| epoch >= current)
                        }
                        FileError::Truncated => true,
                        FileError::Version(_) | FileError::Format(_) => false,
                    };
                    if opens_for_none {
                        self.junk.insert(entry.name.clone());
                        self.strange_file(entry.cursor, now);
                    }
                    self.files.insert(entry.name.clone(), Known::Unreadable);
                }
                return Received::Unreadable(err);
            }
        };
        self.retrying.remove(&entry.name);
        self.locked.remove(&entry.name);
        if under == self.current_keys().id && file.device != self.device() {
            self.heard.insert(file.device.clone(), self.age_from(now));
        }
        let changed = self.merge_file(&file, epoch, now);
        let about_this_device =
            file.device != self.device() && carries_device(&file.records, self.device());
        if about_this_device {
            let known = self.known_under.entry(under).or_insert(entry.cursor);
            *known = entry.cursor.min(*known);
        }
        let known = match file.content {
            Content::Change => Known::Change {
                device: file.device.clone(),
                seq: file.seq,
                epoch,
            },
            Content::Snapshot { covers } => Known::Snapshot {
                device: file.device.clone(),
                covers,
                time: file.time,
                epoch,
            },
            Content::Marker { merged } => Known::Marker {
                device: file.device.clone(),
                merged,
                time: file.time,
                epoch,
            },
            Content::Other(_) => Known::Unreadable,
        };
        if matches!(known, Known::Change { .. } | Known::Snapshot { .. }) {
            self.sizes.insert(entry.name.clone(), entry.size);
            self.under.insert(entry.name.clone(), under);
        }
        if matches!(known, Known::Snapshot { .. } | Known::Marker { .. }) {
            self.seen.entry(entry.name.clone()).or_insert(now);
        }
        let marker = matches!(known, Known::Marker { .. });
        self.files.insert(entry.name.clone(), known);
        if marker && file.device != self.device() {
            self.forget_older_markers(&file.device, now);
        }
        if changed {
            Received::Changed
        } else {
            Received::Read
        }
    }

    /// Forgets the read markers of another device but its newest: only that one counts, and the
    /// device deletes the others itself.
    fn forget_older_markers(&mut self, device: &str, now: u64) {
        let Some((newest, ..)) = self.last_marker(device, now) else {
            return;
        };
        let theirs =
            |known: &Known| matches!(known, Known::Marker { device: d, .. } if d == device);
        let older: Vec<String> = self
            .files
            .iter()
            .filter(|(name, known)| *name != newest && theirs(known))
            .map(|(name, _)| name.clone())
            .collect();
        for name in older {
            self.deleted(&name);
        }
    }

    /// A key file counts only when it is authentic under a key of the epoch before it that this
    /// device has (`keys` module), and the group goes by it (`keyring` module): then the group
    /// goes on with its key, which this device has too when the file is sealed to it. If it isn't,
    /// it was removed, unless the writer didn't know of it yet: then its key comes from the device
    /// that let it in. A key file of version 2 counts only until the group's key files go to
    /// version 3, since a removed device could still write one, which says nothing of who wrote
    /// it. Any other key file (forged, or from a device that was left out) is left alone as
    /// unreadable. One whose key of the epoch before is still to come, or that may have changed on
    /// the way, is read again at the next check, before those of later epochs.
    fn received_keys(
        &mut self,
        crypto: &dyn Crypto,
        entry: &FileEntry,
        bytes: &[u8],
        now: u64,
    ) -> Received {
        let (name, at) = (&entry.name, entry.cursor);
        let bad = |why: &str| Received::Unreadable(FileError::Format(format!("key file: {why}")));
        let unreadable = |engine: &mut Self, why: &str| {
            // The key file of the largest group is smaller.
            if bytes.len() >= file::MIN_FILE_LEN {
                engine.junk.insert(name.clone());
            }
            engine.files.insert(name.clone(), Known::Unreadable);
            bad(why)
        };
        let (epoch, version) = match keys::key_file_epoch(bytes)
            .and_then(|epoch| keys::key_file_version(bytes).map(|version| (epoch, version)))
        {
            Ok(found) => found,
            Err(err) => return unreadable(self, &format!("{err:?}")),
        };
        // Whom it cheats is worked out for each device that it names.
        if version == keys::KEY_FILE_VERSION && bytes.len() >= file::MIN_FILE_LEN {
            return unreadable(self, "too large");
        }
        #[cfg(test)]
        if version > self.reads() {
            return unreadable(self, "an older version doesn't read it");
        }
        // No key file starts the first epoch.
        let Some(before) = epoch.checked_sub(1) else {
            return unreadable(self, "not authentic");
        };
        let under = self.keys.of(before);
        let has_before = !under.is_empty();
        let mut under = under.into_iter().map(|(keys, _)| keys);
        let Some(parent) = under.find(|keys| keys::key_file_authentic(crypto, keys, bytes)) else {
            let may_have_changed = epoch > self.current_keys().epoch && has_before;
            if self.waits_for(before) || (may_have_changed && self.try_again(name)) {
                self.hold(at);
                self.early = Some(self.early.map_or(at, |first| first.min(at)));
                return bad("not authentic yet");
            }
            if epoch > self.current_keys().epoch {
                self.strange_file(at, now);
            }
            return unreadable(self, "not authentic");
        };
        let parent = parent.clone();
        self.retrying.remove(name);
        if version == keys::LEGACY_KEY_FILE_VERSION && self.v3_at.is_some_and(|v3| v3 < at) {
            return unreadable(self, "version 2 after version 3");
        }
        let file = match keys::read_key_file(crypto, &self.device_key, Some(&parent), bytes) {
            Ok(file) => file,
            Err(err) => return unreadable(self, &format!("{err:?}")),
        };
        let starts = !seals_again(&file);
        let own = self.device_key.public;
        let id = file.id;
        // A key that this device is owed is the same one, whoever gives it.
        let owed = id.is_some_and(|id| self.keys.owes(epoch, &id, &own));
        let giver = if owed { file.writer } else { self.admitter };
        if !self.take_key_file(file, parent.id, at, giver, Some((crypto, bytes))) {
            return unreadable(self, "not from the epoch's devices");
        }
        if starts && version >= keys::KEY_FILE_V3 {
            self.goes_to_v3(at);
        }
        self.files.insert(name.clone(), Known::Keys { epoch });
        self.seen.entry(name.clone()).or_insert(now);
        let Some((_, lacked)) = self.keys.lacking() else {
            return Received::Read;
        };
        // Known to its writer (another device's file with its record came up to where the writer
        // had read; from a key file before version 4, before the key file landed), or let in by a
        // device that doesn't say who it is, whose key would never come: removed. Its own files
        // don't count: the group may refuse them.
        let known_to_writer = self.known().is_some_and(|known| match lacked.read_to {
            Some(read_to) => known <= read_to,
            None => lacked.cursor.is_some_and(|cursor| known < cursor),
        });
        let owed = lacked.owed_to(&own);
        if !owed && (known_to_writer || self.admitter.is_none()) {
            return Received::Removed;
        }
        let since = self.time_now(now);
        self.waiting_since.get_or_insert(since);
        Received::Read
    }

    /// Takes a key file this device read or wrote, at `at` on the route, authentic under the key
    /// `parent`; one that seals a key again only from `admitter`. `read` is what one from another
    /// device takes to see whom it cheated. When the key this device wrote
    /// with is replaced, and it uploaded since then, it writes a snapshot under the new one, since
    /// the others refuse what it wrote under the old. Returns whether the group goes by the file.
    fn take_key_file(
        &mut self,
        file: KeyFile,
        parent: Key,
        at: u64,
        admitter: Option<Key>,
        read: Option<(&dyn Crypto, &[u8])>,
    ) -> bool {
        let before = self.current_keys().id;
        let has_new = file.keys.is_some();
        let until = |keys: &KeyRing| -> BTreeMap<Key, u64> {
            let all = keys.all().into_iter();
            all.map(|k| (k.id, keys.retired(&k.id).unwrap_or(u64::MAX)))
                .collect()
        };
        let went_by = until(&self.keys);
        let counts = self.keys.take(file, Some(parent), at, admitter);
        if let Some((crypto, bytes)) = read {
            let own = self.device_key.public;
            self.keys.check(&own, (at, bytes), |keys, bytes| {
                keys::cheated_in(crypto, keys, bytes)
            });
        }
        // A key it didn't have, or one the group went by for longer than it thought.
        let opens_more = until(&self.keys)
            .iter()
            .any(|(id, until)| went_by.get(id).is_none_or(|before| before < until));
        if self.current_keys().id != before {
            let since = self.keys.retired(&before).unwrap_or(0);
            self.snapshot_first |= self.last_upload > since;
        }
        self.read_unreadable |= opens_more && self.files.values().any(left_alone);
        // One that came shows that the device that let this one in still gives it keys: waiting for
        // the next one starts over (`received_keys`, `read_through`).
        if self.current_keys().id != before {
            self.strange = None;
            self.heard.clear();
        }
        if (has_new && counts) || self.keys.lacking().is_none() {
            self.waiting_since = None;
        }
        counts
    }

    /// From where on the route the group knows of this device, if it does (`known_at`).
    fn known(&self) -> Option<u64> {
        let counts = |(id, at): (&Key, &u64)| {
            let refused = self.keys.retired(id).is_some_and(|retired| retired <= *at);
            (!refused).then_some(*at)
        };
        self.known_at
            .or_else(|| self.known_under.iter().filter_map(counts).min())
    }

    /// Whether this device waits for the key of `epoch`: an epoch began before the group knew of
    /// it, and the device that let it in seals it the key ([`Engine::give_again`]). Or its key file
    /// names this device and doesn't give it the key, and any other device does.
    fn waits_for(&self, epoch: u32) -> bool {
        self.keys.lacking().is_some_and(|(from, _)| epoch >= from)
            && (self.is_owed_a_key() || self.admitter_in_group())
    }

    /// Whether the first key that this device lacks came in a key file that names it.
    fn is_owed_a_key(&self) -> bool {
        let own = &self.device_key.public;
        self.keys.lacking().is_some_and(|(_, e)| e.owed_to(own))
    }

    /// Whether the group goes by a key that this device doesn't have.
    pub(super) fn lacks_a_key(&self) -> bool {
        self.keys.lacking().is_some()
    }

    /// Notes, at wall-clock `now`, that another device's file at `cursor`, of this device's epoch
    /// or a later one, is under a key that it doesn't have or that it saw replaced. One may be
    /// damaged, or from a device that is about to learn of the key in use. When they keep coming,
    /// others go by another key: a stolen device took a key file off the route, or put it back in
    /// another place, before this one read it.
    fn strange_file(&mut self, cursor: u64, now: u64) {
        let now = self.age_from(now);
        let line = self.strange.filter(|s| cursor > s.cursor);
        if self.strange.is_some() && line.is_none() {
            // Read again.
            return;
        }
        let since = line
            .filter(|s| now.saturating_sub(s.last) <= STRANGE_GAP_MILLIS)
            .map_or(now, |s| s.since);
        self.strange = Some(Strange {
            since,
            last: now,
            cursor,
        });
    }

    /// Whether a file at `cursor` came after the current key's own: whichever epoch it is of, its
    /// device goes on without that key.
    fn came_since(&self, cursor: u64) -> bool {
        let began = self.keys.current().cursor;
        began.is_some_and(|began| cursor > began)
    }

    /// How long files that this device can't take keep coming before it says that it is out of the
    /// group, at `last`, when the last one did. `None` while files of at least half of the other
    /// active devices opened in the week before: this device and they are the most of the group,
    /// and go on. Of a group that went two ways, the others don't, and whoever puts up files that
    /// open for nobody ends no group. One that hears some of them waits longer than one that hears
    /// none: once that one has said so, its files stop.
    ///
    /// A device that never heard of the one that let it in needs more than half of them and that
    /// one: those it hears may be only the ones it let in itself.
    fn strange_wait(&self, last: u64, now: u64) -> Option<u64> {
        let devices = self.devices(now);
        let others = devices.iter().filter(|d| !d.this_device && !d.inactive);
        let others: Vec<&str> = others.map(|d| d.id.as_str()).collect();
        let lately = |at: &u64| last.saturating_sub(*at) <= KEY_WAIT_MILLIS;
        let heard = others
            .iter()
            .filter(|id| self.heard.get(**id).is_some_and(lately))
            .count();
        let alone = self.admitter.is_some() && self.admitter_records().next().is_none();
        let unheard = usize::from(alone || (others.is_empty() && self.was_let_in()));
        match heard {
            _ if 2 * heard >= others.len() + 2 * unheard => None,
            0 => Some(KEY_WAIT_MILLIS),
            _ => Some(2 * KEY_WAIT_MILLIS),
        }
    }

    /// Whether an epoch began without this device, and its key won't come: the device that let it
    /// in is gone, or nobody sealed it the key for [`KEY_WAIT_MILLIS`] at wall-clock `now`. Or
    /// files that it can't take have kept coming for that long ([`Engine::strange_file`]). It is
    /// out of the group then, as if it had been removed.
    pub fn is_left_out(&self, now: u64) -> bool {
        if self.strange.is_some_and(|s| {
            let wait = self.strange_wait(s.last, now);
            wait.is_some_and(|wait| s.last.saturating_sub(s.since) > wait)
        }) {
            return true;
        }
        let too_long = self
            .waiting_since
            .is_some_and(|since| self.time_now(now).saturating_sub(since) > KEY_WAIT_MILLIS);
        let may_come = self.is_owed_a_key() || self.admitter_in_group();
        self.keys.lacking().is_some() && (too_long || !may_come)
    }

    /// Whether the device that let this one in is still in the group, as far as this one knows:
    /// its record may be in a file whose key is still to come.
    fn admitter_in_group(&self) -> bool {
        if self.admitter.is_none() {
            return false;
        }
        let mut known = self.admitter_records().peekable();
        known.peek().is_none() || known.any(|r| !r.is_deleted() && !self.has_left(r))
    }

    /// The records of the device that let this one in: one, or more if another device claims its
    /// key.
    fn admitter_records(&self) -> impl Iterator<Item = &Record> {
        // Its record may have given another key first, which another device wrote over its own.
        self.records.records().filter(|r| {
            let said = r.text(DEVICE_PUBLIC_KEY).and_then(key_from);
            self.admitter.is_some()
                && r.kind == Kind::Device
                && [self.public_key_of(r), said].contains(&self.admitter)
        })
    }

    /// Merges a file's records, sealed under a key of `epoch`, and what it says about change files.
    /// Returns whether the records changed (not while this device reads the group again, back after
    /// over a year: [`Engine::came_back`]).
    fn merge_file(&mut self, file: &SyncFile, epoch: u32, now: u64) -> bool {
        let mut changed = false;
        for record in file.records.records() {
            if let Some(stamp) = record.newest_stamp() {
                self.clock.observe(stamp, now);
            }
            // Before an epoch begins, nobody can say whom its key goes to: a device about to be
            // removed could, so that it looks as if it had the key, or its phrase did.
            if epoch_of(&record.id).is_some_and(|of| of > epoch) {
                continue;
            }
            changed |= match self.away.as_mut() {
                // The platform hears of them once this device has read them all.
                Some(group) => {
                    group.merge(record);
                    false
                }
                None => self.records.merge(record),
            };
        }
        if let Content::Snapshot { covers } = &file.content {
            changed |= self.drop_with_snapshot(&file.records, covers);
        }
        match &file.content {
            Content::Change if self.can_be_at(&file.device, file.seq) => {
                self.merged_file(&file.device, file.seq);
            }
            Content::Change => {}
            Content::Snapshot { covers } => {
                for (device, &seq) in covers {
                    if self.can_be_at(device, seq) {
                        self.merged_through(device, seq);
                    }
                }
            }
            Content::Marker { .. } | Content::Other(_) => {}
        }
        // This device's own file from before it lost its state, or another device's snapshot or
        // read marker saying how far its numbers got: never reuse a number, which every device
        // would take for a change file it merged already.
        let own = self.device().to_string();
        if file.device == own && self.can_be_at(&own, file.seq) {
            self.seq = self.seq.max(file.seq);
        }
        let seen = match &file.content {
            Content::Snapshot { covers: seqs } | Content::Marker { merged: seqs } => {
                seqs.get(&own).copied()
            }
            Content::Change | Content::Other(_) => None,
        };
        let seen = seen.filter(|&seq| self.can_be_at(&own, seq));
        self.seq = self.seq.max(seen.unwrap_or(0));
        for record in file.records.records() {
            self.note_device(&record.id);
        }
        if let Some(record) = file.records.get(RECOVERY_RECORD) {
            self.note_phrase(record);
        }
        changed
    }

    /// Notes the store token of the phrase that `record`, as a file has it, names, when it is the
    /// first one read for that phrase and both were written at once, as whoever makes one does.
    fn note_phrase(&mut self, record: &Record) {
        let field = |name| {
            let f = record.fields.get(name)?;
            let text = f.value.as_str().filter(|t| key_from(t).is_some())?;
            Some((text, &f.stamp))
        };
        if let (Some((key, at)), Some((hash, too))) =
            (field(RECOVERY_PUBLIC_KEY), field(RECOVERY_TOKEN_HASH))
        {
            if at == too {
                let first = self.phrase_tokens.entry(key.to_string());
                first.or_insert_with(|| hash.to_string());
            }
        }
    }

    /// Whether `device` can have written change file `seq`, as far as this one knows
    /// ([`SEQ_AHEAD_MAX`]).
    fn can_be_at(&self, device: &str, seq: u64) -> bool {
        let own = if device == self.device() { self.seq } else { 0 };
        let known = self.merged.get(device).copied().unwrap_or(0).max(own);
        seq <= known.saturating_add(SEQ_AHEAD_MAX)
    }

    /// This device merged change file `seq` of `device`.
    fn merged_file(&mut self, device: &str, seq: u64) {
        let last = self.merged.entry(device.to_string()).or_default();
        let missed_one = seq > last.saturating_add(1);
        match self.missed.get_mut(device) {
            Some((_, since)) => {
                since.insert(seq);
            }
            None if missed_one => {
                let missed = (*last, BTreeSet::from([seq]));
                self.missed.insert(device.to_string(), missed);
            }
            None => {}
        }
        *last = seq.max(*last);
        self.merged_through(device, 0);
    }

    /// This device merged every change file of `device` up to `seq`: its own, or in a snapshot.
    fn merged_through(&mut self, device: &str, seq: u64) {
        let last = self.merged.entry(device.to_string()).or_default();
        *last = seq.max(*last);
        let Some((whole, since)) = self.missed.get_mut(device) else {
            return;
        };
        *whole = seq.max(*whole);
        while let Some(next) = since
            .first()
            .copied()
            .filter(|&n| n <= whole.saturating_add(1))
        {
            since.pop_first();
            *whole = next.max(*whole);
        }
        if since.is_empty() {
            self.missed.remove(device);
        }
    }

    /// What a snapshot this device writes covers, and its read marker says: of each device, every
    /// change file up to the first it passed by. The others go by a snapshot's: they may delete
    /// what it covers, and never read it.
    fn covers(&self) -> Seqs {
        let mut covers = self.merged.clone();
        for (device, (whole, _)) in &self.missed {
            covers.insert(device.clone(), *whole);
        }
        covers.retain(|_, seq| *seq > 0);
        covers
    }

    /// Drops the deleted profiles that a snapshot's writer dropped, with what names them: its
    /// `records` have none of one whose delete this device confirmed, though it merged that
    /// (`covers`), so every device had confirmed. The last confirmation may be in a change file
    /// that went before this device read it. Returns whether there was any.
    fn drop_with_snapshot(&mut self, records: &RecordSet, covers: &Seqs) -> bool {
        let has_ours = covers
            .get(self.device())
            .is_some_and(|&merged| merged >= self.seq);
        if !has_ours || self.away.is_some() {
            return false;
        }
        let dropped: BTreeSet<String> = profiles::deleted(&self.records)
            .into_iter()
            .filter(|id| records.get(id).is_none() && self.went_up(id))
            .filter(|id| {
                self.records
                    .get(id)
                    .is_some_and(|r| profiles::confirmed(r, self.device()))
            })
            .collect();
        let drop = profiles::with_what_names(&self.records, &dropped);
        self.drop_with_bases(&drop) > 0
    }

    // ------------------------------------------------------------------------- writing

    /// The next file to upload at wall-clock `now`, if any: a new epoch's key file when one is
    /// due, a snapshot when one must come first, a change file with the pending edits, then a
    /// read marker or a snapshot when one is due. A removed device uploads nothing. Until
    /// [`Engine::uploaded`] or [`Engine::upload_failed`], it answers with the same upload, so a
    /// retry sends the same name and bytes.
    pub fn next_upload(&mut self, crypto: &dyn Crypto, now: u64) -> Option<Upload> {
        self.read_through(now);
        if self.outgoing.is_none() && !self.is_removed() {
            self.outgoing = self.prepare(crypto, now);
        }
        self.outgoing.as_ref().map(|o| o.upload.clone())
    }

    /// This check read everything the route has, at wall-clock `now`, unless a file waits to be
    /// read again: a device back after over a year goes on with the group's records
    /// ([`Engine::came_back`]). Before writing; again changes nothing. Returns whether the
    /// records changed.
    pub fn read_through(&mut self, now: u64) -> bool {
        let current = self.current_keys().id;
        let since = self.in_use_since.filter(|(id, _)| *id == current);
        // Not from a time that a clock since set back gave.
        let since = since.map_or(now, |(_, since)| since.min(now));
        self.in_use_since = Some((current, since));
        if self.keys.lacking().is_some() {
            let since = self.time_now(now);
            self.waiting_since.get_or_insert(since);
        }
        if self.known().is_some() {
            let since = self.time_now(now);
            self.known_since.get_or_insert(since);
        }
        self.forget_phrase(now);
        if !self.read_to_the_end() {
            return false;
        }
        if self.held_at.is_none() {
            self.retrying.clear();
        }
        let changed = self.settle_after_away();
        if changed {
            self.note_devices();
        }
        for new in std::mem::take(&mut self.quit_letting_in) {
            self.may_be_in(new, now);
        }
        // Once everything up to its key file was read, so that no other can come before it.
        let key = self.removal.as_ref().and_then(|removal| removal.key);
        let place = key.and_then(|key| self.keys.place(&key));
        if place.is_some_and(|at| at <= self.cursor) && !self.removal_open() {
            self.removal = None;
        }
        // Of the phrase the record names now, all that is still needed.
        let named = self.recovery_public_key().map(str::to_string);
        self.phrase_tokens
            .retain(|key, _| Some(key) == named.as_ref());
        if self.away.is_none() {
            // Never back: a clock set back for a while doesn't make it look away later.
            let now = self.age_from(now);
            self.read_at = Some(self.read_at.map_or(now, |at| at.max(now)));
        }
        self.settle_told(now);
        changed
    }

    fn prepare(&mut self, crypto: &dyn Crypto, now: u64) -> Option<Outgoing> {
        self.keep_own_record(now);
        // Back after over a year and not read through yet: its own edits wait until it knows
        // which records the group still has. Without the group's current key, they wait for it.
        if self.away.is_some() {
            return None;
        }
        if self.keys.lacking().is_some() {
            return self.replace_key(crypto, now);
        }
        // Whether the group's keys need a key file is decided only once everything on the
        // route was read: not while a file waits to be read again.
        if self.read_to_the_end() {
            let key_file = self.put_back(crypto).or_else(|| {
                self.rotation_due(now)
                    .then(|| self.new_epoch(crypto, now))?
            });
            let key_file = key_file.or_else(|| self.give_again(crypto, now));
            if key_file.is_some() {
                return key_file;
            }
        }
        if self.snapshot_first {
            return Some(self.snapshot(crypto, self.covers(), now));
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
                under: self.current_keys().id,
                key_file: None,
                given: None,
            });
        }
        if self.marker_due(now) {
            let merged = self.covers();
            let file = SyncFile {
                device: self.device().to_string(),
                seq: self.seq,
                time: now,
                content: Content::Marker {
                    merged: merged.clone(),
                },
                records: RecordSet::new(),
            };
            return Some(Outgoing {
                upload: self.seal(crypto, UploadKind::Marker, &file),
                known: Known::Marker {
                    device: self.device().to_string(),
                    merged,
                    time: now,
                    epoch,
                },
                taken: RecordSet::new(),
                under: self.current_keys().id,
                key_file: None,
                given: None,
            });
        }
        let covers = self.snapshot_due(now)?;
        Some(self.snapshot(crypto, covers, now))
    }

    /// A new epoch: a key sealed to the remaining devices and the group's recovery phrase, and its
    /// record listing them. `None` after the last epoch number (only a broken or hostile key file
    /// makes one).
    fn new_epoch(&mut self, crypto: &dyn Crypto, now: u64) -> Option<Outgoing> {
        let firm = self.keys.current().firm || self.group_reads(keys::KEY_FILE_VERSION);
        let current = self.current_keys().clone();
        let devices = self.epoch_devices();
        self.start_epoch(crypto, now, current, devices, self.phrase_key(), firm)
    }

    /// Another key for an epoch whose key file names this device and doesn't give it the key, once
    /// no other device gave it for [`MARKER_MIN_MILLIS`]: the file cheated them all. Every device
    /// takes this one's in its place ([`keyring::KeyRing::replaceable`]). To no one the file didn't
    /// name: the group would refuse it.
    fn replace_key(&mut self, crypto: &dyn Crypto, now: u64) -> Option<Outgoing> {
        let waited = self
            .waiting_since
            .is_some_and(|since| self.time_now(now).saturating_sub(since) >= MARKER_MIN_MILLIS);
        if self.leaving || !waited {
            return None;
        }
        let (before, named) = self.keys.replaceable(&self.device_key.public)?;
        let (before, named) = (before.clone(), named.to_vec());
        let mut devices = self.epoch_devices();
        devices.retain(|(_, key)| named.contains(key));
        let phrase = self.phrase_key().filter(|key| named.contains(key));
        self.start_epoch(crypto, now, before, devices, phrase, true)
    }

    /// Starts the epoch after the one of `before`, for `devices` and the recovery phrase `phrase`,
    /// with a key file of version 5 if it is to be `firm`.
    fn start_epoch(
        &mut self,
        crypto: &dyn Crypto,
        now: u64,
        before: EpochKeys,
        devices: Vec<(String, Key)>,
        phrase: Option<Key>,
        firm: bool,
    ) -> Option<Outgoing> {
        let epoch = before.epoch.checked_add(1)?;
        let to: Vec<Key> = devices.iter().map(|(_, key)| *key).chain(phrase).collect();
        let recovery = phrase.map(|key| b64(&key));
        let keys = EpochKeys::generate(crypto, epoch);
        if let Some(removal) = &mut self.removal {
            removal.key = Some(keys.id);
        }
        let bytes = self.epoch_key_file(crypto, &before, &keys, &to, firm);
        // The record of each epoch that this device started and stopped before it could tell: those
        // that let a device in meanwhile wait for it to pass the key on.
        let phrase = self.phrase.as_ref().map(|p| p.public);
        let own = self.device_key.public;
        for (epoch, id, went_to) in self.keys.started_by(|w| w == own || Some(w) == phrase) {
            if self.is_told(epoch, &id) {
                continue;
            }
            let untold = epoch_record_id(epoch);
            let mut fields = vec![began_field(&id)];
            let devices = self.remaining_devices().into_iter();
            let went_to = devices.filter(|(_, key)| went_to.contains(key));
            fields.extend(went_to.map(|(device, _)| member_field(&device)));
            for field in fields {
                self.edit(&untold, Kind::Epoch, &field, json!(true), now);
            }
        }
        let record = epoch_record_id(epoch);
        let began = began_field(&keys.id);
        self.edit(&record, Kind::Epoch, &began, json!(true), now);
        self.edit(&record, Kind::Epoch, EPOCH_RECOVERY, json!(recovery), now);
        for (device, _) in devices {
            let field = member_field(&device);
            self.edit(&record, Kind::Epoch, &field, json!(true), now);
        }
        let mut upload = key_upload(crypto, bytes, &before, epoch);
        upload.key_file = self.own_key_file(crypto, &upload.upload.bytes, &before);
        Some(upload)
    }

    /// What the key file `bytes`, which this device wrote under `before`, says to it.
    fn own_key_file(
        &self,
        crypto: &dyn Crypto,
        bytes: &[u8],
        before: &EpochKeys,
    ) -> Option<KeyFile> {
        keys::read_key_file(crypto, &self.device_key, Some(before), bytes).ok()
    }

    /// The oldest key file of the group that a route made again lacks, if any, as the group is
    /// now: a device that was away goes from its epoch to the current one by them, and restoring
    /// from the phrase starts from one. Not from a device that leaves: it wouldn't be among those
    /// the key file goes to, so the file would only seal the key again ([`keyring::seals_again`]).
    fn put_back(&self, crypto: &dyn Crypto) -> Option<Outgoing> {
        if self.leaving || self.is_removed() {
            return None;
        }
        let (before, keys) = self.keys.off_route()?;
        let to = self.epoch_recipients();
        // As it was: the others know which it is.
        let firm = self.keys.is_firm(&keys.id);
        let bytes = self.epoch_key_file(crypto, before, keys, &to, firm);
        let mut upload = key_upload(crypto, bytes, before, keys.epoch);
        upload.key_file = self.own_key_file(crypto, &upload.upload.bytes, before);
        Some(upload)
    }

    /// A key file sealing a key of the group to the devices this one let in that don't have it,
    /// though they have the one before: another device started the epoch before it knew of them,
    /// or replaced the key their welcome brought. They take it from this device only
    /// ([`Engine::welcomed`]). Not before the epoch's record came, right after its key file: a
    /// device it wasn't sealed to may just have been removed. If none came for a while, the device
    /// that started the epoch stopped before it told, and starts another when it is back.
    ///
    /// And to every device, and the phrase, that a key file names and doesn't give the key: those
    /// take it from any device, since the key file says which one it is.
    fn give_again(&self, crypto: &dyn Crypto, now: u64) -> Option<Outgoing> {
        let mut devices = self.remaining_devices();
        let ours = devices.iter().filter(|(id, _)| {
            let by = self.records.get(id).and_then(|r| r.text(DEVICE_LET_IN_BY));
            by == Some(self.device())
        });
        let ours: BTreeSet<Key> = ours.map(|(_, key)| *key).collect();
        // Not this one itself, which has it by now: a key file that goes to its writer starts an
        // epoch.
        let own = self.device_key.public;
        let others = devices.iter().map(|(_, key)| *key).filter(|k| *k != own);
        let everyone: Vec<Key> = others.chain(self.phrase_key()).collect();
        let abandoned = self.abandoned(now);
        let waits = |epoch: u32, id: &Key, to: &Key| {
            ours.contains(to) && (abandoned || self.is_told(epoch, id))
        };
        // One of an older version can't read the key file of a firm key, though it names it.
        let old = self.records.live().filter(|r| r.kind == Kind::Device);
        let old = old.filter(|r| {
            let reads = r.value(DEVICE_READS).and_then(Value::as_u64);
            reads.is_some_and(|v| v < u64::from(keys::KEY_FILE_VERSION))
        });
        let old: BTreeSet<Key> = old.filter_map(|r| self.public_key_of(r)).collect();
        let lacked = self
            .keys
            .lacked_by(&everyone, waits, |to| !old.contains(to))?;
        let (before, keys) = (lacked.before, lacked.keys);
        devices.retain(|(_, key)| lacked.by.contains(key));
        // Of the newest version whatever the group reads: only these devices need it.
        let own = &self.device_key;
        let bytes = keys::key_file_v4(crypto, before, keys, own, &lacked.by, self.cursor);
        let mut upload = key_upload(crypto, bytes, before, keys.epoch);
        upload.given = Some(Given {
            key: keys.id,
            to: lacked.by,
            devices,
            at: now,
        });
        Some(upload)
    }

    fn snapshot(&mut self, crypto: &dyn Crypto, covers: Seqs, now: u64) -> Outgoing {
        self.records.prune(self.age_from(now));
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
            under: self.current_keys().id,
            key_file: None,
            given: None,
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
        let mut known = outgoing.known;
        match &known {
            Known::Change { seq, .. } => {
                self.seq = self.seq.max(*seq);
                let own = self.device().to_string();
                self.merged_through(&own, *seq);
            }
            Known::Snapshot { .. } => self.snapshot_first = false,
            _ => {}
        }
        // It landed after a key file that replaced the key it is sealed under (its answer came
        // late, or not at all): the others refuse it, so everything goes up again under the
        // new key, once this device has it.
        if known.file_epoch().is_some()
            && self.current_keys().id != outgoing.under
            && self
                .keys
                .retired(&outgoing.under)
                .is_some_and(|at| cursor >= at)
        {
            self.snapshot_first = true;
        }
        if let Some(given) = outgoing.given {
            self.keys.gave(&given.key, given.to);
            // They hold the epoch's key now: removing one of them starts a new epoch.
            if given.key == self.current_keys().id {
                let record = epoch_record_id(self.current_keys().epoch);
                for (device, _) in &given.devices {
                    let field = member_field(device);
                    self.edit(&record, Kind::Epoch, &field, json!(true), given.at);
                }
            }
        }
        if let Some(file) = outgoing.key_file {
            let names_its_writer = file.writer.is_some();
            let id = file.id;
            if self.take_key_file(file, outgoing.under, cursor, None, None) {
                // Everything is written again under the new key.
                self.snapshot_first |= id == Some(self.current_keys().id);
                if names_its_writer {
                    self.goes_to_v3(cursor);
                }
            } else {
                // Another device's landed before it.
                known = Known::Unreadable;
            }
        }
        self.last_upload = self.last_upload.max(cursor);
        // A cursor right after the last one read means nothing came in between.
        if Some(cursor) == self.cursor.checked_add(1) {
            self.cursor = cursor;
        }
        if matches!(known, Known::Change { .. } | Known::Snapshot { .. }) {
            self.sizes.insert(
                outgoing.upload.name.clone(),
                outgoing.upload.bytes.len() as u64,
            );
            self.under
                .insert(outgoing.upload.name.clone(), outgoing.under);
        }
        self.files.insert(outgoing.upload.name, known);
    }

    /// Gives up on the upload: its edits wait for the next one. Only for an upload that won't be
    /// sent again as it is; after a failure the shell can't be sure about (no answer), it sends
    /// [`Engine::next_upload`]'s same upload again, which the route takes only once.
    pub fn upload_failed(&mut self) {
        if let Some(outgoing) = self.outgoing.take() {
            self.pending.merge_all(&outgoing.taken);
        }
    }

    /// The newest read marker of `device` at wall-clock `now`: its file name, what it said, when,
    /// and its epoch. The newest is the one of the latest epoch that says the most was merged,
    /// then the one written last, as far as this device can tell: a marker from a clock that ran
    /// ahead isn't newer for it. This device's own says no more than it has merged: any other in
    /// its name isn't its, and one of a later epoch than the current one was written under a key
    /// that the group turned out not to go by.
    fn last_marker(&self, device: &str, now: u64) -> Option<(&String, &Seqs, u64, u32)> {
        let own = device == self.device();
        let current = self.current_keys().epoch;
        let merged_here = |seqs: &Seqs| {
            seqs.iter()
                .all(|(d, &n)| self.merged.get(d).is_some_and(|&m| n <= m))
        };
        let written = |name: &str, time: u64| {
            if !own {
                self.written_by(name, time)
            } else if ahead_of(time, now) {
                0
            } else {
                time
            }
        };
        self.files
            .iter()
            .filter_map(|(name, k)| match k {
                Known::Marker {
                    device: d,
                    merged,
                    time,
                    epoch,
                } if d == device && (!own || (*epoch <= current && merged_here(merged))) => {
                    Some((name, merged, *time, *epoch))
                }
                _ => None,
            })
            .max_by_key(|(name, merged, time, epoch)| {
                (*epoch, total(merged), written(name, *time), *name)
            })
    }

    fn marker_due(&self, now: u64) -> bool {
        match self.last_marker(self.device(), now) {
            None => true,
            Some((_, merged, time, epoch)) => {
                let age = now.saturating_sub(time);
                epoch < self.current_keys().epoch
                    // Written while this device's clock ran ahead: others go by it until the next.
                    || ahead_of(time, now)
                    || age >= MARKER_MAX_MILLIS
                    || (*merged != self.covers() && age >= MARKER_MIN_MILLIS)
            }
        }
    }

    /// When a snapshot or read marker was written, as far as this device can tell: the time it
    /// says, but no later than when this device first read it, so a clock that runs fast doesn't
    /// keep a device active.
    fn written_by(&self, name: &str, time: u64) -> u64 {
        self.seen.get(name).map_or(time, |&seen| seen.min(time))
    }

    /// Since when this device knows of a snapshot: when it first read it (its own: when it
    /// wrote it, its clock being its own). The hour before deleting what a snapshot covers goes
    /// by this, never by the writer's clock alone, so a slow one doesn't delete what others
    /// listed a moment ago.
    fn seen_at(&self, name: &str, time: u64) -> u64 {
        self.seen.get(name).copied().unwrap_or(time)
    }

    /// The newest read marker of each device other than this one: what it merged, when
    /// ([`Engine::written_by`]), and in which epoch.
    fn others_markers(&self) -> BTreeMap<&str, (&Seqs, u64, u32)> {
        let mut out: BTreeMap<&str, (&Seqs, u64, u32)> = BTreeMap::new();
        for (name, known) in &self.files {
            if let Known::Marker {
                device,
                merged,
                time,
                epoch,
            } = known
            {
                let time = &self.written_by(name, *time);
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

    /// Whether the file `name` of `epoch` is under a key that the group moved on from: of an older
    /// epoch, or of the current one's that another replaced.
    fn is_behind(&self, name: &str, epoch: u32) -> bool {
        let current = self.current_keys();
        let replaced = || self.under.get(name).is_some_and(|key| *key != current.id);
        epoch < current.epoch || (epoch == current.epoch && replaced())
    }

    /// The snapshots on the route, but for those of a later epoch than the current one, which the
    /// group doesn't go by: file name, what each covers, when, and its epoch, oldest
    /// first: by epoch, then by how much they cover, then by time and name. Not by time first: a
    /// snapshot from a clock that ran ahead isn't newer for it.
    fn snapshots(&self) -> Vec<(&String, &Seqs, u64, bool)> {
        let current = self.current_keys().epoch;
        let mut out: Vec<_> = self
            .files
            .iter()
            .filter_map(|(name, k)| match k {
                Known::Snapshot {
                    covers,
                    time,
                    epoch,
                    ..
                } if *epoch <= current => {
                    Some((name, covers, *time, !self.is_behind(name, *epoch), *epoch))
                }
                _ => None,
            })
            .collect();
        out.sort_by_key(|&(name, covers, time, in_use, epoch)| {
            (epoch, in_use, total(covers), time, name)
        });
        let known = out.into_iter();
        known
            .map(|(name, covers, time, in_use, _)| (name, covers, time, in_use))
            .collect()
    }

    /// The newest snapshot on the route ([`Engine::snapshots`]' order).
    fn newest_snapshot(&self) -> Option<(&String, &Seqs, u64, bool)> {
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
                    .is_some_and(|r| r.is_deleted() || self.has_left(r))
            })
            .map(|(_, (merged, _, epoch))| (merged, epoch))
            .collect()
    }

    /// The covers of a snapshot due: what this device merged, once the change files it merged
    /// that the newest snapshot doesn't cover are worth a copy of everything. It waits for no
    /// other device: one that hasn't merged them reads the snapshot instead. Whoever has only the
    /// new key of an epoch (the recovery phrase) reads nothing older, so everything must be in a
    /// snapshot of it: the device that started the epoch writes one at once, and so does one whose
    /// own file landed as another device started it. Should they never come to it, any
    /// device does, a while after ([`MARKER_MIN_MILLIS`]).
    fn snapshot_due(&self, now: u64) -> Option<Seqs> {
        let covers = self.covers();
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
        let has_one = newest.is_some_and(|(_, _, _, in_use)| in_use);
        let current = self.keys.current();
        let phrase = [self.recovery_key(), self.phrase.as_ref().map(|p| p.public)];
        let by_this_device =
            |writer: Key| writer == self.device_key.public || phrase.contains(&Some(writer));
        let waited = self.abandoned(now);
        let none_yet = !has_one
            && current.on_route()
            && (waited || current.writer.is_some_and(by_this_device));
        // Under an older key, with something that the newest snapshot, under this one, lacks.
        let lacks = |device: &str, seq: u64| {
            covered(&covers, device, seq) && !in_snapshot.is_some_and(|s| covered(s, device, seq))
        };
        let left_behind = has_one
            && self.files.iter().any(|(name, known)| match known {
                Known::Change {
                    device,
                    seq,
                    epoch: e,
                } => {
                    let behind = self.is_behind(name, *e);
                    behind && (waited || device == self.device()) && lacks(device, *seq)
                }
                Known::Snapshot {
                    device,
                    covers,
                    epoch: e,
                    ..
                } => {
                    let theirs = || covers.iter().any(|(d, &seq)| lacks(d, seq));
                    let behind = self.is_behind(name, *e);
                    behind && (waited || device == self.device()) && theirs()
                }
                _ => false,
            });
        let due = none_yet
            || left_behind
            || ready.len() >= SNAPSHOT_AFTER_FILES_ANY_SIZE
            || (ready.len() >= SNAPSHOT_AFTER_FILES
                && ready_bytes.saturating_mul(2) >= snapshot_bytes);
        due.then_some(covers)
    }

    /// Files to delete at wall-clock `now`: once a snapshot is an hour old, the change files it
    /// covers and the older snapshots within it (the newest such snapshot is used, so newer
    /// snapshots since don't hold this back); once every active device writes in the current
    /// epoch and a snapshot of it is up, the files of older epochs (their change files and
    /// snapshots once the newest snapshot covers them; never key files, which chain the epochs
    /// together, nor the last read marker of a device in the group, which says when it was last
    /// there); and this device's own superseded read markers.
    pub fn deletions(&self, now: u64) -> Vec<String> {
        let mut out: Vec<String> = Vec::new();
        if self.away.is_some() {
            return out;
        }
        let epoch = self.current_keys().epoch;
        let covered =
            |covers: &Seqs, device: &str, seq: u64| covers.get(device).is_some_and(|&c| seq <= c);
        let snapshots = self.snapshots();
        let aged = snapshots.iter().rposition(|(name, _, time, _)| {
            self.seen_at(name, *time)
                .saturating_add(SNAPSHOT_GRACE_MILLIS)
                <= now
        });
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
        let moved_on = newest.is_some_and(|(_, _, _, in_use)| *in_use)
            && self
                .last_marker(self.device(), now)
                .is_some_and(|m| m.3 == epoch)
            && self.active_markers(now).iter().all(|(_, e)| *e == epoch);
        let in_group = |device: &str| {
            let record = self.records.get(device);
            record.is_some_and(|r| !r.is_deleted() && !self.has_left(r))
        };
        if let (true, Some((_, covers, _, _))) = (moved_on, newest) {
            let within = |seqs: &Seqs| seqs.iter().all(|(d, &n)| covered(covers, d, n));
            for (name, known) in &self.files {
                let old = match known {
                    // A late change file of an older epoch waits for a snapshot to cover it.
                    Known::Change {
                        device,
                        seq,
                        epoch: e,
                    } => self.is_behind(name, *e) && covered(covers, device, *seq),
                    // So does a snapshot with something the newest doesn't have: one written
                    // under the old epoch as the new one began may be all that is left of it.
                    Known::Snapshot {
                        covers: older,
                        epoch: e,
                        ..
                    } => self.is_behind(name, *e) && within(older),
                    Known::Marker {
                        device, epoch: e, ..
                    } => {
                        let is_last = self
                            .last_marker(device, now)
                            .is_some_and(|(last, ..)| last == name);
                        *e < epoch && !(is_last && in_group(device))
                    }
                    Known::Refused => true,
                    Known::Keys { .. } | Known::Unreadable => false,
                };
                if old && !out.contains(name) {
                    out.push(name.clone());
                }
            }
            // Key files stay: each authenticates the next, so a device that was away for long
            // still finds the whole chain from its epoch to the current one.
        }
        if let Some((latest, _, _, _)) = self.last_marker(self.device(), now) {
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

    /// When this device wrote the newest snapshot or read marker of its own that it knows of, on
    /// its own clock.
    fn own_newest_file(&self) -> Option<u64> {
        self.files
            .values()
            .filter_map(|k| match k {
                Known::Snapshot { device, time, .. } | Known::Marker { device, time, .. }
                    if device == self.device() =>
                {
                    Some(*time)
                }
                _ => None,
            })
            .max()
    }

    /// When this device last read the route through (wall clock): what [`Engine::came_back`]
    /// goes by.
    pub fn read_at(&self) -> Option<u64> {
        self.read_at
    }

    /// A file was deleted (or was already gone).
    pub fn deleted(&mut self, name: &str) {
        self.files.remove(name);
        self.sizes.remove(name);
        self.under.remove(name);
        self.seen.remove(name);
        self.junk.remove(name);
    }

    /// The files that open for no device, as far as this one can tell: it read each in several
    /// checks ([`READ_TRIES`]), it has the group's keys up to the current epoch's, and none came
    /// for a later one. A device that breaks the rules can fill the group with them, so they go
    /// when there is no room left; till then they do no harm, and one may yet turn out to open.
    pub fn junk(&self) -> Vec<String> {
        if !self.has_read_all() {
            return Vec::new();
        }
        self.junk.iter().cloned().collect()
    }

    /// The route lost this group's files (the sync store answered `no_group`, or the folder is
    /// empty): read it again from the start, and upload a snapshot of everything first.
    pub fn route_lost(&mut self) {
        self.reread();
        // The old route's cursors mean nothing on the new one: a replaced key stays replaced.
        self.keys.route_lost();
        self.waiting_since = None;
        self.strange = None;
        self.heard.clear();
        self.v3_at = self.v3_at.map(|_| 0);
        self.last_upload = 0;
        self.known_at = self.known().map(|_| 0);
        self.known_under.clear();
        // Whoever made the group again may have let in a token taken off the old one.
        self.swept.clear();
        self.sweep_after = None;
        self.snapshot_first = true;
    }

    /// A device that hasn't read the route for longer than the group keeps deletes (Tombstones,
    /// docs/design.md §8.4), at wall-clock `now`, before it reads: the group may have forgotten
    /// deletes it missed, which its records would bring back. It reads the route from the start,
    /// beside its own records, which its platform goes on with meanwhile; once it has read
    /// everything, it takes the group's in place of its own ([`Engine::read_through`]). Returns
    /// whether it was away so.
    pub fn came_back(&mut self, now: u64) -> bool {
        let away = self
            .read_at
            .is_some_and(|at| self.age_from(now).saturating_sub(at) > TOMBSTONE_MILLIS);
        if !away || self.away.is_some() {
            return false;
        }
        self.away = Some(RecordSet::new());
        self.reread();
        true
    }

    /// Whether this device is back after over a year and hasn't read the whole group yet.
    pub fn is_away(&self) -> bool {
        self.away.is_some()
    }

    /// Whether another device let this one in ([`Engine::welcomed`]), rather than it starting or
    /// restoring the group.
    pub fn was_let_in(&self) -> bool {
        self.known().is_none() || self.admitter.is_some()
    }

    /// After reading everything when back from away ([`Engine::came_back`]): the group's records
    /// take the place of this device's. It keeps the records it made since it last read (every
    /// field of which it set since) and its edits to those the group still has; its edits to
    /// others go. Not while the group has no records at all: it was just made again, by a device
    /// whose snapshot isn't up yet, and this one waits for it. Returns whether it did.
    fn settle_after_away(&mut self) -> bool {
        let Some(group) = self.away.take_if(|group| !group.is_empty()) else {
            return false;
        };
        let mut made: BTreeSet<&str> = BTreeSet::new();
        let mut kept = RecordSet::new();
        for p in self.pending.records() {
            let whole = self
                .records
                .get(&p.id)
                .is_none_or(|r| r.fields.keys().all(|f| p.fields.contains_key(f)));
            if whole {
                made.insert(&p.id);
            }
            if whole || group.get(&p.id).is_some() {
                kept.merge(p);
            }
        }
        // A profile the group has no record of is this device's own, with everything in it.
        let own: BTreeSet<String> = self
            .records
            .records()
            .filter(|r| r.kind == Kind::Profile && group.get(&r.id).is_none())
            .map(|r| r.id.clone())
            .collect();
        for r in self.records.records() {
            let ours = made.contains(r.id.as_str())
                || profiles::frozen(&self.records, &own, &r.id, |f| r.value(f).cloned());
            if !ours {
                self.before_away.merge(&where_it_was(r));
            }
        }
        self.records = group;
        self.records.merge_all(&kept);
        self.pending = kept;
        // The platform's trees no longer went up as the records have them.
        self.forget_bases();
        self.replaced_after_away = true;
        true
    }

    /// Whether this device took the group's records in place of its own, after being away for
    /// over a year ([`Engine::came_back`]), and the shell hasn't noted it yet: it replaces what
    /// its models have with the records before it mirrors them again.
    pub fn replaced_after_away(&self) -> bool {
        self.replaced_after_away
    }

    /// The shell has it on disk that its models take the group's copy
    /// ([`Engine::replaced_after_away`]). Returns whether that changed anything, to save.
    pub fn replacement_noted(&mut self) -> bool {
        std::mem::take(&mut self.replaced_after_away)
    }

    /// Reads the route from the start.
    fn reread(&mut self) {
        self.upload_failed();
        self.cursor = 0;
        self.files.clear();
        self.junk.clear();
        self.sizes.clear();
        self.under.clear();
        self.retrying.clear();
        self.locked.clear();
        self.held_at = None;
        self.early = None;
        self.gave_up = false;
        self.read_unreadable = false;
        self.seen.clear();
        if let Some(group) = self.away.as_mut() {
            *group = RecordSet::new();
        }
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
        let missed: serde_json::Map<String, Value> = self
            .missed
            .iter()
            .map(|(device, missed)| (device.clone(), json!(missed)))
            .collect();
        let mut saved = json!({
            "version": 1,
            "device": self.device(),
            "clock": stamp_json(&self.clock.last()),
            "records": records(&self.records),
            "pending": records(&pending),
            "seq": self.seq,
            "cursor": self.cursor,
            "last_upload": self.last_upload,
            "keys": self.keys.save(),
            "files": files,
            "sizes": self.sizes,
            "retrying": self.retrying,
            "read_unreadable": self.read_unreadable,
            "seen": self.seen,
            "read_at": self.read_at,
            "away": self.away.as_ref().map(records),
            "before_away": records(&self.before_away),
            "replaced_after_away": self.replaced_after_away,
            "admitter": self.admitter.map(|k| b64(&k)),
            "known_at": self.known_at,
            "known_under": self.known_under.iter().map(|(id, at)| json!([b64(id), at])).collect::<Vec<_>>(),
            "waiting_since": self.waiting_since,
            "v3_at": self.v3_at,
            "merged": seqs_json(&self.merged),
            "missed": missed,
            "device_keys": self.device_keys,
            "device_tokens": self.device_tokens,
            "vouched": self.vouched,
            "unsure": self.unsure,
            "phrase_tokens": self.phrase_tokens,
            "phrase_made": self.phrase_made,
            "junk": self.junk,
            "removal": self.removal.as_ref().map(|r| json!({"key": r.key.map(|k| b64(&k))})),
            "in_use_since": self.in_use_since.map(|(id, since)| json!([b64(&id), since])),
            "leaving": self.leaving,
            "snapshot_first": self.snapshot_first,
            "swept": self.swept,
            "sweep_after": self.sweep_after,
            "bases": bases_json(&self.settled),
            "mirrors": bases_json(&self.sent),
            "told": self.told.as_ref().map(Told::save),
        });
        saved["under"] = keys_json(&self.under);
        saved["made_here"] = self.made_here.save();
        let letting_in = self.quit_letting_in.iter().chain(&self.letting_in);
        let letting_in: Vec<Value> = letting_in.map(Admitted::save).collect();
        let strange = self.strange.map(|s| [s.since, s.last, s.cursor]);
        saved["strange"] = json!(strange);
        saved["heard"] = json!(self.heard);
        saved["known_since"] = json!(self.known_since);
        saved["reads"] = json!(self.reads());
        saved["letting_in"] = json!(letting_in);
        saved.to_string()
    }

    /// An engine from [`Engine::save`]'s state and the keys from the keychain.
    pub fn load(
        saved: &str,
        device_key: DeviceKey,
        keys: Vec<EpochKeys>,
    ) -> Result<Engine, LoadError> {
        let bad = |what: &str| LoadError(what.to_string());
        let saved_key = |v: &Value| v.as_str().and_then(key_from);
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
        // What state saved before the engine kept it lacks is empty or none.
        macro_rules! saved {
            ($name:literal) => {
                match v.get($name) {
                    None => Default::default(),
                    Some(m) => serde_json::from_value(m.clone()).map_err(|_| bad($name))?,
                }
            };
        }
        // Missing in state saved before the engine kept them. It kept `mirrors` before the shells
        // reported what they applied, so those may lack what came from elsewhere: each platform
        // meets the group again, deleting nothing, and only what it changed since goes up.
        let mirrors = parse_bases(v.get("bases")).ok_or_else(|| bad("bases"))?;
        let sent = parse_bases(v.get("mirrors")).ok_or_else(|| bad("mirrors"))?;
        let seq = v["seq"].as_u64().ok_or_else(|| bad("seq"))?;
        let seq = seq.min(file::MAX_SEQ);
        let cursor = v["cursor"].as_u64().ok_or_else(|| bad("cursor"))?;
        let (ring, origins) = match v.get("keys") {
            // State saved before the ring was: the keys' origins, or nothing of them.
            None => (KeyRing::load_origins(None, keys, cursor), true),
            Some(Value::Array(origins)) => {
                (KeyRing::load_origins(Some(origins), keys, cursor), true)
            }
            Some(ring) => (KeyRing::load(ring, keys), false),
        };
        let ring = ring.ok_or_else(|| bad("keys"))?;
        let mut engine = Engine {
            clock: Clock::resume(device, &clock),
            device_key,
            // The keys it had then say whether the group's key files name their writers.
            v3_at: match origins {
                true => ring.first_named(),
                false => saved!("v3_at"),
            },
            keys: ring,
            records: merged_records,
            pending,
            outgoing: None,
            seq,
            cursor,
            last_upload: saved!("last_upload"),
            files,
            sizes: saved!("sizes"),
            under: match v.get("under") {
                None => BTreeMap::new(),
                Some(saved) => saved_keys(saved).ok_or_else(|| bad("under"))?,
            },
            retrying: saved!("retrying"),
            held_at: None,
            locked: BTreeMap::new(),
            early: None,
            gave_up: false,
            read_unreadable: saved!("read_unreadable"),
            // Without them, the writers' times.
            seen: saved!("seen"),
            read_at: saved!("read_at"),
            away: match v.get("away") {
                None | Some(Value::Null) => None,
                Some(_) => Some(records("away")?),
            },
            before_away: match v.get("before_away") {
                None => RecordSet::new(),
                Some(_) => records("before_away")?,
            },
            replaced_after_away: saved!("replaced_after_away"),
            store_time: None,
            admitter: match v.get("admitter") {
                None | Some(Value::Null) => None,
                Some(k) => Some(saved_key(k).ok_or_else(|| bad("admitter"))?),
            },
            // Without it, the group knows of this device.
            known_under: match v.get("known_under") {
                None => BTreeMap::new(),
                Some(saved) => known_under(saved).ok_or_else(|| bad("known_under"))?,
            },
            // State saved before the engine kept it doesn't say: for long.
            known_since: match v.get("known_since") {
                None => Some(0),
                Some(_) => saved!("known_since"),
            },
            known_at: match v.get("known_at") {
                None => Some(0),
                Some(_) => saved!("known_at"),
            },
            waiting_since: saved!("waiting_since"),
            phrase: None,
            merged: saved_seqs(&v["merged"]).ok_or_else(|| bad("merged"))?,
            missed: saved!("missed"),
            // Without them, what the records have now.
            device_keys: saved!("device_keys"),
            device_tokens: saved!("device_tokens"),
            vouched: saved!("vouched"),
            unsure: saved!("unsure"),
            phrase_tokens: saved!("phrase_tokens"),
            phrase_made: saved!("phrase_made"),
            junk: saved!("junk"),
            removal: match v.get("removal") {
                None | Some(Value::Null) => None,
                Some(removal) => Some(Removal {
                    key: match &removal["key"] {
                        Value::Null => None,
                        key => Some(saved_key(key).ok_or_else(|| bad("removal"))?),
                    },
                }),
            },
            in_use_since: match v.get("in_use_since") {
                None | Some(Value::Null) => None,
                Some(saved) => Some(
                    saved_key(&saved[0])
                        .zip(saved[1].as_u64())
                        .ok_or_else(|| bad("in_use_since"))?,
                ),
            },
            leaving: saved!("leaving"),
            snapshot_first: v["snapshot_first"]
                .as_bool()
                .ok_or_else(|| bad("snapshot_first"))?,
            // Without them, no removed device's tokens are known to be gone, so the next check
            // keeps only the group's.
            swept: saved!("swept"),
            sweeping: BTreeSet::new(),
            sweep_after: saved!("sweep_after"),
            settled: mirrors.clone(),
            settling: mirrors.clone(),
            mirrors,
            sent,
            reported: BTreeSet::new(),
            told: match v.get("told") {
                None | Some(Value::Null) => None,
                Some(told) => Some(Told::load(told).ok_or_else(|| bad("told"))?),
            },
            // State saved before the engine kept it doesn't say.
            heard: match v.get("heard") {
                None => BTreeMap::new(),
                Some(heard) => serde_json::from_value(heard.clone()).map_err(|_| bad("heard"))?,
            },
            strange: match v.get("strange") {
                None | Some(Value::Null) => None,
                Some(saved) => Some(Strange::load(saved).ok_or_else(|| bad("strange"))?),
            },
            #[cfg(test)]
            reads: v["reads"].as_u64().map_or(READS_FILE_VERSION, |v| v as u8),
            letting_in: None,
            quit_letting_in: match v.get("letting_in") {
                None | Some(Value::Null) => Vec::new(),
                Some(Value::Array(all)) => {
                    let all = all.iter().map(Admitted::load).collect::<Option<_>>();
                    all.ok_or_else(|| bad("letting_in"))?
                }
                // One, in state saved before it kept them all.
                Some(new) => vec![Admitted::load(new).ok_or_else(|| bad("letting_in"))?],
            },
            made_here: match v.get("made_here") {
                None => Told::default(),
                Some(made) => Told::load(made).ok_or_else(|| bad("made_here"))?,
            },
        };
        // Missing in state saved before the engine kept it: when it last wrote a snapshot or a
        // read marker, which it does after reading, so a device away for over a year when it
        // updated is still taken for away.
        if v.get("read_at").is_none() {
            engine.read_at = engine.own_newest_file();
        }
        // What a version that took them has of the records of epochs that hadn't begun: whoever
        // wrote that made it up, but for one this device was starting.
        let newest = engine.current_keys().epoch;
        let early = |id: &str| epoch_of(id).is_some_and(|of| of > newest);
        let early = engine.records.records().filter(|r| early(&r.id));
        let made_up = early.filter(|r| engine.pending.get(&r.id).is_none());
        let made_up = made_up.map(|r| r.id.clone()).collect();
        engine.records.drop_records(&made_up);
        engine.note_devices();
        // What the version that saved it couldn't read, this one may.
        let read = v["reads"].as_u64().unwrap_or(0);
        engine.read_unreadable |=
            read < u64::from(engine.reads()) && engine.files.values().any(left_alone);
        // State saved before the engine kept them: it goes on with the devices it knew.
        if v.get("vouched").is_none() {
            engine.vouched = engine.device_keys.keys().cloned().collect();
        }
        // State saved before the engine kept it: what the group had by then is no news.
        if v.get("told").is_none() && engine.read_at.is_some() {
            engine.told = Some(engine.all_there_is());
        }
        Ok(engine)
    }
}

/// Of record `r`, its kind (an older tab kind's as [`Engine::convert_tabs`] turns it) and the
/// fields that say which mirror it is in ([`Engine::before_away`]).
fn where_it_was(r: &Record) -> Record {
    let old = super::tabs::OLD_KINDS.iter().find(|(k, _, _)| *k == r.kind);
    let mut out = Record::new(&r.id, old.map_or(&r.kind, |(_, kind, _)| kind).clone());
    for field in [profiles::PROFILE, profiles::SPACE, super::tabs::PINNED] {
        if let Some(f) = r.fields.get(field) {
            out.fields.insert(field.to_string(), f.clone());
        }
    }
    if let (Some((_, _, pinned)), Some(stamp)) = (old, r.newest_stamp()) {
        out.set(super::tabs::PINNED, json!(pinned), stamp.clone());
    }
    out
}

/// The upload of a key file of `epoch` that is authentic under `before`'s key.
fn key_upload(crypto: &dyn Crypto, bytes: Vec<u8>, before: &EpochKeys, epoch: u32) -> Outgoing {
    Outgoing {
        upload: Upload {
            name: new_file_name(crypto),
            kind: UploadKind::Keys,
            bytes,
        },
        known: Known::Keys { epoch },
        taken: RecordSet::new(),
        under: before.id,
        key_file: None,
        given: None,
    }
}

/// How many change files `seqs` counts in all: how much a snapshot covers or a marker merged.
fn total(seqs: &Seqs) -> u64 {
    seqs.values().fold(0, |sum, &n| sum.saturating_add(n))
}

/// The id a mirror's name (`kinds|field|value`) scopes it to: its scope's value, or the first of
/// several (a space's tabs: `["<space id>", true]`).
fn mirror_scope_id(name: &str) -> Option<String> {
    let value: Value = serde_json::from_str(name.rsplit_once('|')?.1).ok()?;
    match value {
        Value::String(id) => Some(id),
        Value::Array(values) => values.first()?.as_str().map(str::to_string),
        _ => None,
    }
}

/// Gives the bases of the older tabs' mirrors in `bases` to the tab records' mirrors. Returns
/// whether there were any.
fn convert_tabs_bases(bases: &mut Bases) -> bool {
    let names: Vec<String> = bases.keys().cloned().collect();
    let mut converted = false;
    for name in names {
        let Some((pinned, space)) = old_tabs_mirror(&name) else {
            continue;
        };
        let mut nodes = bases.remove(&name).unwrap_or_default();
        for node in Arc::make_mut(&mut nodes) {
            if let Some((_, kind, _)) = super::tabs::OLD_KINDS
                .iter()
                .find(|(k, _, _)| *k == node.kind)
            {
                node.kind = kind.clone();
            }
            node.fields
                .insert(super::tabs::PINNED.to_string(), json!(pinned));
        }
        let new = format!(
            "tab,tab_group|{}|{}",
            super::tabs::SCOPE_FIELDS,
            super::tabs::scope_value(&space, pinned)
        );
        bases.insert(new, nodes);
        converted = true;
    }
    converted
}

/// Whether `name` is the mirror of a space's pinned or today tabs in the older kinds, as the shells
/// named it (`kinds|space|"<space id>"`): whether they were pinned, and the space.
fn old_tabs_mirror(name: &str) -> Option<(bool, String)> {
    let (kinds, rest) = name.split_once('|')?;
    let pinned = match kinds {
        "pinned_tab,pinned_group" => true,
        "today_tab,today_group" => false,
        _ => return None,
    };
    let value = rest.strip_prefix("space|")?;
    let space: String = serde_json::from_str(value).ok()?;
    Some((pinned, space))
}

/// Whether `records` carry the device record of `device`.
fn carries_device(records: &RecordSet, device: &str) -> bool {
    records.get(device).is_some_and(|r| r.kind == Kind::Device)
}

/// Bases as the saved state has them, by mirror name.
fn bases_json(bases: &Bases) -> serde_json::Map<String, Value> {
    bases
        .iter()
        .map(|(name, nodes)| {
            let nodes = serde_json::from_str(&mirror::nodes_to_json(nodes))
                .expect("nodes_to_json writes JSON");
            (name.clone(), nodes)
        })
        .collect()
}

/// Reads [`bases_json`]'s format, none when missing.
fn parse_bases(v: Option<&Value>) -> Option<Bases> {
    let Some(bases) = v else {
        return Some(Bases::new());
    };
    bases
        .as_object()?
        .iter()
        .map(|(name, nodes)| {
            let nodes = mirror::nodes_from_json(&nodes.to_string())?;
            Some((name.clone(), Arc::new(nodes)))
        })
        .collect()
}

/// [`file::parse_seqs`] for saved state, which may have a number from before those past
/// [`file::MAX_SEQ`] were refused: it is cut to that, so the state still loads.
fn saved_seqs(v: &Value) -> Option<Seqs> {
    v.as_object()?
        .iter()
        .map(|(device, n)| Some((device.clone(), n.as_u64()?.min(file::MAX_SEQ))))
        .collect()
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
    let seqs = |name: &str| saved_seqs(&v[name]);
    let epoch = || u32::try_from(v["epoch"].as_u64()?).ok();
    Some(match v["type"].as_str()? {
        "change" => Known::Change {
            device: device()?,
            seq: v["seq"].as_u64()?.min(file::MAX_SEQ),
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

/// Whether a file was left alone, whose key may still come or turn out to be in use.
fn left_alone(known: &Known) -> bool {
    matches!(known, Known::Unreadable | Known::Refused)
}

/// `Engine::under` as saved.
fn keys_json(keys: &BTreeMap<String, Key>) -> Value {
    let named = keys
        .iter()
        .map(|(name, key)| (name.clone(), json!(b64(key))));
    Value::Object(named.collect())
}

fn saved_keys(v: &Value) -> Option<BTreeMap<String, Key>> {
    let named = v.as_object()?.iter();
    named
        .map(|(name, key)| Some((name.clone(), key_from(key.as_str()?)?)))
        .collect()
}

/// `Engine::known_under` as saved: pairs of a key's id and a cursor.
fn known_under(saved: &Value) -> Option<BTreeMap<Key, u64>> {
    let pair = |v: &Value| Some((key_from(v[0].as_str()?)?, v[1].as_u64()?));
    saved.as_array()?.iter().map(pair).collect()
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
            self.read(c, e, now);
            self.write(c, e, now)
        }

        /// What a device reads in a check, and what each file meant.
        fn read(&mut self, c: &FakeCrypto, e: &mut Engine, now: u64) -> Vec<Received> {
            e.came_back(now);
            e.start_reading();
            let after = e.cursor();
            let listed: Vec<_> = self
                .files
                .iter()
                .filter(|(f, _)| f.cursor > after)
                .cloned()
                .collect();
            let mut out = Vec::new();
            for (entry, bytes) in listed {
                if e.listed(&entry) {
                    out.push(e.received(c, &entry, &bytes, now));
                }
            }
            out
        }

        /// What a device uploads and deletes in a check, after reading.
        fn write(&mut self, c: &FakeCrypto, e: &mut Engine, now: u64) -> Vec<UploadKind> {
            let mut kinds = Vec::new();
            while let Some(upload) = e.next_upload(c, now) {
                let cursor = self.put(&upload.name, upload.bytes);
                e.uploaded(cursor);
                kinds.push(upload.kind);
                assert!(kinds.len() < 100, "a check that never ends: {kinds:?}");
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

    /// A device that founded a group whose key files are of version 4, or was there when it had
    /// its first key, and reads no newer ones.
    fn device(c: &FakeCrypto, name: &str) -> Engine {
        device_with(c, name, DeviceKey::generate(c))
    }

    fn device_with(c: &FakeCrypto, name: &str, key: DeviceKey) -> Engine {
        let mut e = Engine::new(name, key, group(c));
        e.keys = KeyRing::welcomed(vec![GroupKey::new(group(c))]).unwrap();
        e.reads = keys::KEY_FILE_V4;
        e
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
    fn a_snapshot_waits_for_no_other_device() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (device(&c, "a"), device(&c, "b"));
        route.sync(&c, &mut b, T0);
        changes(&c, &mut route, &mut a, SNAPSHOT_AFTER_FILES - 1, T0);
        assert!(!a
            .files()
            .values()
            .any(|k| matches!(k, Known::Snapshot { .. })));
        // The last change file it needs: a snapshot, though b merged none of them.
        a.edit("last", Kind::Bookmark, "title", json!("last"), T0);
        let kinds = route.sync(&c, &mut a, T0);
        assert_eq!(kinds, [UploadKind::Change, UploadKind::Snapshot]);
        // b reads it all: no second snapshot.
        assert!(!route
            .sync(&c, &mut b, T0 + 22 * MIN)
            .contains(&UploadKind::Snapshot));
        assert!(!route
            .sync(&c, &mut a, T0 + 23 * MIN)
            .contains(&UploadKind::Snapshot));
        assert_eq!(change_files_of(&b, "a"), SNAPSHOT_AFTER_FILES);

        // An hour after it read the snapshot, the covered change files go, on whichever device
        // checks.
        route.sync(&c, &mut b, T0 + 22 * MIN + SNAPSHOT_GRACE_MILLIS - 1);
        assert_eq!(change_files_of(&b, "a"), SNAPSHOT_AFTER_FILES);
        route.sync(&c, &mut b, T0 + 22 * MIN + SNAPSHOT_GRACE_MILLIS);
        assert_eq!(change_files_of(&b, "a"), 0);
        let left = route.names().len();
        assert!(left <= 4, "{left} files left: a snapshot and markers");

        // A new device reads it all from the snapshot.
        let mut c3 = device(&c, "c");
        route.sync(&c, &mut c3, T0 + 8 * DAY);
        for i in 0..SNAPSHOT_AFTER_FILES - 1 {
            assert!(c3.records().get(&format!("a{i}")).is_some(), "a{i}");
        }
        assert!(c3.records().get("last").is_some());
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
        let mut a = device_with(&c, "a", a_key.clone());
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
        // A key this device doesn't have yet may come: read again at the next checks first.
        for _ in 0..READ_TRIES {
            a.start_reading();
            assert!(a.listed(&entry("future", 2)));
            assert_eq!(
                a.received(&c, &entry("future", 2), &unknown_epoch, T0),
                Received::Unreadable(FileError::Epoch(5))
            );
        }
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
    fn a_file_that_doesnt_open_is_read_again_and_no_snapshot_claims_it() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (device(&c, "a"), device(&c, "b"));
        changes(&c, &mut route, &mut a, 3, T0);
        // a's second change file comes broken, as a download changed on the way would.
        let at = route
            .files
            .iter()
            .position(|(e, _)| matches!(a.files().get(&e.name), Some(Known::Change { seq: 2, .. })))
            .unwrap();
        let good = route.files[at].1.clone();
        let last = route.files[at].1.len() - 1;
        route.files[at].1[last] ^= 1;
        route.sync(&c, &mut b, T0 + 1);
        // What comes after it is read, but no snapshot or marker claims more than was.
        assert!(b.records().get("a2").is_some());
        assert_eq!(b.covers().get("a"), Some(&1));
        assert!(b.files().values().any(|k| matches!(k,
            Known::Marker { device, merged, .. } if device == "b" && merged.get("a") == Some(&1))));
        assert!(b.cursor() < route.files[at].0.cursor);
        assert!(!b.has_read_all() && b.reads_again());
        // The next check reads it again, and only it.
        route.files[at].1 = good;
        assert_eq!(route.read(&c, &mut b, T0 + 2), [Received::Changed]);
        assert_eq!(b.covers().get("a"), Some(&3));
        assert!(b.records().get("a1").is_some());
        route.write(&c, &mut b, T0 + 2);
        assert!(b.has_read_all() && !b.reads_again());

        // One that never opens is given up on after a few checks: the group's other devices may
        // still delete it only for a snapshot that has it.
        let mut d = device(&c, "d");
        route.files[at].1[last] ^= 1;
        for i in 1..=READ_TRIES {
            assert!(!d.has_read_all() || i == 1, "check {i}");
            route.sync(&c, &mut d, T0 + 2 + u64::from(i));
        }
        let name = route.files[at].0.name.clone();
        assert_eq!(d.files().get(&name), Some(&Known::Unreadable));
        assert!(d.has_read_all());
        assert_eq!(d.covers().get("a"), Some(&1));
        // Saved and loaded, a file being read again stays so.
        let mut e = device(&c, "e");
        route.sync(&c, &mut e, T0 + 11);
        let mut e = Engine::load(&e.save(), e.device_key().clone(), e.all_keys()).unwrap();
        for i in 1..READ_TRIES {
            assert_eq!(e.files().get(&name), None, "check {i}");
            route.sync(&c, &mut e, T0 + 12 + u64::from(i));
        }
        assert_eq!(e.files().get(&name), Some(&Known::Unreadable));
    }

    #[test]
    fn a_device_that_keeps_writing_files_the_others_cant_open_doesnt_hold_them_up() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut gone) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "c", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut gone], T0, 2);
        // Under a key of the current epoch that the group doesn't have.
        let other = EpochKeys::generate(&c, 1);
        let now = |round: u64| T0 + HOUR + round * 2 * MIN;
        for round in 0..20 {
            route.put(
                &format!("other-{round}"),
                change_under(&c, &other, "x", "evil", round + 1),
            );
            let id = format!("edit-{round}");
            a.edit(&id, Kind::Setting, "value", json!(1), now(round));
            route.sync(&c, &mut a, now(round));
            route.sync(&c, &mut b, now(round));
            assert!(b.records().get(&id).is_some(), "round {round}");
            // And it goes on deciding what the group needs.
            if round == 10 {
                a.remove("c", now(round));
            }
        }
        assert_eq!((epoch_of(&a), epoch_of(&b)), (2, 2));
        assert_eq!(a.current_keys(), b.current_keys());
    }

    #[test]
    fn a_file_gone_after_one_read_again_doesnt_move_the_cursor_past_it() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (device(&c, "a"), device(&c, "b"));
        changes(&c, &mut route, &mut a, 3, T0);
        // a's first change file comes broken; a file after it is gone when fetched.
        let first = route
            .files
            .iter()
            .position(|(e, _)| matches!(a.files().get(&e.name), Some(Known::Change { seq: 1, .. })))
            .unwrap();
        let good = route.files[first].1.clone();
        let last = good.len() - 1;
        route.files[first].1[last] ^= 1;
        b.start_reading();
        let (entry, bytes) = route.files[first].clone();
        assert!(b.listed(&entry));
        assert!(matches!(
            b.received(&c, &entry, &bytes, T0 + 1),
            Received::Unreadable(_)
        ));
        let after = route.files[first + 1].0.clone();
        b.gone(&after);
        assert!(b.cursor() < entry.cursor);
        // The next check reads it again, and what comes after.
        route.files[first].1 = good;
        route.sync(&c, &mut b, T0 + 2);
        assert_eq!(b.merged().get("a"), Some(&3));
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
        let mut before = device_with(&c, "a", key.clone());
        changes(&c, &mut route, &mut before, 3, T0);
        // The same device, its saved state lost.
        let mut after = device_with(&c, "a", key);
        route.sync(&c, &mut after, T0 + 1);
        after.edit("z", Kind::Setting, "value", json!(1), T0 + 2);
        let up = after.next_upload(&c, T0 + 2).unwrap();
        assert_eq!(open_file(&c, &group(&c), &up.bytes).unwrap().seq, 4);
    }

    /// Only another device's snapshot or read marker says how far this device's own numbers got:
    /// its change files are gone.
    fn rolled_back_seq(covered_by_snapshot: bool) -> u64 {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let key = DeviceKey::generate(&c);
        let mut before = device_with(&c, "a", key.clone());
        let mut b = device(&c, "b");
        changes(&c, &mut route, &mut before, 3, T0);
        route.sync(&c, &mut b, T0 + 10 * MIN);
        if covered_by_snapshot {
            let up = b.prepare(&c, T0 + 10 * MIN);
            assert!(up.is_none(), "b's marker went up already");
            b.outgoing = Some(b.snapshot(&c, b.merged.clone(), T0 + 10 * MIN));
            let up = b.next_upload(&c, T0 + 10 * MIN).unwrap();
            let cursor = route.put(&up.name, up.bytes);
            b.uploaded(cursor);
        }
        // Only b's files are left on the route.
        let others: Vec<String> = route
            .files
            .iter()
            .filter(|(e, _)| {
                !matches!(b.files().get(&e.name), Some(Known::Marker { device, .. }
                    | Known::Snapshot { device, .. }) if device == "b")
            })
            .map(|(e, _)| e.name.clone())
            .collect();
        others.iter().for_each(|n| route.delete(n));
        // The same device, its saved state lost.
        let mut after = device_with(&c, "a", key);
        route.sync(&c, &mut after, T0 + 11 * MIN);
        after.edit("z", Kind::Setting, "value", json!(1), T0 + 12 * MIN);
        let up = after.next_upload(&c, T0 + 12 * MIN).unwrap();
        open_file(&c, &group(&c), &up.bytes).unwrap().seq
    }

    #[test]
    fn a_device_never_reuses_a_number_another_device_saw() {
        assert_eq!(rolled_back_seq(true), 4);
        assert_eq!(rolled_back_seq(false), 4);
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
        let mut a = device_with(&c, "a", key.clone());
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
        let keys_file = keys::key_file_v3(&c, &group(&c), &epoch2, &key, &[key.public]);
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
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [], "pending": [], "files": {}, "seq": 0, "cursor": 0, "merged": {}, "snapshot_first": false, "bases": []}"#,
                "bases",
            ),
            (
                r#"{"version": 1, "device": "a", "clock": [1, 0, "a"], "records": [], "pending": [], "files": {}, "seq": 0, "cursor": 0, "merged": {}, "snapshot_first": false, "bases": {"m": [{}]}}"#,
                "bases",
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
        e.register(&format!("{name}'s device"), "macos", &hash(name), now);
        e
    }

    /// The store token hash of the device `name` in these tests.
    fn hash(name: &str) -> String {
        let mut bytes = [0; 32];
        bytes[..name.len()].copy_from_slice(name.as_bytes());
        b64(&bytes)
    }

    /// Gives `e` the key of a later epoch, as if its key file had been read at `at`.
    fn start_epoch(e: &mut Engine, keys: EpochKeys, at: u64) {
        let file = KeyFile {
            epoch: keys.epoch,
            id: Some(keys.id),
            keys: Some(keys),
            writer: None,
            recipients: None,
            read_to: None,
            firm: false,
            proven: true,
        };
        assert!(e.keys.take(file, None, at, None));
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

    /// The devices `names` of one group, which all synced.
    fn synced<const N: usize>(c: &FakeCrypto, route: &mut Route, names: [&str; N]) -> [Engine; N] {
        let mut all = names.map(|name| registered(c, name, T0));
        let mut each: Vec<&mut Engine> = all.iter_mut().collect();
        settle(c, route, &mut each, T0, 2);
        all
    }

    /// A field of a record, as [`fields_at`] takes it: the record's id and kind, the field's name
    /// and its value.
    type Field<'a> = (&'a str, Kind, &'a str, Value);

    /// Records with `fields`, all written by the device "lost" at `at`.
    fn fields_at(at: u64, fields: &[Field]) -> RecordSet {
        let mut records = RecordSet::new();
        for (id, kind, field, value) in fields {
            let stamp = Stamp::new(at, 0, "lost");
            records.set(id, kind.clone(), field, value.clone(), stamp);
        }
        records
    }

    /// The change file with which the device "lost" sends `records` at `at`, under `keys`: a
    /// stolen device can write anything into any record.
    fn change_from_lost(c: &FakeCrypto, keys: &EpochKeys, at: u64, records: RecordSet) -> Vec<u8> {
        let file = SyncFile {
            device: "lost".into(),
            seq: 100 + (at - T0) / MIN,
            time: at,
            content: Content::Change,
            records,
        };
        seal_file(c, keys, &file)
    }

    /// The fields that make `phrase` the group's, its token's hash "theirs".
    fn phrase_fields(phrase: &DeviceKey) -> [Field<'static>; 2] {
        let field = |name, value| (RECOVERY_RECORD, Kind::Recovery, name, json!(value));
        [
            field(RECOVERY_PUBLIC_KEY, b64(&phrase.public)),
            field(RECOVERY_TOKEN_HASH, hash("theirs")),
        ]
    }

    /// The change file with which the device "lost" makes `phrase` the group's at `at`, under
    /// epoch 1's key.
    fn phrase_change(c: &FakeCrypto, phrase: &DeviceKey, at: u64) -> Vec<u8> {
        change_from_lost(c, &group(c), at, fields_at(at, &phrase_fields(phrase)))
    }

    /// The fields that say that epoch `epoch` went to `devices`, and to `phrase`.
    fn epoch_fields<'a>(
        id: &'a str,
        devices: &'a [String],
        phrase: Option<&DeviceKey>,
    ) -> Vec<Field<'a>> {
        let phrase = json!(phrase.map(|p| b64(&p.public)));
        let members = devices
            .iter()
            .map(|d| (id, Kind::Epoch, d.as_str(), json!(true)));
        members
            .chain([(id, Kind::Epoch, EPOCH_RECOVERY, phrase)])
            .collect()
    }

    /// Starts the epoch after `before`'s as the device "lost" can, at `at`: a key file by `writer`
    /// to `to`, and a change under its key with `fields`.
    fn epoch_from_lost(
        c: &FakeCrypto,
        route: &mut Route,
        (before, writer): (&EpochKeys, &DeviceKey),
        to: &[Key],
        at: u64,
        fields: &[Field],
    ) -> EpochKeys {
        let keys = EpochKeys::generate(c, before.epoch + 1);
        let file = keys::key_file_v4(c, before, &keys, writer, to, route.cursor);
        route.put(&format!("keys-{}", keys.epoch), file);
        let change = change_from_lost(c, &keys, at, fields_at(at, fields));
        route.put(&format!("records-{}", keys.epoch), change);
        keys
    }

    /// Damages the file `name` on the route, or makes it whole again.
    fn flip(route: &mut Route, name: &str) {
        let file = route.files.iter_mut().find(|(f, _)| f.name == name);
        *file.unwrap().1.last_mut().unwrap() ^= 1;
    }

    /// The name of the route's newest file.
    fn newest(route: &Route) -> String {
        route.files.last().unwrap().0.name.clone()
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
        // An edit to a deleted record is dropped: the group no longer has it.
        e.delete("x", Kind::Setting, T0 + 3);
        assert!(!e.edit("x", Kind::Setting, "value", json!(3), T0 + 4));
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
        assert!(a.mirror_local("pinned", &tree, &PINNED, None, Report::Changed, T0));
        route.sync(&c, &mut a, T0);
        route.sync(&c, &mut b, T0);
        // b renames p1; a merges it, restarts, and sends its tree up before applying it.
        b.edit("p1", Kind::PinnedTab, "title", json!("Uno"), T0 + MIN);
        route.sync(&c, &mut b, T0 + MIN);
        route.sync(&c, &mut a, T0 + 2 * MIN);
        settle_bases(&mut a);
        let mut a = restarted(&a);
        assert!(!a.mirror_local(
            "pinned",
            &tree,
            &PINNED,
            None,
            Report::Changed,
            T0 + 3 * MIN
        ));
        assert_eq!(title(&a, "p1").as_deref(), Some("Uno"));
        // A rename here still goes.
        let renamed = [pin("p1", "Uno"), pin("p2", "Dos")];
        assert!(a.mirror_local(
            "pinned",
            &renamed,
            &PINNED,
            None,
            Report::Changed,
            T0 + 4 * MIN
        ));
        assert_eq!(title(&a, "p2").as_deref(), Some("Dos"));
        // Items sent a few at a time (kinds kept by key) go as they are.
        a.records.set(
            "p2",
            Kind::PinnedTab,
            "title",
            json!("Deux"),
            Stamp::new(T0 + 5 * MIN, 0, "b"),
        );
        assert!(a.mirror_local(
            "x",
            &renamed[1..],
            &PINNED,
            None,
            Report::Items,
            T0 + 6 * MIN
        ));
        assert_eq!(title(&a, "p2").as_deref(), Some("Dos"));
    }

    #[test]
    fn a_tab_pinned_again_after_another_device_unpinned_it_comes_back_everywhere() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        let mut route = Route::default();
        let tree = [pin("p1", "One")];
        a.mirror_local("pinned", &tree, &PINNED, None, Report::Changed, T0);
        route.sync(&c, &mut a, T0);
        route.sync(&c, &mut b, T0);
        b.delete("p1", Kind::PinnedTab, T0 + MIN);
        route.sync(&c, &mut b, T0 + MIN);
        route.sync(&c, &mut a, T0 + 2 * MIN);
        // a applies it (the tab closes) and its tree goes up without it; then it is pinned again.
        assert!(!a.mirror_local("pinned", &[], &PINNED, None, Report::Changed, T0 + 3 * MIN));
        assert!(a.mirror_local(
            "pinned",
            &tree,
            &PINNED,
            None,
            Report::Changed,
            T0 + 4 * MIN
        ));
        assert!(!a.records().get("p1").unwrap().is_deleted());
        route.sync(&c, &mut a, T0 + 4 * MIN);
        route.sync(&c, &mut b, T0 + 5 * MIN);
        assert!(!b.records().get("p1").unwrap().is_deleted());
        assert_eq!(title(&b, "p1").as_deref(), Some("One"));
        // Reviving what isn't deleted changes nothing.
        assert!(!a.revive("p1", Kind::PinnedTab, T0 + 6 * MIN));
    }

    #[test]
    fn a_tab_closed_elsewhere_is_not_reopened_by_a_device_that_has_not_applied_it_yet() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        let mut route = Route::default();
        let tree = [pin("p1", "One"), pin("p2", "Two")];
        // b had reported its tabs before (none).
        b.mirror_local("pinned", &[], &PINNED, None, Report::Changed, T0);
        a.mirror_local("pinned", &tree, &PINNED, None, Report::Changed, T0);
        route.sync(&c, &mut a, T0);
        route.sync(&c, &mut b, T0);
        // b applies the target (opens both tabs) and says so.
        let target = mirror::target(b.records(), &PINNED, None);
        b.mirror_local("pinned", &target, &PINNED, None, Report::Applied, T0);
        // a closes p1; b merges the close, then reports a change of its own before applying it.
        assert!(a.mirror_local(
            "pinned",
            &tree[1..],
            &PINNED,
            None,
            Report::Changed,
            T0 + MIN
        ));
        route.sync(&c, &mut a, T0 + MIN);
        route.sync(&c, &mut b, T0 + 2 * MIN);
        let renamed = [pin("p1", "One"), pin("p2", "Deux")];
        b.mirror_local(
            "pinned",
            &renamed,
            &PINNED,
            None,
            Report::Changed,
            T0 + 3 * MIN,
        );
        assert!(b.records().get("p1").unwrap().is_deleted());
        route.sync(&c, &mut b, T0 + 3 * MIN);
        route.sync(&c, &mut a, T0 + 4 * MIN);
        assert!(a.records().get("p1").unwrap().is_deleted());
        assert_eq!(title(&a, "p2").as_deref(), Some("Deux"));
    }

    /// `e` as it starts again from its saved state.
    fn restarted(e: &Engine) -> Engine {
        Engine::load(&e.save(), e.device_key().clone(), e.all_keys()).unwrap()
    }

    /// Long enough after its last report that every model it reported is on disk.
    fn settle_bases(e: &mut Engine) {
        while e.settle_bases(false).again {}
        assert_eq!(
            e.settle_bases(false),
            Settled {
                save: false,
                again: false
            }
        );
    }

    #[test]
    fn a_close_reported_before_quitting_goes_up_after_a_restart() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let tree = [pin("p1", "One"), pin("p2", "Two")];
        a.mirror_local("pinned", &tree, &PINNED, None, Report::Changed, T0);
        settle_bases(&mut a);
        // Closed, reported, and the browser quits before the next upload.
        a.mirror_local(
            "pinned",
            &tree[1..],
            &PINNED,
            None,
            Report::Changed,
            T0 + MIN,
        );
        let mut a = restarted(&a);
        assert!(a.records().get("p1").unwrap().is_deleted());
        assert!(a.pending.get("p1").unwrap().is_deleted());
        // The next report deletes nothing more and adds nothing.
        assert!(!a.mirror_local(
            "pinned",
            &tree[1..],
            &PINNED,
            None,
            Report::Changed,
            T0 + 2 * MIN
        ));
        // One closed just before quitting, and never reported, is deleted then.
        settle_bases(&mut a);
        let mut a = restarted(&a);
        assert!(a.mirror_local("pinned", &[], &PINNED, None, Report::Changed, T0 + 3 * MIN));
        assert!(a.records().get("p2").unwrap().is_deleted());
    }

    #[test]
    fn a_base_is_saved_only_once_its_model_is_surely_on_disk() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let first = [pin("p1", "One")];
        let second = [pin("p1", "One"), pin("p2", "Two")];
        a.mirror_local("pinned", &first, &PINNED, None, Report::Changed, T0);
        assert!(!restarted(&a).has_mirror_base("pinned"));
        // The first call finds it; the next, a while later, saves it.
        let found = Settled {
            save: false,
            again: true,
        };
        assert_eq!(a.settle_bases(false), found);
        assert!(!restarted(&a).has_mirror_base("pinned"));
        // One reported in between waits for the call after.
        a.mirror_local("pinned", &second, &PINNED, None, Report::Changed, T0 + 1);
        let saved = Settled {
            save: true,
            again: true,
        };
        assert_eq!(a.settle_bases(false), saved);
        assert_eq!(restarted(&a).mirror_base("pinned"), Some(&first[..]));
        let last = Settled {
            save: true,
            again: false,
        };
        assert_eq!(a.settle_bases(false), last);
        assert_eq!(restarted(&a).mirror_base("pinned"), Some(&second[..]));
        // This session goes by what was last reported all along.
        assert_eq!(a.mirror_base("pinned"), Some(&second[..]));
        // Quitting writes every model, so what was just reported is saved at once.
        a.mirror_local("pinned", &first, &PINNED, None, Report::Changed, T0 + 2);
        assert_eq!(a.settle_bases(true), last);
        assert_eq!(restarted(&a).mirror_base("pinned"), Some(&first[..]));
        // The same tree reported again changes nothing.
        a.mirror_local("pinned", &first, &PINNED, None, Report::Applied, T0 + 3);
        let nothing = Settled {
            save: false,
            again: false,
        };
        assert_eq!(a.settle_bases(false), nothing);
    }

    #[test]
    fn a_browser_killed_before_its_models_were_saved_deletes_and_undoes_nothing() {
        let c = FakeCrypto::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        let mut route = Route::default();
        let old = [pin("p1", "One"), pin("p2", "Two")];
        a.mirror_local("pinned", &old, &PINNED, None, Report::Changed, T0);
        settle_bases(&mut a);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 1);
        // b renames p1 and adds p3; a applies both, then closes p2 and renames p3 itself.
        let theirs = [pin("p1", "Uno"), pin("p2", "Two"), pin("p3", "Three")];
        b.mirror_local("pinned", &old, &PINNED, None, Report::Applied, T0 + MIN);
        b.mirror_local("pinned", &theirs, &PINNED, None, Report::Changed, T0 + MIN);
        settle(&c, &mut route, &mut [&mut b, &mut a], T0 + MIN, 1);
        a.mirror_local(
            "pinned",
            &theirs,
            &PINNED,
            None,
            Report::Applied,
            T0 + 2 * MIN,
        );
        let now = [pin("p1", "Uno"), pin("p3", "Drei")];
        a.mirror_local("pinned", &now, &PINNED, None, Report::Changed, T0 + 2 * MIN);
        // Killed before its own files had any of that, it starts with the old model.
        let mut a = restarted(&a);
        assert!(!a.mirror_local("pinned", &old, &PINNED, None, Report::Changed, T0 + 3 * MIN));
        let target = mirror::target(a.records(), &PINNED, None);
        let titles: Vec<&Value> = target.iter().map(|n| &n.fields["title"]).collect();
        assert_eq!(titles, [&json!("Uno"), &json!("Drei")]);
        // Killed after them, it starts with the new one, which changes nothing either.
        let mut a = restarted(&a);
        assert!(!a.mirror_local("pinned", &now, &PINNED, None, Report::Changed, T0 + 3 * MIN));
    }

    #[test]
    fn forgotten_bases_make_a_reset_model_meet_the_group() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let tree = [pin("p1", "One"), pin("p2", "Two")];
        assert!(!a.forget_bases());
        a.mirror_local("pinned", &tree, &PINNED, None, Report::Changed, T0);
        settle_bases(&mut a);
        // Its settings file was lost: the model starts empty.
        let mut a = restarted(&a);
        assert!(a.forget_bases());
        assert!(!a.has_mirror_base("pinned"));
        assert!(!restarted(&a).has_mirror_base("pinned"));
        assert!(!a.mirror_local("pinned", &[], &PINNED, None, Report::Changed, T0 + MIN));
        assert_eq!(mirror::target(a.records(), &PINNED, None).len(), 2);
        // One mirror's alone, whose model is in a file of its own.
        a.mirror_local("pinned", &tree, &PINNED, None, Report::Applied, T0 + MIN);
        a.mirror_local("other", &tree, &PINNED, None, Report::Applied, T0 + MIN);
        settle_bases(&mut a);
        assert!(a.forget_base("pinned"));
        assert!(!a.forget_base("pinned"));
        for e in [&a, &restarted(&a)] {
            assert!(!e.has_mirror_base("pinned"));
            assert!(e.has_mirror_base("other"));
        }
    }

    #[test]
    fn bookmarks_whose_file_was_lost_come_back_from_the_group() {
        const KINDS: [Kind; 2] = [Kind::Bookmark, Kind::BookmarkFolder];
        let mark = |id: &str| LocalNode {
            id: id.into(),
            kind: Kind::Bookmark,
            parent: None,
            fields: [("title".to_string(), json!(id))].into(),
        };
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let tree = [mark("one"), mark("two")];
        a.mirror_local("marks", &tree, &KINDS, None, Report::Changed, T0);
        settle_bases(&mut a);
        let live = |e: &Engine| -> BTreeSet<String> {
            let target = mirror::target(e.records(), &KINDS, None);
            target.into_iter().map(|n| n.id).collect()
        };
        // The file was lost, and Chromium started a new one: to save, though nothing changed.
        for now in [vec![], vec![mark("new")]] {
            let mut a = restarted(&a);
            assert!(a.mirror_local("marks", &now, &KINDS, None, Report::Changed, T0 + MIN));
            let all = tree.iter().chain(&now).map(|n| n.id.clone()).collect();
            assert_eq!(live(&a), all);
            assert!(!restarted(&a).has_mirror_base("marks"));
            // From then on, removing them all is the user's doing.
            a.mirror_local("marks", &tree, &KINDS, None, Report::Applied, T0 + 2 * MIN);
            a.mirror_local("marks", &[], &KINDS, None, Report::Changed, T0 + 3 * MIN);
            assert!(live(&a).is_disjoint(&["one".into(), "two".into()].into()));
        }
        // With one of them left, the others were removed here, before the browser quit.
        let mut b = restarted(&a);
        b.mirror_local("marks", &tree[1..], &KINDS, None, Report::Changed, T0 + MIN);
        assert_eq!(live(&b), ["two".to_string()].into());
        // A space's tabs have no file of their own: closing the last one counts.
        let mut a = registered(&c, "a", T0);
        a.mirror_local(
            "pinned",
            &[pin("p1", "One")],
            &PINNED,
            None,
            Report::Changed,
            T0,
        );
        settle_bases(&mut a);
        let mut a = restarted(&a);
        assert!(a.mirror_local("pinned", &[], &PINNED, None, Report::Changed, T0 + MIN));
        assert!(mirror::target(a.records(), &PINNED, None).is_empty());
    }

    #[test]
    fn a_dropped_profile_leaves_the_saved_bases_at_once() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let profile = |id: &str| LocalNode {
            id: id.into(),
            kind: Kind::Profile,
            parent: None,
            fields: [("name".to_string(), json!(id))].into(),
        };
        let kinds = [Kind::Profile];
        let both = [profile("p1"), profile("p2")];
        a.mirror_local("profile||", &both, &kinds, None, Report::Changed, T0);
        let marks = "bookmark,bookmark_folder|profile|\"p1\"";
        a.mirror_local(marks, &[], &[Kind::Bookmark], None, Report::Changed, T0);
        settle_bases(&mut a);
        a.delete("p1", Kind::Profile, T0 + MIN);
        a.confirm_profile_gone("p1", T0 + MIN);
        assert_eq!(a.prune(T0 + MIN), 0, "the group hasn't heard of it yet");
        Route::default().sync(&c, &mut a, T0 + MIN);
        assert!(a.prune(T0 + MIN) > 0);
        // What names it isn't on disk any more, though its mirrors haven't settled since.
        let a = restarted(&a);
        assert!(!a.has_mirror_base(marks));
        assert_eq!(a.mirror_base("profile||"), Some(&both[1..]));
    }

    #[test]
    fn a_base_saved_before_applies_were_reported_is_not_used() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        a.mirror_local(
            "pinned",
            &[pin("p1", "One")],
            &PINNED,
            None,
            Report::Changed,
            T0,
        );
        let mut saved: Value = serde_json::from_str(&a.save()).unwrap();
        let bases = saved.as_object_mut().unwrap().remove("bases").unwrap();
        saved["mirrors"] = bases;
        let a = Engine::load(&saved.to_string(), a.device_key().clone(), a.all_keys()).unwrap();
        assert!(!a.has_mirror_base("pinned"));
    }

    #[test]
    fn an_applied_report_keeps_out_what_the_records_never_had() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        a.mirror_local(
            "pinned",
            &[pin("p1", "One")],
            &PINNED,
            None,
            Report::Changed,
            T0,
        );
        // A tab made here while the target was applied: the next report sends it.
        let now = [pin("p1", "One"), pin("p2", "Two")];
        assert!(!a.mirror_local("pinned", &now, &PINNED, None, Report::Applied, T0 + MIN));
        assert_eq!(a.mirror_base("pinned"), Some(&now[..1]));
        assert!(a.mirror_local("pinned", &now, &PINNED, None, Report::Changed, T0 + 2 * MIN));
        assert_eq!(title(&a, "p2").as_deref(), Some("Two"));
    }

    #[test]
    fn a_revived_record_goes_up_whole() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        let mut route = Route::default();
        let tree = [pin("p1", "One")];
        a.mirror_local("pinned", &tree, &PINNED, None, Report::Changed, T0);
        route.sync(&c, &mut a, T0);
        route.sync(&c, &mut b, T0);
        a.mirror_local("pinned", &[], &PINNED, None, Report::Changed, T0 + MIN);
        route.sync(&c, &mut a, T0 + MIN);
        // A device that never had the record (its tombstone kept no fields, or it joined after)
        // gets the whole record back from the revive.
        let mut fresh = registered(&c, "c", T0 + 2 * MIN);
        a.mirror_local(
            "pinned",
            &tree,
            &PINNED,
            None,
            Report::Changed,
            T0 + 3 * MIN,
        );
        let up = a.pending.get("p1").unwrap();
        assert_eq!(up.value("title"), Some(&json!("One")));
        assert!(up.value(crate::sync::tree::POSITION).is_some());
        route.sync(&c, &mut a, T0 + 3 * MIN);
        route.sync(&c, &mut fresh, T0 + 4 * MIN);
        assert_eq!(title(&fresh, "p1").as_deref(), Some("One"));
    }

    #[test]
    fn a_local_edit_wins_over_a_field_stamped_by_a_clock_running_ahead() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        a.records.set(
            "x",
            Kind::Setting,
            "value",
            json!(1),
            Stamp::new(T0 + 3 * DAYS, 0, "b"),
        );
        assert!(a.edit("x", Kind::Setting, "value", json!(2), T0 + MIN));
        assert_eq!(
            a.records().get("x").unwrap().value("value"),
            Some(&json!(2))
        );
        a.records
            .delete("y", Kind::Setting, Stamp::new(T0 + 3 * DAYS, 0, "b"));
        assert!(a.delete("x", Kind::Setting, T0 + 2 * MIN));
        assert!(a.records().get("x").unwrap().is_deleted());
        // Its own clock is right all the same.
        assert!(a.devices(T0 + 3 * MIN).iter().all(|d| !d.wrong_clock));
        // After a stamp whose counter can't grow: the next millisecond.
        a.records.set(
            "z",
            Kind::Setting,
            "value",
            json!(1),
            Stamp::new(T0 + 3 * DAYS, u32::MAX, "z"),
        );
        assert!(a.edit("z", Kind::Setting, "value", json!(2), T0 + 4 * MIN));
        assert_eq!(
            a.records().get("z").unwrap().value("value"),
            Some(&json!(2))
        );
    }

    fn bookmark(id: &str, profile: &str) -> crate::sync::mirror::LocalNode {
        crate::sync::mirror::LocalNode {
            id: id.into(),
            kind: Kind::Bookmark,
            parent: None,
            fields: [
                ("title".to_string(), json!(id)),
                ("profile".to_string(), json!(profile)),
            ]
            .into(),
        }
    }

    /// Two devices with profile "p", its bookmark "bk" and its space "sp".
    fn with_profile(c: &FakeCrypto) -> (Engine, Engine, Route) {
        let mut a = registered(c, "a", T0);
        let mut b = registered(c, "b", T0);
        let mut route = Route::default();
        route.sync(c, &mut a, T0);
        route.sync(c, &mut b, T0);
        a.edit("p", Kind::Profile, "name", json!("Work"), T0);
        a.edit("sp", Kind::Space, "profile", json!("p"), T0);
        a.mirror_local(
            "bm|p",
            &[bookmark("bk", "p")],
            &[Kind::Bookmark],
            None,
            Report::Changed,
            T0,
        );
        route.sync(c, &mut a, T0);
        route.sync(c, &mut b, T0 + 1);
        route.sync(c, &mut a, T0 + 2);
        (a, b, route)
    }

    #[test]
    fn a_deleted_profile_removes_nothing_of_it_until_every_device_confirmed() {
        let c = FakeCrypto::default();
        let (mut a, mut b, mut route) = with_profile(&c);
        a.delete("p", Kind::Profile, T0 + MIN);
        // Its bookmarks and spaces going from a's models delete none of their records.
        assert!(!a.mirror_local(
            "bm|p",
            &[],
            &[Kind::Bookmark],
            None,
            Report::Changed,
            T0 + MIN
        ));
        assert!(!a.records().get("bk").unwrap().is_deleted());
        assert_eq!(a.unconfirmed_profiles(), ["p"]);
        assert!(a.confirm_profile_gone("p", T0 + MIN));
        assert!(!a.confirm_profile_gone("p", T0 + MIN));
        assert!(a.unconfirmed_profiles().is_empty());
        route.sync(&c, &mut a, T0 + MIN);
        route.sync(&c, &mut b, T0 + 2 * MIN);
        // b hasn't confirmed: nothing is dropped, however long that takes.
        assert_eq!(a.prune(T0 + 3 * MIN), 0);
        a.prune(T0 + 3 * crate::sync::records::TOMBSTONE_MILLIS);
        assert!(a.records().get("p").is_some_and(Record::is_deleted));
        assert!(a.records().get("bk").is_some());
        let tabs = "tab,tab_group|space,pinned|[\"sp\",true]";
        a.mirrors.insert(tabs.into(), Arc::default());
        let bookmarks = "bookmark,bookmark_folder|profile|\"p\"";
        a.mirrors.insert(bookmarks.into(), Arc::default());
        a.mirrors.insert("spaces".into(), Arc::default());
        assert_eq!(b.unconfirmed_profiles(), ["p"]);
        assert!(b.confirm_profile_gone("p", T0 + 3 * MIN));
        route.sync(&c, &mut b, T0 + 3 * MIN);
        route.sync(&c, &mut a, T0 + 4 * MIN);
        for e in [&mut a, &mut b] {
            assert_eq!(e.prune(T0 + 5 * MIN), 3);
            assert!(e.records().get("p").is_none());
            assert!(e.records().get("bk").is_none());
            assert!(e.records().get("sp").is_none());
        }
        // The bases of what it named go with it.
        assert!(!a.has_mirror_base(tabs) && !a.has_mirror_base(bookmarks));
        assert!(a.has_mirror_base("spaces"));
        assert_eq!(mirror_scope_id("spaces"), None);
        assert_eq!(mirror_scope_id("x|space|3"), None);
    }

    #[test]
    fn a_device_that_keeps_a_deleted_profile_renews_it_whole() {
        let c = FakeCrypto::default();
        let (mut a, mut b, mut route) = with_profile(&c);
        a.delete("p", Kind::Profile, T0 + MIN);
        a.confirm_profile_gone("p", T0 + MIN);
        route.sync(&c, &mut a, T0 + MIN);
        route.sync(&c, &mut b, T0 + 2 * MIN);
        let applied = [bookmark("bk", "p")];
        b.mirror_local(
            "bm|p",
            &applied,
            &[Kind::Bookmark],
            None,
            Report::Applied,
            T0 + 2 * MIN,
        );
        let new = b.renew_profile(&c, "p", T0 + 3 * MIN).unwrap();
        assert_eq!(new, crate::sync::ids::derived(&c, "p"));
        assert!(b.renew_profile(&c, "nope", T0 + 3 * MIN).is_none());
        assert_eq!(
            b.mirror_base("bm|p").unwrap()[0].fields["profile"],
            json!(new)
        );
        route.sync(&c, &mut b, T0 + 3 * MIN);
        route.sync(&c, &mut a, T0 + 4 * MIN);
        for e in [&mut a, &mut b] {
            e.prune(T0 + 5 * MIN);
            assert!(e.records().get("p").is_none());
            let profile = e.records().get(&new).unwrap();
            assert_eq!(profile.value("name"), Some(&json!("Work")));
            let bk = e.records().get("bk").unwrap();
            assert_eq!(bk.value("profile"), Some(&json!(new)));
            assert_eq!(bk.value("title"), Some(&json!("bk")));
            assert_eq!(
                e.records().get("sp").unwrap().value("profile"),
                Some(&json!(new))
            );
        }
    }

    #[test]
    fn tabs_become_tab_records_once_every_device_knows_them() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        let mut route = Route::default();
        // b is from before tab records: its record doesn't say it knows them.
        b.records.set(
            "b",
            Kind::Device,
            DEVICE_TABS,
            Value::Null,
            Stamp::new(T0, 9, "b"),
        );
        b.pending.set(
            "b",
            Kind::Device,
            DEVICE_TABS,
            Value::Null,
            Stamp::new(T0, 9, "b"),
        );
        let pinned = [pin("p1", "One")];
        let name = "pinned_tab,pinned_group|space|\"s\"";
        let mut node = pinned[0].clone();
        node.fields.insert("space".into(), json!("s"));
        a.mirror_local(name, &[node], &PINNED, None, Report::Changed, T0);
        route.sync(&c, &mut b, T0);
        route.sync(&c, &mut a, T0);
        assert!(!a.group_knows_tabs());
        assert!(!a.after_merge(T0 + 1));
        assert_eq!(a.records().get("p1").unwrap().kind, Kind::PinnedTab);
        // b updates: its first report says it knows them.
        b.mirror_local("x", &[], &[Kind::Setting], None, Report::Items, T0 + MIN);
        route.sync(&c, &mut b, T0 + MIN);
        route.sync(&c, &mut a, T0 + 2 * MIN);
        // Until its older tabs are tab records, those are what the shell shows.
        assert!(!a.group_knows_tabs());
        assert!(a.after_merge(T0 + 2 * MIN));
        assert!(a.group_knows_tabs());
        let r = a.records().get("p1").unwrap();
        assert_eq!(r.kind, Kind::Tab);
        assert_eq!(r.value("pinned"), Some(&json!(true)));
        assert_eq!(r.value("title"), Some(&json!("One")));
        assert!(a.mirror_base(name).is_none());
        let base = a
            .mirror_base("tab,tab_group|space,pinned|[\"s\",true]")
            .unwrap();
        assert_eq!(base[0].kind, Kind::Tab);
        assert_eq!(base[0].fields["pinned"], json!(true));
        // Converted once: nothing more.
        assert!(!a.convert_tabs(T0 + 3 * MIN));
        route.sync(&c, &mut a, T0 + 3 * MIN);
        route.sync(&c, &mut b, T0 + 4 * MIN);
        assert_eq!(b.records().get("p1").unwrap().kind, Kind::Tab);
        assert_eq!(
            old_tabs_mirror("bookmark,bookmark_folder|profile|\"p\""),
            None
        );
        assert_eq!(old_tabs_mirror("today_tab,today_group|profile|\"p\""), None);
        assert_eq!(
            old_tabs_mirror("today_tab,today_group|space|\"s\""),
            Some((false, "s".to_string()))
        );
    }

    #[test]
    fn converting_tabs_keeps_edits_not_merged_yet_and_lasts_when_a_device_is_let_in() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        let mut route = Route::default();
        b.records.set(
            "b",
            Kind::Device,
            DEVICE_TABS,
            Value::Null,
            Stamp::new(T0, 9, "b"),
        );
        b.pending.set(
            "b",
            Kind::Device,
            DEVICE_TABS,
            Value::Null,
            Stamp::new(T0, 9, "b"),
        );
        let name = "pinned_tab,pinned_group|space|\"s\"";
        let mut node = pin("p1", "One");
        node.fields.insert("space".into(), json!("s"));
        node.fields.insert("link".into(), json!("https://one/"));
        a.mirror_local(name, &[node], &PINNED, None, Report::Changed, T0);
        route.sync(&c, &mut b, T0);
        route.sync(&c, &mut a, T0);
        b.mirror_local("x", &[], &[Kind::Setting], None, Report::Items, T0 + MIN);
        route.sync(&c, &mut b, T0 + MIN);
        // b renames the tab and hasn't synced it when a converts.
        b.edit("p1", Kind::PinnedTab, "title", json!("Two"), T0 + MIN + 1);
        route.sync(&c, &mut a, T0 + 2 * MIN);
        assert!(a.after_merge(T0 + 2 * MIN));
        route.sync(&c, &mut a, T0 + 2 * MIN);
        route.sync(&c, &mut b, T0 + 3 * MIN);
        b.after_merge(T0 + 3 * MIN);
        route.sync(&c, &mut a, T0 + 4 * MIN);
        for e in [&a, &b] {
            let r = e.records().get("p1").unwrap();
            assert_eq!(r.kind, Kind::Tab, "{}", e.device());
            assert_eq!(r.value("title"), Some(&json!("Two")), "{}", e.device());
            assert_eq!(r.value("pinned"), Some(&json!(true)), "{}", e.device());
        }
        // A device let in says it knows tab records only in its own first upload: the group
        // goes on with them meanwhile.
        let key = DeviceKey::generate(&c);
        a.admit(&c, &hello("new", &key), T0 + 5 * MIN);
        assert!(a.group_knows_tabs());
        route.sync(&c, &mut a, T0 + 5 * MIN);
        route.sync(&c, &mut b, T0 + 6 * MIN);
        assert!(b.group_knows_tabs());
        assert_eq!(
            crate::sync::tabs::tabs_target(&b, "s", true).len(),
            1,
            "the tab stays in the target"
        );
    }

    #[test]
    fn an_older_version_let_in_later_keeps_its_own_tabs_until_it_is_updated() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let mut route = Route::default();
        let today = |e: &Engine| crate::sync::tabs::tabs_target(e, "s", false).len();
        a.edit("t1", Kind::Tab, "space", json!("s"), T0);
        a.edit("t1", Kind::Tab, "pinned", json!(false), T0);
        a.edit("t1", Kind::Tab, "link", json!("https://one/"), T0);
        route.sync(&c, &mut a, T0);
        // The older version says nothing about tab records and sends its tab in the older kind.
        let mut old = registered(&c, "old", T0);
        for set in [&mut old.records, &mut old.pending] {
            let stamp = Stamp::new(T0, 9, "old");
            set.set("old", Kind::Device, DEVICE_TABS, Value::Null, stamp);
            for (field, value) in [("space", "s"), ("link", "https://theirs/")] {
                let stamp = Stamp::new(T0, 10, "old");
                set.set("t2", Kind::TodayTab, field, json!(value), stamp);
            }
        }
        route.sync(&c, &mut old, T0 + MIN);
        route.sync(&c, &mut a, T0 + 2 * MIN);
        assert!(!a.after_merge(T0 + 2 * MIN));
        route.sync(&c, &mut a, T0 + 2 * MIN);
        route.read(&c, &mut old, T0 + 3 * MIN);
        for e in [&a, &old] {
            assert_eq!(e.records().get("t2").unwrap().kind, Kind::TodayTab);
        }
        // The group goes on with its tab records meanwhile, without the older version's.
        assert!(a.group_knows_tabs());
        assert_eq!(today(&a), 1);
        // Updated, it says it knows them, and its tab joins the group's.
        old.mirror_local(
            "x",
            &[],
            &[Kind::Setting],
            None,
            Report::Items,
            T0 + 4 * MIN,
        );
        route.sync(&c, &mut old, T0 + 4 * MIN);
        route.sync(&c, &mut a, T0 + 5 * MIN);
        assert!(a.after_merge(T0 + 5 * MIN));
        assert_eq!(a.records().get("t2").unwrap().kind, Kind::Tab);
        assert_eq!(today(&a), 2);
    }

    #[test]
    fn a_space_deleted_here_takes_its_tabs_with_it() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let space = |id: &str| crate::sync::mirror::LocalNode {
            id: id.into(),
            kind: Kind::Space,
            parent: None,
            fields: [("name".to_string(), json!(id))].into(),
        };
        a.mirror_local(
            "spaces",
            &[space("s"), space("t")],
            &[Kind::Space],
            None,
            Report::Changed,
            T0,
        );
        for (tab, at) in [("t1", "s"), ("t2", "t")] {
            a.edit(tab, Kind::Tab, "space", json!(at), T0);
        }
        a.mirror_local(
            "spaces",
            &[space("t")],
            &[Kind::Space],
            None,
            Report::Changed,
            T0 + MIN,
        );
        assert!(a.records().get("s").unwrap().is_deleted());
        assert!(a.records().get("t1").unwrap().is_deleted());
        assert!(!a.records().get("t2").unwrap().is_deleted());
    }

    fn ptab(id: &str, link: &str) -> crate::sync::pinned::PinnedTab {
        crate::sync::pinned::PinnedTab {
            id: id.into(),
            link: link.into(),
            title: link.into(),
            name: String::new(),
            group: None,
            used: 0,
        }
    }

    type Tabs = Vec<crate::sync::pinned::PinnedTab>;

    /// The pinned and today tabs of space `s` in `e`'s window reported to it, with their ids.
    fn report_in(
        (e, s): (&mut Engine, &str),
        c: &FakeCrypto,
        pinned: &[crate::sync::pinned::PinnedTab],
        today: &[crate::sync::pinned::PinnedTab],
        now: u64,
    ) -> (Tabs, Tabs) {
        let parts = crate::sync::tabs::Parts {
            pinned: Some(pinned.to_vec()),
            today: Some(today.to_vec()),
        };
        let (with_ids, _) = crate::sync::tabs::mirror_tabs(e, c, s, &parts, &[], false, now);
        (with_ids.pinned.unwrap(), with_ids.today.unwrap())
    }

    /// `e`'s window takes the tabs the records say space `s` has, and says so.
    fn apply_in((e, s): (&mut Engine, &str), c: &FakeCrypto, now: u64) -> (Tabs, Tabs) {
        let target = |pinned| crate::sync::tabs::tabs_target(e, s, pinned);
        let (pinned, today) = (target(true), target(false));
        let parts = crate::sync::tabs::Parts {
            pinned: Some(pinned.clone()),
            today: Some(today.clone()),
        };
        crate::sync::tabs::mirror_tabs(e, c, s, &parts, &[], true, now);
        (pinned, today)
    }

    /// The ids of space `s`'s pinned and today tabs in the records.
    fn tab_ids(e: &Engine, s: &str) -> (Vec<String>, Vec<String>) {
        let ids = |pinned| {
            let tabs = crate::sync::tabs::tabs_target(e, s, pinned);
            tabs.into_iter().map(|t| t.id).collect()
        };
        (ids(true), ids(false))
    }

    fn strs(ids: &[&str]) -> Vec<String> {
        ids.iter().map(|id| id.to_string()).collect()
    }

    /// Two devices with today tabs `x` and `y` in space `s`, both applied.
    fn two_with_tabs(c: &FakeCrypto) -> (Engine, Engine, Route, Tabs) {
        let mut route = Route::default();
        let (mut a, mut b) = (registered(c, "a", T0), registered(c, "b", T0));
        settle(c, &mut route, &mut [&mut a, &mut b], T0, 1);
        let two = vec![ptab("x", "https://x/"), ptab("y", "https://y/")];
        report_in((&mut a, "s"), c, &[], &two, T0 + 1);
        settle(c, &mut route, &mut [&mut a, &mut b], T0 + 1, 1);
        apply_in((&mut b, "s"), c, T0 + 2);
        (a, b, route, two)
    }

    #[test]
    fn a_synced_tab_on_a_blank_page_keeps_its_records_link_and_title() {
        let c = FakeCrypto::default();
        let (mut a, _, _, _) = two_with_tabs(&c);
        let blank = |id: &str| crate::sync::pinned::PinnedTab {
            title: String::new(),
            ..ptab(id, "")
        };
        let y = ptab("y", "https://y/");
        let before = tab_ids(&a, "s");
        // One of the group's, one the group doesn't know: only the first is reported.
        let today = [blank("x"), blank("elsewhere"), y.clone()];
        let (_, with_ids) = report_in((&mut a, "s"), &c, &[], &today, T0 + 10);
        assert_eq!(
            with_ids,
            [ptab("x", "https://x/"), blank(""), y.clone()],
            "the shell keeps the id of the first alone"
        );
        assert_eq!(tab_ids(&a, "s"), before);
        assert_eq!(
            crate::sync::tabs::tabs_target(&a, "s", false)[0],
            ptab("x", "https://x/")
        );
        // Closed elsewhere meanwhile, it isn't opened again by being blank here.
        a.delete("x", Kind::Tab, T0 + 20);
        report_in((&mut a, "s"), &c, &[], &[blank("x"), y], T0 + 30);
        assert_eq!(tab_ids(&a, "s").1, ["y"]);
    }

    #[test]
    fn a_today_tab_that_lost_its_id_takes_its_record_back_and_is_not_doubled() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let (_, tabs) = report_in((&mut a, "s"), &c, &[], &[ptab("", "https://a/")], T0);
        let id = tabs[0].id.clone();
        assert!(crate::sync::ids::is_id(&id));
        // Restarted without the id (killed before it was saved): it takes the same record.
        let lost = [ptab("", "https://a/")];
        let (_, again) = report_in((&mut a, "s"), &c, &[], &lost, T0 + MIN);
        assert_eq!(again[0].id, id);
        assert_eq!(tab_ids(&a, "s").1.len(), 1);
        // A copy of it is another tab.
        let copies = [ptab(&id, "https://a/"), ptab(&id, "https://a/")];
        let (_, both) = report_in((&mut a, "s"), &c, &[], &copies, T0 + 2 * MIN);
        assert_ne!(both[1].id, id);
        assert_eq!(tab_ids(&a, "s").1.len(), 2);
    }

    #[test]
    fn pinning_a_tab_keeps_its_one_record() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        assert!(a.group_knows_tabs());
        let (_, tabs) = report_in((&mut a, "s"), &c, &[], &[ptab("", "https://a/")], T0);
        let id = tabs[0].id.clone();
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 1);
        assert_eq!(a.records().get(&id).unwrap().kind, Kind::Tab);
        report_in((&mut a, "s"), &c, &tabs, &[], T0 + MIN);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + MIN, 1);
        for e in [&a, &b] {
            assert_eq!(tab_ids(e, "s"), (vec![id.clone()], vec![]));
        }
        // And unpinned again.
        report_in((&mut a, "s"), &c, &[], &tabs, T0 + 2 * MIN);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * MIN, 1);
        for e in [&a, &b] {
            assert_eq!(tab_ids(e, "s"), (vec![], vec![id.clone()]));
        }
    }

    #[test]
    fn before_the_group_knows_tab_records_tabs_keep_the_older_kinds() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        let mut route = Route::default();
        for set in [&mut b.records, &mut b.pending] {
            let stamp = Stamp::new(T0, 9, "b");
            set.set("b", Kind::Device, DEVICE_TABS, Value::Null, stamp);
        }
        route.sync(&c, &mut b, T0);
        route.sync(&c, &mut a, T0);
        let (pinned, today) = report_in(
            (&mut a, "s"),
            &c,
            &[ptab("", "https://p/")],
            &[ptab("", "https://t/")],
            T0,
        );
        let kind = |e: &Engine, id: &str| e.records().get(id).unwrap().kind.clone();
        assert!(pinned[0].id.starts_with("pin-"));
        assert_eq!(kind(&a, &pinned[0].id), Kind::PinnedTab);
        assert_eq!(kind(&a, &today[0].id), Kind::TodayTab);
        let ids = |tabs: &Tabs| vec![tabs[0].id.clone()];
        assert_eq!(tab_ids(&a, "s"), (ids(&pinned), ids(&today)));
        // Unpinned with its id, then pinned again: its pinned record stays one, and pinned.
        let unpinned = [today[0].clone(), pinned[0].clone()];
        let (_, now_today) = report_in((&mut a, "s"), &c, &[], &unpinned, T0 + MIN);
        assert_ne!(now_today[1].id, pinned[0].id);
        assert_eq!(kind(&a, &pinned[0].id), Kind::PinnedTab);
        let (again, _) = report_in((&mut a, "s"), &c, &pinned, &now_today[..1], T0 + 2 * MIN);
        assert_eq!(again[0].id, pinned[0].id);
        assert_eq!(kind(&a, &again[0].id), Kind::PinnedTab);
        assert_eq!(tab_ids(&a, "s").0, ids(&again));
        // Between the last device saying that it knows tab records and the conversion, the older
        // ones are still read: no tab closes meanwhile.
        b.edit("b", Kind::Device, DEVICE_TABS, json!(true), T0 + 3 * MIN);
        route.sync(&c, &mut b, T0 + 3 * MIN);
        let before = tab_ids(&a, "s");
        route.read(&c, &mut a, T0 + 4 * MIN);
        assert_eq!(tab_ids(&a, "s"), before);
        assert!(a.after_merge(T0 + 4 * MIN));
        assert_eq!(tab_ids(&a, "s"), before);
        assert_eq!(kind(&a, &before.0[0]), Kind::Tab);
    }

    #[test]
    fn a_pin_made_after_another_device_converted_the_tab_wins_over_an_edit_here() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        for e in [&mut a, &mut b] {
            for set in [&mut e.records, &mut e.pending] {
                let stamp = Stamp::new(T0, 9, "b");
                set.set("b", Kind::Device, DEVICE_TABS, Value::Null, stamp);
            }
        }
        let (_, tabs) = report_in((&mut a, "s"), &c, &[], &[ptab("", "https://l/")], T0);
        let id = tabs[0].id.clone();
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        // b is updated, converts the tab and pins it.
        b.edit("b", Kind::Device, DEVICE_TABS, json!(true), T0 + 30 * MIN);
        route.sync(&c, &mut b, T0 + 30 * MIN);
        b.after_merge(T0 + 30 * MIN);
        apply_in((&mut b, "s"), &c, T0 + 30 * MIN);
        report_in((&mut b, "s"), &c, &tabs, &[], T0 + 31 * MIN);
        // a names the tab a minute later, having read only that b knows tab records.
        a.edit(&id, Kind::TodayTab, "name", json!("Mine"), T0 + 32 * MIN);
        let stamp = Stamp::new(T0 + 30 * MIN, 0, "b");
        a.records
            .set("b", Kind::Device, DEVICE_TABS, json!(true), stamp);
        a.after_merge(T0 + 33 * MIN);
        settle(&c, &mut route, &mut [&mut b, &mut a], T0 + 34 * MIN, 2);
        assert_eq!(tab_ids(&a, "s"), (vec![id.clone()], vec![]));
        assert_eq!(a.records().get(&id).unwrap().text("name"), Some("Mine"));
    }

    #[test]
    fn a_tab_moved_into_a_space_that_hasnt_reported_yet_keeps_its_record() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let (_, tabs) = report_in((&mut a, "s"), &c, &[], &[ptab("", "https://a/")], T0);
        // Moved to space u, new here: s reports first, then u, which has no base yet.
        report_in((&mut a, "s"), &c, &[], &[], T0 + MIN);
        let (_, moved) = report_in((&mut a, "u"), &c, &[], &tabs, T0 + MIN);
        assert_eq!(moved[0].id, tabs[0].id);
        assert_eq!(tab_ids(&a, "u").1, [tabs[0].id.clone()]);
        assert!(tab_ids(&a, "s").1.is_empty());
    }

    #[test]
    fn a_tab_pinned_elsewhere_isnt_unpinned_by_a_report_from_before_it_came() {
        let c = FakeCrypto::default();
        let (mut a, mut b, mut route, two) = two_with_tabs(&c);
        // b pins it; a reports its tabs before it applies that.
        report_in((&mut b, "s"), &c, &two[..1], &two[1..], T0 + 2 * MIN);
        settle(&c, &mut route, &mut [&mut b, &mut a], T0 + 2 * MIN, 1);
        report_in((&mut a, "s"), &c, &[], &two, T0 + 3 * MIN);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 3 * MIN, 2);
        for e in [&a, &b] {
            assert_eq!(tab_ids(e, "s"), (strs(&["x"]), strs(&["y"])));
        }
    }

    #[test]
    fn a_tab_closed_elsewhere_that_is_still_closing_here_doesnt_open_again() {
        let c = FakeCrypto::default();
        let (mut a, mut b, mut route, two) = two_with_tabs(&c);
        report_in((&mut b, "s"), &c, &[], &two[1..], T0 + 3 * MIN);
        settle(&c, &mut route, &mut [&mut b, &mut a], T0 + 3 * MIN, 1);
        // a's saved tabs take the close, but x's page asks whether to leave it, and the window
        // still has it at its next save.
        apply_in((&mut a, "s"), &c, T0 + 4 * MIN);
        report_in((&mut a, "s"), &c, &[], &two, T0 + 4 * MIN + 2000);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 5 * MIN, 1);
        assert_eq!(tab_ids(&b, "s").1, strs(&["y"]));
        // The user chose to stay: the shell gives it a new id, and it is a tab of its own.
        let stays = [ptab("x2", "https://x/"), two[1].clone()];
        report_in((&mut a, "s"), &c, &[], &stays, T0 + 6 * MIN);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 6 * MIN, 1);
        assert_eq!(tab_ids(&b, "s").1, strs(&["x2", "y"]));
    }

    #[test]
    fn a_tab_pinned_or_moved_here_while_closed_elsewhere_stays() {
        let c = FakeCrypto::default();
        for pins in [true, false] {
            let (mut a, mut b, mut route, two) = two_with_tabs(&c);
            report_in((&mut a, "u"), &c, &[], &[], T0 + 2);
            report_in((&mut b, "s"), &c, &[], &two[1..], T0 + 3 * MIN);
            settle(&c, &mut route, &mut [&mut b, &mut a], T0 + 3 * MIN, 1);
            let at = T0 + 4 * MIN;
            if pins {
                report_in((&mut a, "s"), &c, &two[..1], &two[1..], at);
                assert_eq!(tab_ids(&a, "s").0, strs(&["x"]));
            } else {
                report_in((&mut a, "s"), &c, &[], &two[1..], at);
                report_in((&mut a, "u"), &c, &[], &two[..1], at);
                assert_eq!(tab_ids(&a, "u").1, strs(&["x"]));
            }
        }
    }

    #[test]
    fn a_tab_an_older_version_brought_back_after_its_close_closes_again() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        for (id, revived_by) in [("t", "old"), ("own", "b")] {
            a.edit(id, Kind::TodayTab, "space", json!("s"), T0);
            let stamp = |n, device| Stamp::new(T0 + 1, n, device);
            a.records.delete(id, Kind::TodayTab, stamp(0, "b"));
            a.records.revive(id, Kind::TodayTab, stamp(1, revived_by));
            assert!(!a.records().get(id).unwrap().is_deleted());
        }
        assert!(a.close_reopened_tabs(T0 + MIN));
        assert!(a.records().get("t").unwrap().is_deleted());
        // The device that closed it opened it again itself.
        assert!(!a.records().get("own").unwrap().is_deleted());
        assert!(!a.close_reopened_tabs(T0 + 2 * MIN));
    }

    /// A tab in group `g`.
    fn grouped(id: &str, link: &str) -> crate::sync::pinned::PinnedTab {
        crate::sync::pinned::PinnedTab {
            group: Some(crate::sync::pinned::Group {
                id: "g".into(),
                title: "G".into(),
                color: 1,
            }),
            ..ptab(id, link)
        }
    }

    #[test]
    fn a_tab_opened_in_a_group_another_device_ended_stays_open_outside_it() {
        let c = FakeCrypto::default();
        let (mut a, mut b, mut route, two) = two_with_tabs(&c);
        let mut tabs = vec![grouped("x", "https://x/"), grouped("y", "https://y/")];
        report_in((&mut a, "s"), &c, &[], &tabs, T0 + MIN);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + MIN, 1);
        apply_in((&mut b, "s"), &c, T0 + MIN);
        // b opens t in the group; a ends it a moment later, before it reads that.
        tabs.push(grouped("t", "https://t/"));
        report_in((&mut b, "s"), &c, &[], &tabs, T0 + 3 * MIN);
        report_in((&mut a, "s"), &c, &[], &two, T0 + 3 * MIN + 1000);
        settle(&c, &mut route, &mut [&mut b, &mut a], T0 + 4 * MIN, 2);
        for e in [&mut a, &mut b] {
            assert_eq!(tab_ids(e, "s").1.len(), 3);
            let (_, today) = apply_in((e, "s"), &c, T0 + 5 * MIN);
            assert!(today.iter().all(|t| t.group.is_none()));
            // Nor does it go with the group's record, a year later.
            e.prune(T0 + TOMBSTONE_MILLIS + DAYS);
            assert!(e.records().get("g").is_none());
            assert!(e.records().get("t").is_some());
        }
    }

    #[test]
    fn a_page_opened_again_as_its_tab_moves_to_another_space_is_a_tab_of_its_own() {
        use crate::sync::tabs::{mirror_tabs, Parts};
        let c = FakeCrypto::default();
        let (mut a, mut b, mut route, two) = two_with_tabs(&c);
        report_in((&mut a, "u"), &c, &[], &[], T0 + 2);
        // x moves to u, and its page is opened again in s before the next report.
        let part = |today: &[crate::sync::pinned::PinnedTab]| Parts {
            pinned: Some(vec![]),
            today: Some(today.to_vec()),
        };
        let s = part(&[two[1].clone(), ptab("n", "https://x/")]);
        let now = T0 + 2 * MIN;
        let (s, _) = mirror_tabs(&mut a, &c, "s", &s, &strs(&["x"]), false, now);
        let u = part(&two[..1]);
        mirror_tabs(&mut a, &c, "u", &u, &strs(&["y", "n"]), false, now);
        assert_eq!(s.today.unwrap()[1].id, "n");
        settle(&c, &mut route, &mut [&mut a, &mut b], now, 1);
        assert_eq!(tab_ids(&b, "s").1, strs(&["y", "n"]));
        assert_eq!(tab_ids(&b, "u").1, strs(&["x"]));
        // A window restored with a copy of y in u: the copy is another tab, and y stays in s.
        let copy = part(&[two[0].clone(), two[1].clone()]);
        let (copy, _) = mirror_tabs(&mut a, &c, "u", &copy, &strs(&["y", "n"]), false, now + MIN);
        assert_ne!(copy.today.unwrap()[1].id, "y");
        assert_eq!(tab_ids(&a, "s").1, strs(&["y", "n"]));
        // Moved to u elsewhere, and applied here in u first: s's report from before says nothing.
        report_in(
            (&mut b, "s"),
            &c,
            &[],
            &[ptab("n", "https://x/")],
            now + 2 * MIN,
        );
        report_in((&mut b, "u"), &c, &[], &two, now + 2 * MIN);
        settle(&c, &mut route, &mut [&mut b, &mut a], now + 2 * MIN, 1);
        apply_in((&mut a, "u"), &c, now + 3 * MIN);
        let before = part(&[two[1].clone(), ptab("n", "https://x/")]);
        let held = strs(&["x", "y"]);
        mirror_tabs(&mut a, &c, "s", &before, &held, false, now + 3 * MIN);
        assert_eq!(tab_ids(&a, "s").1, strs(&["n"]));
    }

    #[test]
    fn pinning_a_tab_where_only_one_part_syncs_changes_nothing_elsewhere() {
        use crate::sync::tabs::{mirror_tabs, Parts};
        let c = FakeCrypto::default();
        let (mut a, mut b, mut route, two) = two_with_tabs(&c);
        // b's open tabs don't sync any more; it pins x.
        let pinned = |tabs: &[crate::sync::pinned::PinnedTab]| Parts {
            pinned: Some(tabs.to_vec()),
            today: None,
        };
        let now = T0 + MIN;
        let (got, _) = mirror_tabs(
            &mut b,
            &c,
            "s",
            &pinned(&two[..1]),
            &strs(&["y"]),
            false,
            now,
        );
        let id = got.pinned.unwrap()[0].id.clone();
        assert_ne!(id, "x");
        settle(&c, &mut route, &mut [&mut b, &mut a], now, 1);
        assert_eq!(tab_ids(&a, "s"), (vec![id.clone()], strs(&["x", "y"])));
        // Unpinned elsewhere, and reported here once more before that is applied: still the same.
        let unpinned = [ptab(&id, "https://x/"), two[0].clone(), two[1].clone()];
        apply_in((&mut a, "s"), &c, now + 1);
        report_in((&mut a, "s"), &c, &[], &unpinned, now + MIN);
        settle(&c, &mut route, &mut [&mut a, &mut b], now + MIN, 1);
        let again = pinned(&[ptab(&id, "https://x/")]);
        let (got, _) = mirror_tabs(&mut b, &c, "s", &again, &strs(&["y"]), false, now + 2 * MIN);
        assert_eq!(got.pinned.unwrap()[0].id, id);
        assert_eq!(tab_ids(&b, "s").0, strs(&[]));
    }

    /// Bookmarks `ids` of profile p, in order.
    fn bookmarks(ids: &[&str]) -> Vec<crate::sync::mirror::LocalNode> {
        ids.iter().map(|id| bookmark(id, "p")).collect()
    }

    fn report_bookmarks(
        e: &mut Engine,
        nodes: &[crate::sync::mirror::LocalNode],
        report: Report,
        now: u64,
    ) -> bool {
        let value = json!("p");
        let scope = Some(Scope {
            field: "profile",
            value: &value,
        });
        e.mirror_local("bm", nodes, &[Kind::Bookmark], scope, report, now)
    }

    fn order(e: &Engine) -> Vec<String> {
        let value = json!("p");
        let scope = Some(Scope {
            field: "profile",
            value: &value,
        });
        mirror::target(e.records(), &[Kind::Bookmark], scope)
            .into_iter()
            .map(|n| n.id)
            .collect()
    }

    /// Two devices with bookmarks b1 to b4, both applied; then a puts them in order `ids`, which
    /// b has read and not applied.
    fn two_with_an_order(c: &FakeCrypto, ids: &[&str]) -> (Engine, Engine, Route) {
        let mut route = Route::default();
        let (mut a, mut b) = (registered(c, "a", T0), registered(c, "b", T0));
        let all = bookmarks(&["b1", "b2", "b3", "b4"]);
        report_bookmarks(&mut a, &all, Report::Changed, T0);
        settle(c, &mut route, &mut [&mut a, &mut b], T0, 1);
        report_bookmarks(&mut b, &all, Report::Applied, T0 + 1);
        report_bookmarks(&mut a, &bookmarks(ids), Report::Changed, T0 + MIN);
        settle(c, &mut route, &mut [&mut a, &mut b], T0 + MIN, 1);
        assert_eq!(order(&b), ids);
        (a, b, route)
    }

    #[test]
    fn an_order_made_elsewhere_outlasts_a_change_here_that_moves_nothing() {
        let c = FakeCrypto::default();
        let now = T0 + 2 * MIN;
        // A rename, where the other device deleted one too.
        let (_, mut b, _) = two_with_an_order(&c, &["b4", "b1", "b3"]);
        let mut renamed = bookmarks(&["b1", "b2", "b3", "b4"]);
        renamed[0].fields.insert("title".into(), json!("New"));
        report_bookmarks(&mut b, &renamed, Report::Changed, now);
        assert_eq!(order(&b), ["b4", "b1", "b3"]);
        assert_eq!(title(&b, "b1").as_deref(), Some("New"));
        // One removed here.
        let (_, mut b, _) = two_with_an_order(&c, &["b4", "b3", "b2", "b1"]);
        let removed = bookmarks(&["b1", "b3", "b4"]);
        report_bookmarks(&mut b, &removed, Report::Changed, now);
        assert_eq!(order(&b), ["b4", "b3", "b1"]);
        // One added here goes right after the one before it, wherever that is now; first, right
        // before the next.
        let (_, mut b, _) = two_with_an_order(&c, &["b4", "b3", "b2", "b1"]);
        let added = bookmarks(&["b1", "b2", "n", "b3", "b4"]);
        report_bookmarks(&mut b, &added, Report::Changed, now);
        assert_eq!(order(&b), ["b4", "b3", "b2", "n", "b1"]);
        let (_, mut b, _) = two_with_an_order(&c, &["b4", "b3", "b2", "b1"]);
        let first = bookmarks(&["n", "m", "b1", "b2", "b3", "b4"]);
        report_bookmarks(&mut b, &first, Report::Changed, now);
        assert_eq!(order(&b), ["b4", "b3", "b2", "n", "m", "b1"]);
        // One moved here moves, and only that one.
        let (_, mut b, _) = two_with_an_order(&c, &["b2", "b1", "b3", "b4"]);
        let moved = bookmarks(&["b1", "b2", "b4", "b3"]);
        report_bookmarks(&mut b, &moved, Report::Changed, now);
        assert_eq!(order(&b), ["b2", "b4", "b1", "b3"]);
        assert_eq!(b.pending.records().count(), 1);
    }

    /// Random edits of a list alone keep its order, and an edit here that moves nothing never
    /// changes the order another device gave the rest.
    #[test]
    fn random_lists_keep_their_order_and_the_one_made_elsewhere() {
        let c = FakeCrypto::default();
        let mut seed = 7u64;
        let mut random = move |n: usize| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            (seed % n.max(1) as u64) as usize
        };
        for round in 0..300 {
            let mut e = registered(&c, "a", T0);
            let mut ids: Vec<String> = (0..6).map(|i| format!("b{i}")).collect();
            let nodes =
                |ids: &[String]| bookmarks(&ids.iter().map(String::as_str).collect::<Vec<_>>());
            report_bookmarks(&mut e, &nodes(&ids), Report::Changed, T0);
            for step in 0..8 {
                match random(3) {
                    0 => ids.insert(random(ids.len() + 1), format!("n{round}-{step}")),
                    1 if !ids.is_empty() => drop(ids.remove(random(ids.len()))),
                    _ if !ids.is_empty() => {
                        let id = ids.remove(random(ids.len()));
                        ids.insert(random(ids.len() + 1), id);
                    }
                    _ => {}
                }
                report_bookmarks(&mut e, &nodes(&ids), Report::Changed, T0 + step + 1);
                assert_eq!(order(&e), ids, "round {round}");
            }
            // The records take another order; here one is added and one removed.
            let mut theirs = ids.clone();
            for at in (1..theirs.len()).rev() {
                theirs.swap(at, random(at + 1));
            }
            let keys = crate::sync::position::spread(None, None, theirs.len());
            for (id, key) in theirs.iter().zip(keys) {
                e.edit(id, Kind::Bookmark, "position", json!(key), T0 + MIN);
            }
            ids.insert(random(ids.len() + 1), "here".into());
            let gone = ids.remove(random(ids.len()));
            report_bookmarks(&mut e, &nodes(&ids), Report::Changed, T0 + 2 * MIN);
            let got: Vec<String> = order(&e).into_iter().filter(|id| id != "here").collect();
            theirs.retain(|id| *id != gone);
            assert_eq!(got, theirs, "round {round}");
        }
    }

    #[test]
    fn the_first_report_after_the_update_writes_nothing_old_over_newer_values() {
        let c = FakeCrypto::default();
        let (_, b, _) = two_with_an_order(&c, &["b4", "b1", "b2", "b3"]);
        let mut b = b;
        b.edit("b1", Kind::Bookmark, "title", json!("Theirs"), T0 + MIN);
        settle_bases(&mut b);
        // As the version before saved it: the trees as they were last sent, and no bases.
        let mut saved: Value = serde_json::from_str(&b.save()).unwrap();
        let bases = saved.as_object_mut().unwrap().remove("bases").unwrap();
        saved["mirrors"] = bases;
        let load = |saved: &str| Engine::load(saved, b.device_key().clone(), b.all_keys()).unwrap();
        let mut b2 = load(&saved.to_string());
        let mut here = bookmarks(&["b1", "b2", "b3", "b4"]);
        here[1].fields.insert("title".into(), json!("Ours"));
        here.remove(2);
        report_bookmarks(&mut b2, &here, Report::Changed, T0 + 2 * MIN);
        assert_eq!(title(&b2, "b1").as_deref(), Some("Theirs"));
        // What did change here goes up; what is missing here isn't deleted.
        assert_eq!(title(&b2, "b2").as_deref(), Some("Ours"));
        assert_eq!(order(&b2), ["b4", "b1", "b2", "b3"]);
        // Killed before the bases settled, it still knows what it sent; once they have, it has
        // its base.
        let again = load(&b2.save());
        assert!(again.mirror_base("bm").is_none() && again.sent.contains_key("bm"));
        settle_bases(&mut b2);
        let settled = load(&b2.save());
        assert!(settled.mirror_base("bm").is_some() && settled.sent.is_empty());
        // A lost store meets the group without it.
        assert!(load(&saved.to_string()).forget_base("bm"));
        saved["mirrors"] = json!([]);
        let err = Engine::load(&saved.to_string(), b.device_key().clone(), b.all_keys());
        assert_eq!(err.unwrap_err(), LoadError("mirrors".into()));
    }

    #[test]
    fn what_the_group_deleted_and_forgot_doesnt_come_back() {
        let c = FakeCrypto::default();
        let (_, mut b, _) = two_with_an_order(&c, &["b1", "b3", "b4"]);
        // Its bookmarks weren't applied for over a year.
        b.prune(T0 + TOMBSTONE_MILLIS + DAYS);
        assert!(b.records().get("b2").is_none());
        let all = bookmarks(&["b1", "b2", "b3", "b4"]);
        report_bookmarks(&mut b, &all, Report::Changed, T0 + TOMBSTONE_MILLIS + DAYS);
        assert_eq!(order(&b), ["b1", "b3", "b4"]);
    }

    #[test]
    fn a_change_in_a_deleted_profile_goes_up_once_the_profile_is_kept() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        a.edit("p", Kind::Profile, "name", json!("Work"), T0);
        let space = |id: &str, profile: &str, name: &str| crate::sync::mirror::LocalNode {
            id: id.into(),
            kind: Kind::Space,
            parent: None,
            fields: [
                ("name".to_string(), json!(name)),
                ("profile".to_string(), json!(profile)),
            ]
            .into(),
        };
        let report = |a: &mut Engine, nodes: &[_], now| {
            a.mirror_local("spaces", nodes, &[Kind::Space], None, Report::Changed, now)
        };
        report(&mut a, &[space("s", "p", "Old")], T0);
        a.delete("p", Kind::Profile, T0 + 1);
        // Renamed, and another made, before the shell keeps the profile under a new id.
        let now = [space("s", "p", "New"), space("t", "p", "Made")];
        report(&mut a, &now, T0 + 2);
        let new = a.renew_profile(&c, "p", T0 + 3).unwrap();
        report(
            &mut a,
            &now.map(|mut n| {
                n.fields.insert("profile".into(), json!(new));
                n
            }),
            T0 + 4,
        );
        for (id, name) in [("s", "New"), ("t", "Made")] {
            let r = a.records().get(id).unwrap();
            assert_eq!(r.text("name"), Some(name));
            assert_eq!(r.text("profile"), Some(new.as_str()));
        }
    }

    #[test]
    fn a_profile_the_group_deleted_before_this_device_joined_is_kept_under_a_new_id() {
        let c = FakeCrypto::default();
        let local = |id: &str| {
            [crate::sync::profiles::Profile {
                id: id.into(),
                name: "Work".into(),
            }]
        };
        let deleted = |c: &FakeCrypto| {
            let (mut a, mut b, mut route) = with_profile(c);
            a.delete("p", Kind::Profile, T0 + MIN);
            settle(c, &mut route, &mut [&mut a, &mut b], T0 + MIN, 1);
            b
        };
        let new = crate::sync::ids::derived(&c, "p");
        // It joined after the delete: its profile is its own, whatever is in it comes along.
        let mut b = deleted(&c);
        assert_eq!(
            b.meet_profiles(&c, &local("p"), T0 + 2 * MIN),
            (vec![new.clone()], true)
        );
        assert!(b.unconfirmed_profiles().is_empty());
        assert_eq!(
            b.records().get("bk").unwrap().text("profile"),
            Some(new.as_str())
        );
        // Ended before the shell saved the new id: the profile takes it again.
        assert_eq!(
            b.meet_profiles(&c, &local("p"), T0 + 3 * MIN),
            (vec![new.clone()], false)
        );
        // That one deleted too, before this browser started again: another new one.
        b.delete(&new, Kind::Profile, T0 + 4 * MIN);
        let next = crate::sync::ids::derived(&c, &new);
        assert_eq!(
            b.meet_profiles(&c, &local("p"), T0 + 5 * MIN),
            (vec![next.clone()], true)
        );
        assert!(!b.records().get(&next).unwrap().is_deleted());
        // The profile synced here before: it is to be deleted here too, with the state an older
        // version saved as well, and when this device is back after a year.
        let nodes = profiles::to_nodes(&local("p"));
        let mut had: Vec<Engine> = (0..3).map(|_| deleted(&c)).collect();
        had[0]
            .mirrors
            .insert("profile||".into(), Arc::new(nodes.clone()));
        had[1].sent.insert("profile||".into(), Arc::new(nodes));
        let record = had[2].records.get("p").unwrap().clone();
        had[2].before_away.merge(&record);
        for mut e in had {
            let same = (vec!["p".to_string()], false);
            assert_eq!(e.meet_profiles(&c, &local("p"), T0 + 2 * MIN), same);
            assert_eq!(e.unconfirmed_profiles(), ["p"]);
        }
    }

    #[test]
    fn a_missing_profile_is_never_taken_for_a_deleted_one() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let profile = |id: &str| crate::sync::mirror::LocalNode {
            id: id.into(),
            kind: Kind::Profile,
            parent: None,
            fields: [("name".to_string(), json!(id))].into(),
        };
        let two = [profile("p"), profile("q")];
        a.mirror_local(
            "profiles",
            &two,
            &[Kind::Profile],
            None,
            Report::Changed,
            T0,
        );
        a.mirror_local(
            "profiles",
            &two[..1],
            &[Kind::Profile],
            None,
            Report::Changed,
            T0 + 1,
        );
        assert!(!a.records().get("q").unwrap().is_deleted());
        assert!(a.delete("q", Kind::Profile, T0 + 2));
    }

    #[test]
    fn an_item_deleted_and_added_again_here_comes_back_when_meeting_the_group() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let item = [crate::sync::mirror::LocalNode {
            id: "e".into(),
            kind: Kind::Extension,
            parent: None,
            fields: [("name".to_string(), json!("E"))].into(),
        }];
        let kinds = [Kind::Extension];
        a.mirror_local("e", &item, &kinds, None, Report::Items, T0);
        a.delete("e", Kind::Extension, T0 + 1);
        a.forget_bases();
        a.mirror_local("e", &item, &kinds, None, Report::Items, T0 + 2);
        assert!(!a.records().get("e").unwrap().is_deleted());
    }

    #[test]
    fn a_delete_is_dated_no_earlier_than_what_this_device_knows_has_passed() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        a.edit("b", Kind::Bookmark, "title", json!("B"), T0);
        let read = T0 + 400 * DAYS;
        a.read_at = Some(read);
        // The clock was set back over a year; so was the stamps' clock.
        a.clock = Clock::new("a");
        a.delete("b", Kind::Bookmark, T0 + 1);
        assert_eq!(
            a.records()
                .get("b")
                .unwrap()
                .deleted
                .as_ref()
                .unwrap()
                .millis,
            read
        );
        a.prune(read);
        assert!(a.records().get("b").is_some());
    }

    #[test]
    fn saved_numbers_no_file_can_have_are_cut_and_the_state_loads() {
        let c = FakeCrypto::default();
        let a = registered(&c, "a", T0);
        let mut saved: Value = serde_json::from_str(&a.save()).unwrap();
        saved["merged"] = json!({"b": u64::MAX});
        saved["seq"] = json!(u64::MAX);
        let mut a = Engine::load(&saved.to_string(), a.device_key().clone(), a.all_keys()).unwrap();
        assert_eq!(a.merged()["b"], file::MAX_SEQ);
        a.edit("b", Kind::Bookmark, "title", json!("B"), T0);
        assert!(a.next_upload(&c, T0).is_some());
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
        assert_eq!(e.snapshot_due(T0), None);
        // Half the snapshot's size: due.
        for seq in 6..=30 {
            e.sizes.insert(format!("c{seq:02}"), 20_000);
        }
        assert!(e.snapshot_due(T0).is_some());
        // Big enough but too few files: not yet.
        let mut few = device(&c, "a");
        let n = 5 + SNAPSHOT_AFTER_FILES as u64;
        with_files(&mut few, n - 1, &[("s", snap("b", 5, T0, 1))]);
        few.sizes.insert("s".into(), 1_000_000);
        for seq in 6..n {
            few.sizes.insert(format!("c{seq:02}"), 1_000_000);
        }
        assert_eq!(few.snapshot_due(T0), None);
        // The twentieth: due.
        few.files.insert(format!("c{n:02}"), change("b", n, 1));
        few.merged.insert("b".into(), n);
        assert!(few.snapshot_due(T0).is_some());
    }

    #[test]
    fn a_snapshot_comes_after_enough_change_files_whatever_their_size() {
        let c = FakeCrypto::default();
        let mut e = device(&c, "a");
        let n = 5 + SNAPSHOT_AFTER_FILES_ANY_SIZE as u64;
        with_files(&mut e, n - 1, &[("s", snap("b", 5, T0, 1))]);
        e.sizes.insert("s".into(), u64::MAX);
        assert_eq!(e.snapshot_due(T0), None);
        e.files.insert("last".into(), change("b", n, 1));
        e.merged.insert("b".into(), n);
        assert!(e.snapshot_due(T0).is_some());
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
        assert!(e.snapshot_due(T0).is_some());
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
    fn sizes_and_keys_of_files_are_saved_and_state_saved_without_them_loads() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let key = DeviceKey::generate(&c);
        let mut a = device_with(&c, "a", key.clone());
        changes(&c, &mut route, &mut a, 3, T0);
        // The three change files, not a's read marker.
        assert_eq!(a.sizes.len(), 3);
        assert_eq!(a.files.len(), 4);
        let loaded = Engine::load(&a.save(), key.clone(), vec![group(&c)]).unwrap();
        assert_eq!(loaded.sizes, a.sizes);
        assert_eq!(a.under.len(), 3);
        assert_eq!(loaded.under, a.under);
        let mut old: Value = serde_json::from_str(&a.save()).unwrap();
        for field in ["sizes", "under"] {
            old.as_object_mut().unwrap().remove(field);
        }
        let loaded = Engine::load(&old.to_string(), key.clone(), vec![group(&c)]).unwrap();
        assert!(loaded.sizes.is_empty() && loaded.under.is_empty());
        assert_eq!(loaded.files(), a.files());
        for (field, bad) in [
            ("sizes", json!("not a map")),
            ("under", json!("not a map")),
            ("under", json!({"file": "not a key"})),
        ] {
            let mut old = old.clone();
            old[field] = bad;
            assert!(Engine::load(&old.to_string(), key.clone(), vec![group(&c)]).is_err());
        }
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
        assert_eq!(e.snapshot_due(T0), None);
        let gone = e.deletions(T0 + 8 * DAYS);
        assert!(gone.contains(&"future".to_string()));
        assert!(!gone.contains(&"newer".to_string()));
        assert!(gone.contains(&"c25".to_string()) && !gone.contains(&"c26".to_string()));
    }

    #[test]
    fn the_hour_before_deleting_goes_by_when_this_device_saw_the_snapshot() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (device(&c, "a"), device(&c, "b"));
        // a's clock is two hours slow: its snapshot looks old as soon as it is up.
        let slow = T0 - 2 * HOUR;
        changes(&c, &mut route, &mut a, SNAPSHOT_AFTER_FILES, slow);
        assert!(a
            .files()
            .values()
            .any(|k| matches!(k, Known::Snapshot { .. })));
        route.read(&c, &mut b, T0);
        let covered = |gone: &[String]| {
            gone.iter()
                .filter(|n| matches!(b.files().get(*n), Some(Known::Change { .. })))
                .count()
        };
        assert_eq!(
            covered(&b.deletions(T0 + MIN)),
            0,
            "a device that listed them fetches them"
        );
        assert_eq!(
            covered(&b.deletions(T0 + SNAPSHOT_GRACE_MILLIS)),
            SNAPSHOT_AFTER_FILES
        );
        // Kept across a restart.
        let b2 = Engine::load(&b.save(), b.device_key().clone(), b.all_keys()).unwrap();
        assert_eq!(b2.deletions(T0 + MIN), b.deletions(T0 + MIN));
        let mut v: Value = serde_json::from_str(&b.save()).unwrap();
        v["seen"] = json!([1]);
        let loaded = Engine::load(&v.to_string(), b.device_key().clone(), b.all_keys());
        assert_eq!(loaded.err(), Some(LoadError("seen".into())));
    }

    #[test]
    fn a_device_whose_clock_runs_ahead_still_shows_as_away() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        // a's clock is a year fast when it writes its read marker.
        route.sync(&c, &mut a, T0 + 365 * DAY);
        route.sync(&c, &mut b, T0);
        let a_info = |now| b.devices(now).into_iter().find(|d| d.id == "a").unwrap();
        assert_eq!(a_info(T0).last_synced, Some(T0));
        assert!(a_info(T0 + INACTIVE_MILLIS + 1).inactive);
    }

    #[test]
    fn old_epoch_change_files_no_snapshot_covers_stay_after_the_epoch_changes() {
        let c = FakeCrypto::default();
        let mut e = device(&c, "a");
        start_epoch(&mut e, EpochKeys::derive(&c, 2, [9; 32]), 0);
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
    fn an_old_epoch_snapshot_with_more_than_the_newest_stays_after_the_epoch_changes() {
        let c = FakeCrypto::default();
        let mut e = device(&c, "a");
        start_epoch(&mut e, EpochKeys::derive(&c, 2, [9; 32]), 0);
        // b's changes up to 5 are only in s1: the new epoch's snapshot has them up to 2.
        let marker = Known::Marker {
            device: "a".into(),
            merged: Seqs::new(),
            time: T0,
            epoch: 2,
        };
        with_files(
            &mut e,
            0,
            &[
                ("s1", snap("b", 5, T0, 1)),
                ("s2", snap("b", 2, T0 + MIN, 2)),
                ("m2", marker),
            ],
        );
        assert_eq!(e.deletions(T0 + 2 * MIN), Vec::<String>::new());
        assert_eq!(e.deletions(T0 + 2 * HOUR), Vec::<String>::new());
        // Once the newest has them too, it goes.
        e.files.insert("s3".into(), snap("b", 5, T0 + 3 * MIN, 2));
        assert!(e.deletions(T0 + 4 * MIN).contains(&"s1".to_string()));
    }

    #[test]
    fn a_change_uploaded_as_a_new_epoch_begins_is_never_lost() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut gone, mut asleep) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "x", T0),
            registered(&c, "z", T0),
        );
        let all = &mut [&mut a, &mut b, &mut gone, &mut asleep];
        settle(&c, &mut route, all, T0, 3);
        // b is one change file short of a snapshot; everyone reads them, and z sleeps.
        let t = T0 + HOUR;
        let changes = |e: &Engine| {
            let of_change = |k: &&Known| matches!(k, Known::Change { .. });
            e.files().values().filter(of_change).count()
        };
        while changes(&b) < SNAPSHOT_AFTER_FILES - 1 {
            let id = format!("b{}", changes(&b));
            b.edit(&id, Kind::Bookmark, "title", json!("t"), t);
            route.sync(&c, &mut b, t);
        }
        route.sync(&c, &mut a, t);
        route.sync(&c, &mut asleep, t);
        // a removes x, and reads; before its key file is up, b uploads one more change and,
        // with it, a snapshot of the old epoch; a's of the new one lacks that change.
        let t = t + MIN;
        a.remove("x", t);
        route.read(&c, &mut a, t);
        b.edit("only", Kind::Bookmark, "title", json!("Only here"), t);
        assert!(route.sync(&c, &mut b, t).contains(&UploadKind::Snapshot));
        let written = route.write(&c, &mut a, t);
        assert_eq!(written[..2], [UploadKind::Keys, UploadKind::Snapshot]);
        // Both check often until b's snapshot is an hour old, and z wakes the next day.
        for m in (2..70).step_by(2) {
            route.sync(&c, &mut a, t + m * MIN);
            route.sync(&c, &mut b, t + m * MIN);
        }
        settle(
            &c,
            &mut route,
            &mut [&mut asleep, &mut a, &mut b],
            t + DAY,
            3,
        );
        // A new device still finds it.
        let mut new = Engine::joined("n", DeviceKey::generate(&c), a.all_keys()).unwrap();
        route.read(&c, &mut new, t + DAY + HOUR);
        assert_eq!(title(&new, "only").as_deref(), Some("Only here"));
    }

    #[test]
    fn a_read_marker_from_a_clock_that_ran_ahead_is_replaced_once_the_clock_is_right() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        // For one check a's clock is a year ahead, and it says so in its marker.
        let kinds = route.sync(&c, &mut a, T0 + 365 * DAY);
        assert_eq!(kinds, [UploadKind::Marker]);
        route.sync(&c, &mut b, T0 + DAY);
        let seen_by = |e: &Engine, now: u64| {
            let list = e.devices(now);
            list.into_iter().find(|d| d.id == "a").unwrap()
        };
        assert!(seen_by(&b, T0 + DAY).wrong_clock);
        // Right again, it writes the next one at once, only one, and the other goes.
        let t = T0 + DAY + HOUR;
        assert_eq!(route.sync(&c, &mut a, t), [UploadKind::Marker]);
        assert!(route.sync(&c, &mut a, t + MIN).is_empty());
        let own = |k: &&Known| matches!(k, Known::Marker { device, .. } if device == "a");
        assert_eq!(a.files().values().filter(own).count(), 1);
        route.sync(&c, &mut b, t + 2 * MIN);
        for e in [&a, &b] {
            let a = seen_by(e, t + 2 * MIN);
            assert_eq!((a.wrong_clock, a.last_synced), (false, Some(t)));
        }
        // And one a day after that, so it never looks inactive.
        for d in 1..100 {
            let kinds = route.sync(&c, &mut a, t + d * DAY);
            assert!(kinds.contains(&UploadKind::Marker), "day {d}");
        }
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
        assert!(!a.rotation_due(T0) && !b.rotation_due(T0));
    }

    #[test]
    fn the_last_epoch_number_starts_no_new_epoch() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        // A key file someone wrote with the largest epoch number.
        start_epoch(&mut a, EpochKeys::derive(&c, u32::MAX, [5; 32]), 1);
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
        // b edits what a stamped ahead: its clock stays right in every list.
        b.edit("a", Kind::Device, DEVICE_NAME, json!("A"), T0 + MIN);
        route.sync(&c, &mut b, T0 + MIN);
        route.sync(&c, &mut a, T0 + 3 * DAY + MIN);
        assert!(b
            .devices(T0 + MIN)
            .iter()
            .any(|d| d.id == "b" && !d.wrong_clock));
        assert!(a
            .devices(T0 + 3 * DAY + MIN)
            .iter()
            .any(|d| d.id == "b" && !d.wrong_clock));
        // A device whose clock went back after it wrote: its own is wrong.
        assert!(a.devices(T0).iter().any(|d| d.id == "a" && d.wrong_clock));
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
        assert_eq!(a.remove("c", T0 + HOUR), Some(hash("c")));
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
        // b can't tell who else a's went to, so its own removal is over only with an epoch it
        // starts.
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR, 3);
        assert_eq!(a.current_keys(), b.current_keys());
        assert_eq!((epoch_of(&a), a.all_keys().len()), (3, 4));
        // Each one's edits under either key reach the other.
        a.edit("from-a", Kind::Setting, "value", json!(1), T0 + 3 * HOUR);
        b.edit("from-b", Kind::Setting, "value", json!(2), T0 + 3 * HOUR);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 3 * HOUR, 2);
        assert!(a.records().get("from-b").is_some());
        assert!(b.records().get("from-a").is_some());

        // Both keys come back from the keychain.
        let loaded = Engine::load(&a.save(), DeviceKey::generate(&c), a.all_keys()).unwrap();
        assert_eq!(loaded.current_keys(), a.current_keys());
        assert_eq!(loaded.all_keys().len(), 4);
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
        assert!(!a.rotation_due(T0));
        a.records.set(
            "new",
            Kind::Device,
            DEVICE_LEFT,
            json!(true),
            Stamp::new(T0 + 1, 0, "new"),
        );
        assert!(a.rotation_due(T0));
    }

    fn hello(device: &str, key: &DeviceKey) -> crate::sync::pairing::Hello {
        crate::sync::pairing::Hello {
            device: device.into(),
            name: "Phone".into(),
            platform: "android".into(),
            public_key: key.public,
            token: Some([7; 32]),
            reads: Some(READS_FILE_VERSION),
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

    /// Three devices; the third is removed by `b` while `a` lets a new device in, so the new
    /// epoch's key file, made before `b` knew of it, isn't sealed to it.
    fn welcomed_during_an_epoch(
        c: &FakeCrypto,
        route: &mut Route,
    ) -> (Engine, Engine, Engine, Vec<Received>) {
        let (mut a, mut b, mut gone) = (
            registered(c, "a", T0),
            registered(c, "b", T0),
            registered(c, "c", T0),
        );
        settle(c, route, &mut [&mut a, &mut b, &mut gone], T0, 2);
        let key = DeviceKey::generate(c);
        a.admit(c, &hello("new", &key), T0 + HOUR);
        let mut new = Engine::welcomed(
            "new",
            key.clone(),
            a.give_keys(&key.public),
            Some(a.device_key().public),
        )
        .unwrap();
        new.register("Phone", "android", &hash("new"), T0 + HOUR);
        b.remove("c", T0 + HOUR);
        route.sync(c, &mut b, T0 + HOUR);
        assert_eq!(epoch_of(&b), 2);
        let read = route.read(c, &mut new, T0 + HOUR + MIN);
        route.write(c, &mut new, T0 + HOUR + MIN);
        (a, b, new, read)
    }

    #[test]
    fn a_device_let_in_while_an_epoch_starts_gets_its_key_from_who_let_it_in() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut new, read) = welcomed_during_an_epoch(&c, &mut route);
        // The epoch's key file came before anyone but `a` knew of it: not a removal.
        assert!(!read.contains(&Received::Removed), "{read:?}");
        assert_eq!(epoch_of(&new), 1);
        // a reads the new epoch and sees the device it let in has no key of it: it seals the
        // key to it.
        let kinds = route.sync(&c, &mut a, T0 + HOUR + 2 * MIN);
        assert!(kinds.contains(&UploadKind::Keys), "{kinds:?}");
        assert_eq!(epoch_of(&a), 2);
        // Once only.
        assert!(!route
            .sync(&c, &mut a, T0 + HOUR + 3 * MIN)
            .contains(&UploadKind::Keys));
        route.sync(&c, &mut new, T0 + HOUR + 4 * MIN);
        assert_eq!(new.current_keys(), b.current_keys());
        // What it wrote meanwhile under the replaced key, the others refused: it writes it again.
        new.edit("n", Kind::Setting, "value", json!(1), T0 + HOUR + 5 * MIN);
        a.edit("x", Kind::Setting, "value", json!(2), T0 + HOUR + 5 * MIN);
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut new],
            T0 + HOUR + 5 * MIN,
            2,
        );
        for e in [&a, &b] {
            assert!(e.records().get("n").is_some(), "{}", e.device());
            assert!(
                e.devices(T0 + 2 * HOUR).iter().any(|d| d.id == "new"),
                "{}",
                e.device()
            );
        }
        assert!(new.records().get("x").is_some());
        // b sealed the key to it too, but nobody took that one: the epoch has one key.
        assert_eq!(a.current_keys(), new.current_keys());
        assert!(!new.is_removed());
    }

    #[test]
    fn a_key_file_written_before_its_writer_knew_of_a_device_doesnt_remove_it() {
        // b starts an epoch, removing c, while a lets a new device in. b writes the key file
        // before reading a's file with the new device's record, but it lands after: the route
        // says the group knew of the device before the key file, yet its writer didn't.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut gone) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "c", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut gone], T0, 2);
        let key = DeviceKey::generate(&c);
        a.admit(&c, &hello("new", &key), T0 + HOUR);
        let mut new = Engine::welcomed(
            "new",
            key.clone(),
            a.give_keys(&key.public),
            Some(a.device_key().public),
        )
        .unwrap();
        new.register("Phone", "android", &hash("new"), T0 + HOUR);
        b.remove("c", T0 + HOUR);
        let upload = b.next_upload(&c, T0 + HOUR).unwrap();
        assert_eq!(upload.kind, UploadKind::Keys);
        route.sync(&c, &mut a, T0 + HOUR);
        let read = route.read(&c, &mut new, T0 + HOUR + MIN);
        assert!(!read.contains(&Received::Removed), "{read:?}");
        assert!(new.known().is_some());
        let cursor = route.put(&upload.name, upload.bytes);
        b.uploaded(cursor);
        route.write(&c, &mut b, T0 + HOUR + MIN);
        let read = route.read(&c, &mut new, T0 + HOUR + 2 * MIN);
        assert!(!read.contains(&Received::Removed), "{read:?}");
        assert!(!new.is_removed());
        // a seals it the key, as for a device the group didn't know of yet.
        let kinds = route.sync(&c, &mut a, T0 + HOUR + 3 * MIN);
        assert!(kinds.contains(&UploadKind::Keys), "{kinds:?}");
        assert_eq!(epoch_of(&a), 2);
        route.sync(&c, &mut new, T0 + HOUR + 4 * MIN);
        assert_eq!(new.current_keys(), b.current_keys());
        assert_eq!(epoch_of(&new), 2);
        // It counts in the epoch's record now, so removing it starts a new epoch, and that key
        // file, whose writer knew of it, removes it.
        route.sync(&c, &mut b, T0 + 2 * HOUR);
        let record = b.records().get(&epoch_record_id(2)).unwrap();
        assert_eq!(record.value("member:new"), Some(&json!(true)));
        assert!(b.remove("new", T0 + 2 * HOUR).is_some());
        route.sync(&c, &mut b, T0 + 2 * HOUR);
        assert_eq!(epoch_of(&b), 3);
        let read = route.read(&c, &mut new, T0 + 2 * HOUR + MIN);
        assert!(read.contains(&Received::Removed), "{read:?}");
        assert_eq!(epoch_of(&new), 2);
    }

    #[test]
    fn only_the_device_that_let_a_new_one_in_seals_it_the_epochs_key() {
        // As above, but b, which started the epoch, checks again before a: it learns of the new
        // device too, but leaves it to a, the only device it takes the key from.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut gone) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "c", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut gone], T0, 2);
        let key = DeviceKey::generate(&c);
        a.admit(&c, &hello("new", &key), T0 + HOUR);
        let mut new = Engine::welcomed(
            "new",
            key.clone(),
            a.give_keys(&key.public),
            Some(a.device_key().public),
        )
        .unwrap();
        new.register("Phone", "android", &hash("new"), T0 + HOUR);
        b.remove("c", T0 + HOUR);
        let upload = b.next_upload(&c, T0 + HOUR).unwrap();
        route.sync(&c, &mut a, T0 + HOUR);
        let cursor = route.put(&upload.name, upload.bytes);
        b.uploaded(cursor);
        route.write(&c, &mut b, T0 + HOUR + MIN);
        let record = |e: &Engine| {
            e.records()
                .get(&epoch_record_id(2))
                .and_then(|r| r.value("member:new").cloned())
        };
        let kinds = route.sync(&c, &mut b, T0 + HOUR + 2 * MIN);
        assert!(!kinds.contains(&UploadKind::Keys), "{kinds:?}");
        assert_eq!(record(&b), None);
        let kinds = route.sync(&c, &mut a, T0 + HOUR + 3 * MIN);
        assert!(kinds.contains(&UploadKind::Keys), "{kinds:?}");
        assert_eq!(record(&a), Some(json!(true)));
        let read = route.read(&c, &mut new, T0 + HOUR + 4 * MIN);
        assert!(!read.contains(&Received::Removed), "{read:?}");
        assert_eq!(new.current_keys(), b.current_keys());
        assert_eq!(epoch_of(&new), 2);
    }

    #[test]
    fn a_device_let_in_by_an_older_version_and_left_out_of_an_epoch_was_removed() {
        // Its welcome doesn't say who let it in, so it takes a key sealed again from no one: it
        // can't tell an epoch that began meanwhile from its own removal.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut gone) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "c", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut gone], T0, 2);
        let key = DeviceKey::generate(&c);
        a.admit(&c, &hello("new", &key), T0 + HOUR);
        let by = T0 + HOUR + 1;
        a.edit("new", Kind::Device, DEVICE_LET_IN_BY, Value::Null, by);
        let mut new = Engine::welcomed("new", key.clone(), a.give_keys(&key.public), None).unwrap();
        b.remove("c", T0 + HOUR);
        let upload = b.next_upload(&c, T0 + HOUR).unwrap();
        route.sync(&c, &mut a, T0 + HOUR);
        let cursor = route.put(&upload.name, upload.bytes);
        b.uploaded(cursor);
        route.write(&c, &mut b, T0 + HOUR + MIN);
        for e in [&mut a, &mut b] {
            let kinds = route.sync(&c, e, T0 + HOUR + 2 * MIN);
            assert!(!kinds.contains(&UploadKind::Keys), "{kinds:?}");
        }
        let read = route.read(&c, &mut new, T0 + HOUR + 3 * MIN);
        assert!(read.contains(&Received::Removed), "{read:?}");
    }

    #[test]
    fn a_key_file_sealing_the_key_to_another_waiting_device_doesnt_remove_one() {
        // a lets x in and c lets y in while b starts an epoch removing d. a seals the key to x
        // alone, past where y's record came: that says nothing of y, which waits for c.
        let cr = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut c, mut gone) = (
            registered(&cr, "a", T0),
            registered(&cr, "b", T0),
            registered(&cr, "c", T0),
            registered(&cr, "d", T0),
        );
        settle(
            &cr,
            &mut route,
            &mut [&mut a, &mut b, &mut c, &mut gone],
            T0,
            2,
        );
        let (kx, ky) = (DeviceKey::generate(&cr), DeviceKey::generate(&cr));
        a.admit(&cr, &hello("x", &kx), T0 + HOUR);
        a.give_keys(&kx.public);
        c.admit(&cr, &hello("y", &ky), T0 + HOUR);
        let mut y = Engine::welcomed(
            "y",
            ky.clone(),
            c.give_keys(&ky.public),
            Some(c.device_key().public),
        )
        .unwrap();
        y.register("Phone", "android", &hash("y"), T0 + HOUR);
        b.remove("d", T0 + HOUR);
        let upload = b.next_upload(&cr, T0 + HOUR).unwrap();
        route.sync(&cr, &mut c, T0 + HOUR);
        route.sync(&cr, &mut a, T0 + HOUR);
        let cursor = route.put(&upload.name, upload.bytes);
        b.uploaded(cursor);
        route.write(&cr, &mut b, T0 + HOUR + MIN);
        let kinds = route.sync(&cr, &mut a, T0 + HOUR + 2 * MIN);
        assert!(kinds.contains(&UploadKind::Keys), "{kinds:?}");
        let read = route.read(&cr, &mut y, T0 + HOUR + 3 * MIN);
        assert!(!read.contains(&Received::Removed), "{read:?}");
        assert!(!y.is_removed());
        route.sync(&cr, &mut c, T0 + HOUR + 4 * MIN);
        route.sync(&cr, &mut y, T0 + HOUR + 5 * MIN);
        assert_eq!(y.current_keys(), b.current_keys());
    }

    #[test]
    fn a_device_waiting_for_its_key_reads_the_epochs_files_however_long_it_waits() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut new, _) = welcomed_during_an_epoch(&c, &mut route);
        b.edit("late", Kind::Setting, "value", json!(1), T0 + HOUR + MIN);
        let before = route.files.len();
        route.sync(&c, &mut b, T0 + HOUR + MIN);
        let late = route.files[before].0.name.clone();
        // The device that let it in is away for longer than a file is read again otherwise:
        // the epoch's files wait for the key.
        for i in 0..3 * READ_TRIES {
            route.sync(&c, &mut new, T0 + HOUR + 2 * MIN + u64::from(i));
            assert!(new.records().get("late").is_none());
            assert_eq!(new.files().get(&late), None);
            assert!(!new.files().values().any(|k| *k == Known::Unreadable));
        }
        route.sync(&c, &mut a, T0 + 2 * HOUR);
        // The key comes after the file it opens: read at the next check.
        route.sync(&c, &mut new, T0 + 2 * HOUR + MIN);
        assert_eq!(new.current_keys(), b.current_keys());
        route.sync(&c, &mut new, T0 + 2 * HOUR + 2 * MIN);
        assert!(new.records().get("late").is_some());
        assert!(!new.is_removed());
    }

    #[test]
    fn a_key_sealed_to_a_new_device_by_another_than_who_let_it_in_isnt_taken() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, b, mut new, _) = welcomed_during_an_epoch(&c, &mut route);
        // b seals it the key before a does (it read a's file with the device's record before
        // a's key file for it was up).
        let held = |epoch: u32| b.all_keys().into_iter().find(|k| k.epoch == epoch).unwrap();
        let from_b = keys::key_file_v4(
            &c,
            &held(1),
            &held(2),
            b.device_key(),
            &[new.device_key().public],
            b.cursor(),
        );
        route.put("from-b", from_b);
        route.sync(&c, &mut new, T0 + HOUR + 4 * MIN);
        assert_eq!(epoch_of(&new), 1);
        assert_eq!(new.files().get("from-b"), Some(&Known::Unreadable));
        // a's comes after, and is taken.
        route.sync(&c, &mut a, T0 + HOUR + 5 * MIN);
        route.sync(&c, &mut new, T0 + HOUR + 6 * MIN);
        assert_eq!(epoch_of(&new), 2);
        // A welcome from before admitters said who they were: nobody's is taken.
        let key = DeviceKey::generate(&c);
        let old = Engine::welcomed("old", key.clone(), a.give_keys(&key.public), None).unwrap();
        assert_eq!(old.admitter, None);
    }

    #[test]
    fn waiting_for_a_key_and_keys_sealed_to_others_are_saved() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, _b, new, _) = welcomed_during_an_epoch(&c, &mut route);
        route.sync(&c, &mut a, T0 + HOUR + 2 * MIN);
        let reload =
            |e: &Engine| Engine::load(&e.save(), e.device_key().clone(), e.all_keys()).unwrap();
        let (a2, new2) = (reload(&a), reload(&new));
        assert_eq!(a2.keys, a.keys);
        assert!(a2.keys.current().given.contains(&new.device_key().public));
        assert_eq!(new2.admitter, Some(a.device_key().public));
        assert_eq!(new2.known(), None);
        assert_eq!(new2.keys, new.keys);
        assert_eq!(new2.keys.lacking().map(|(epoch, _)| epoch), Some(2));
        assert_eq!(new2.waiting_since, Some(T0 + HOUR + MIN));
        // State saved before the engine kept them: the group knows of the device.
        let mut v: Value = serde_json::from_str(&new.save()).unwrap();
        for field in ["admitter", "known_at", "waiting_since"] {
            v.as_object_mut().unwrap().remove(field);
        }
        let old = Engine::load(&v.to_string(), new.device_key().clone(), new.all_keys()).unwrap();
        assert_eq!((old.known_at, old.admitter), (Some(0), None));
        for (field, bad) in [
            ("admitter", json!(5)),
            ("known_at", json!("x")),
            ("waiting_since", json!([1])),
            ("keys", json!({"known": []})),
            ("missed", json!([1])),
            ("v3_at", json!("x")),
        ] {
            let mut v: Value = serde_json::from_str(&new.save()).unwrap();
            v[field] = bad;
            let loaded = Engine::load(&v.to_string(), new.device_key().clone(), new.all_keys());
            assert_eq!(loaded.err(), Some(LoadError(field.into())));
        }
        // A route that lost its files: the key files' places are gone with them.
        let mut lost = new2;
        lost.route_lost();
        assert!(lost.keys.lacking().is_none() && lost.waiting_since.is_none());
        assert_eq!(lost.known(), None);
    }

    #[test]
    fn a_device_away_for_over_a_year_takes_the_groups_records_in_place_of_its_own() {
        use crate::sync::records::TOMBSTONE_MILLIS;
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (device(&c, "a"), device(&c, "b"));
        let bookmark = |e: &mut Engine, id: &str, now| {
            e.edit(id, Kind::Bookmark, "title", json!(id), now);
            e.edit(id, Kind::Bookmark, "url", json!("https://x/"), now);
        };
        for id in ["kept", "gone", "forgotten"] {
            bookmark(&mut a, id, T0);
        }
        route.sync(&c, &mut a, T0);
        route.sync(&c, &mut b, T0);
        // While a is away, b deletes two of them; a year on, the group forgets the deletes.
        b.delete("gone", Kind::Bookmark, T0 + HOUR);
        b.delete("forgotten", Kind::Bookmark, T0 + HOUR);
        route.sync(&c, &mut b, T0 + HOUR);
        let later = T0 + HOUR + TOMBSTONE_MILLIS + 1;
        b.snapshot_first = true;
        route.sync(&c, &mut b, later);
        route.sync(&c, &mut b, later + 2 * HOUR);
        assert!(b.records().get("gone").is_none());
        // a, offline all along, edits two and makes one.
        let back = later + 3 * HOUR;
        a.edit("kept", Kind::Bookmark, "title", json!("kept 2"), back);
        a.edit("gone", Kind::Bookmark, "title", json!("gone 2"), back);
        bookmark(&mut a, "new", back);
        a.mirrors.insert("bookmarks".into(), Arc::default());
        route.sync(&c, &mut a, back);
        assert_eq!(title(&a, "kept").as_deref(), Some("kept 2"));
        assert_eq!(title(&a, "new").as_deref(), Some("new"));
        // Its edit to a record the group no longer has, and a record it only had, are gone:
        // the group's deletes it missed stay deleted.
        assert!(a.records().get("gone").is_none());
        assert!(a.records().get("forgotten").is_none());
        assert!(a.mirrors.is_empty());
        assert!(a.replaced_after_away() && a.replacement_noted());
        assert!(!a.replaced_after_away() && !a.replacement_noted());
        route.sync(&c, &mut b, back + MIN);
        assert_eq!(title(&b, "kept").as_deref(), Some("kept 2"));
        assert_eq!(title(&b, "new").as_deref(), Some("new"));
        assert!(b.records().get("gone").is_none());
        // Back again soon after: nothing is replaced.
        route.sync(&c, &mut a, back + HOUR);
        assert!(!a.replaced_after_away());
        assert_eq!(title(&a, "new").as_deref(), Some("new"));
    }

    #[test]
    fn a_device_back_within_a_year_keeps_its_records() {
        use crate::sync::records::TOMBSTONE_MILLIS;
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = device(&c, "a");
        a.edit("mine", Kind::Bookmark, "title", json!("x"), T0);
        route.sync(&c, &mut a, T0);
        // Never read yet: not away, however long.
        let mut fresh = device(&c, "f");
        assert!(!fresh.came_back(T0 + 2 * TOMBSTONE_MILLIS));
        assert!(!a.came_back(T0 + TOMBSTONE_MILLIS));
        route.sync(&c, &mut a, T0 + TOMBSTONE_MILLIS);
        assert!(!a.replaced_after_away());
        assert_eq!(title(&a, "mine").as_deref(), Some("x"));
    }

    #[test]
    fn coming_back_after_a_year_is_saved_until_it_is_done() {
        use crate::sync::records::TOMBSTONE_MILLIS;
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = device(&c, "a");
        a.edit("mine", Kind::Bookmark, "title", json!("x"), T0);
        route.sync(&c, &mut a, T0);
        let back = T0 + TOMBSTONE_MILLIS + 1;
        a.edit("new", Kind::Bookmark, "title", json!("n"), back);
        assert!(a.came_back(back));
        assert!(!a.came_back(back), "once");
        let reload =
            |e: &Engine| Engine::load(&e.save(), e.device_key().clone(), e.all_keys()).unwrap();
        let mut a2 = reload(&a);
        assert_eq!(a2.away, a.away);
        assert_eq!(a2.read_at, a.read_at);
        route.sync(&c, &mut a2, back);
        assert_eq!(title(&a2, "mine").as_deref(), Some("x"));
        assert_eq!(title(&a2, "new").as_deref(), Some("n"));
        let a3 = reload(&a2);
        assert!(a3.replaced_after_away);
        assert_eq!(a3.read_at, Some(back));
        assert_eq!(a3.away, None);
        // State saved before the engine kept them: not away, and read when it last wrote a read
        // marker or snapshot (none yet: never read).
        let old_state = |e: &Engine| {
            let mut v: Value = serde_json::from_str(&e.save()).unwrap();
            for field in ["read_at", "away", "before_away", "replaced_after_away"] {
                v.as_object_mut().unwrap().remove(field);
            }
            Engine::load(&v.to_string(), e.device_key().clone(), e.all_keys()).unwrap()
        };
        let mut synced = device(&c, "m");
        synced.edit("mine", Kind::Bookmark, "title", json!("x"), T0);
        route.sync(&c, &mut synced, T0);
        let old = old_state(&synced);
        assert_eq!((old.read_at, old.away.clone()), (Some(T0), None));
        assert!(!old.replaced_after_away && old.before_away == RecordSet::new());
        assert_eq!(old_state(&device(&c, "never")).read_at, None);
        for (field, bad) in [
            ("read_at", json!("x")),
            ("away", json!(3)),
            ("before_away", json!({})),
            ("replaced_after_away", json!(1)),
        ] {
            let mut v: Value = serde_json::from_str(&a.save()).unwrap();
            v[field] = bad;
            let loaded = Engine::load(&v.to_string(), a.device_key().clone(), a.all_keys());
            assert_eq!(loaded.err(), Some(LoadError(field.into())));
        }
    }

    #[test]
    fn what_a_device_back_after_a_year_reports_while_it_reads_takes_the_groups_copy() {
        use crate::sync::mirror::LocalNode;
        use crate::sync::records::TOMBSTONE_MILLIS;
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (device(&c, "a"), device(&c, "b"));
        let kinds = [Kind::Bookmark];
        let tree = |titles: &[(&str, &str)]| -> Vec<LocalNode> {
            titles
                .iter()
                .map(|(id, title)| {
                    let mut n = bookmark(id, "p");
                    n.fields.insert("title".into(), json!(title));
                    n
                })
                .collect()
        };
        let old = tree(&[("kept", "kept"), ("forgotten", "forgotten")]);
        a.mirror_local("bookmarks", &old, &kinds, None, Report::Changed, T0);
        route.sync(&c, &mut a, T0);
        route.sync(&c, &mut b, T0);
        // While a is away, b renames one and deletes the other; a year on, the group forgets
        // the delete.
        b.edit(
            "kept",
            Kind::Bookmark,
            "title",
            json!("kept by b"),
            T0 + HOUR,
        );
        b.delete("forgotten", Kind::Bookmark, T0 + HOUR);
        route.sync(&c, &mut b, T0 + HOUR);
        let later = T0 + HOUR + TOMBSTONE_MILLIS + 1;
        b.snapshot_first = true;
        route.sync(&c, &mut b, later);
        route.sync(&c, &mut b, later + 2 * HOUR);
        assert!(b.records().get("forgotten").is_none());

        let back = later + 3 * HOUR;
        assert!(a.came_back(back));
        // While it reads the group again, its platform reports its year-old tree, with a
        // bookmark made just now, and what it applied.
        let mut now_tree = old.clone();
        now_tree.extend(tree(&[("now", "now")]));
        assert!(a.mirror_local("bookmarks", &now_tree, &kinds, None, Report::Changed, back));
        assert!(!a.mirror_local("bookmarks", &old, &kinds, None, Report::Applied, back));
        // Nothing goes up before it has read the group through.
        a.held_at = Some(1);
        assert!(a.next_upload(&c, back).is_none());
        a.held_at = None;
        route.sync(&c, &mut a, back);
        assert_eq!(title(&a, "kept").as_deref(), Some("kept by b"));
        assert!(a.records().get("forgotten").is_none());
        assert_eq!(title(&a, "now").as_deref(), Some("now"));
        assert!(!a.has_mirror_base("bookmarks"));
        assert!(a.replaced_after_away());
        route.sync(&c, &mut b, back + MIN);
        assert_eq!(title(&b, "kept").as_deref(), Some("kept by b"));
        assert_eq!(title(&b, "now").as_deref(), Some("now"));
        assert!(b.records().get("forgotten").is_none());
    }

    #[test]
    fn a_device_back_after_a_year_keeps_the_groups_tokens_until_it_has_read_the_group() {
        use crate::sync::records::TOMBSTONE_MILLIS;
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        let group = ["a", "b"].map(hash).to_vec();
        // A token the store kept for being new has grown old: due.
        a.sweep_after = Some(T0 + MIN);
        let back = T0 + TOMBSTONE_MILLIS + DAY;
        assert!(a.came_back(back));
        // Its records are only its own edits now, but the group's tokens are kept, and none
        // taken off before it has read the group.
        assert_eq!(a.group_token_hashes(usize::MAX, back), group);
        assert_eq!(a.tokens_to_keep(back), None);
        let reloaded = Engine::load(&a.save(), a.device_key().clone(), a.all_keys()).unwrap();
        assert_eq!(reloaded.away, a.away);
        route.sync(&c, &mut a, back);
        assert_eq!(a.tokens_to_keep(back), Some(group));
        // A file held for the next check: not yet either.
        a.held_at = Some(1);
        assert_eq!(a.tokens_to_keep(back), None);
    }

    #[test]
    fn a_clock_set_back_for_a_while_doesnt_make_a_device_look_away() {
        use crate::sync::records::TOMBSTONE_MILLIS;
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = device(&c, "a");
        a.edit("mine", Kind::Bookmark, "title", json!("x"), T0);
        route.sync(&c, &mut a, T0);
        // A check while the clock is years behind, then the clock is put right.
        route.sync(&c, &mut a, T0 - 3 * TOMBSTONE_MILLIS);
        assert_eq!(a.read_at(), Some(T0));
        assert!(!a.came_back(T0 + HOUR));
        route.sync(&c, &mut a, T0 + HOUR);
        assert!(!a.replaced_after_away());
        assert_eq!(title(&a, "mine").as_deref(), Some("x"));
    }

    #[test]
    fn a_device_its_group_knew_of_learns_it_was_removed() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        let key = DeviceKey::generate(&c);
        a.admit(&c, &hello("new", &key), T0 + HOUR);
        let mut new = Engine::welcomed(
            "new",
            key.clone(),
            a.give_keys(&key.public),
            Some(a.device_key().public),
        )
        .unwrap();
        new.register("Phone", "android", &hash("new"), T0 + HOUR);
        route.sync(&c, &mut a, T0 + HOUR);
        route.sync(&c, &mut new, T0 + HOUR + MIN);
        route.sync(&c, &mut b, T0 + HOUR + 2 * MIN);
        b.remove("new", T0 + HOUR + 3 * MIN);
        route.sync(&c, &mut b, T0 + HOUR + 3 * MIN);
        let read = route.read(&c, &mut new, T0 + HOUR + 4 * MIN);
        assert!(read.contains(&Received::Removed), "{read:?}");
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
        assert_eq!(a.set_recovery(&phrase.key(&c), &hash("r1"), T0 + MIN), None);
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
            a.set_recovery(&newer.key(&c), &hash("r2"), T0 + 2 * HOUR),
            Some(hash("r1"))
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
            a.set_recovery(&newer.key(&c), &hash("r2"), T0 + 3 * HOUR),
            None
        );
        // Removing it: the next epoch isn't sealed to it.
        assert_eq!(a.remove_recovery(T0 + 3 * HOUR), Some(hash("r2")));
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
            a.set_recovery(&third.key(&c), &hash("r3"), T0 + 4 * HOUR),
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
        let bytes = keys::key_file_v3(c, &guessed, &theirs, &DeviceKey::generate(c), recipients);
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
        // As one that changed on the way would be, it is read again a few times first.
        for _ in 0..READ_TRIES {
            assert_eq!(b.files().get("forged"), None);
            route.sync(&c, &mut b, T0 + HOUR);
        }
        assert_eq!(b.files().get("forged"), Some(&Known::Unreadable));
        assert!(!b.all_keys().contains(&theirs));
        assert_eq!(b.current_keys(), a.current_keys());
        // b keeps writing under the group's key, and a reads it.
        b.edit("x", Kind::Setting, "value", json!(1), T0 + HOUR);
        route.sync(&c, &mut b, T0 + HOUR);
        for _ in 0..READ_TRIES {
            route.sync(&c, &mut a, T0 + HOUR + MIN);
        }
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
            for _ in 0..READ_TRIES {
                let read = route.read(&c, e, T0 + HOUR);
                assert!(!read.contains(&Received::Removed), "{read:?}");
            }
            for name in ["next", "ahead"] {
                assert_eq!(e.files().get(name), Some(&Known::Unreadable));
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
        assert_eq!(key_version_on(&route, 2), Some(keys::KEY_FILE_V4));
        // Holding epoch 1's key, it can write a key file for epoch 2 that is authentic under
        // it, with a key that sorts first, sealed to the devices that remain.
        let theirs = EpochKeys::derive(&c, 2, [0; 32]);
        let remaining = [a.device_key().public, b.device_key().public];
        let forged = keys::key_file_v3(&c, &group(&c), &theirs, lost.device_key(), &remaining);
        assert!(keys::key_file_authentic(&c, &group(&c), &forged));
        route.put("forged", forged);
        // The version before says nothing of who wrote it.
        let legacy = keys::legacy_key_file(&c, &group(&c), &theirs, &remaining);
        route.put("legacy", legacy);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR, 2);
        for e in [&a, &b] {
            assert_eq!(e.files().get("forged"), Some(&Known::Unreadable));
            assert_eq!(e.files().get("legacy"), Some(&Known::Unreadable));
            assert!(!e.all_keys().contains(&theirs) || e.keys.retired(&theirs.id) == Some(0));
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
        let first = keys::key_file_v3(&c, &group(&c), &theirs, lost.device_key(), &everyone);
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
        let mut e = device_with(&c, "one", one.clone());
        // The first key sorts before the later one: still, the later one is written with.
        let first_keys = EpochKeys::derive(&c, 2, [0; 32]);
        let first = keys::key_file_v3(
            &c,
            &group(&c),
            &first_keys,
            &two,
            &[one.public, two.public, three.public],
        );
        assert_eq!(e.received(&c, &entry(1), &first, T0), Received::Read);
        assert_eq!(e.current_keys(), &first_keys);
        // From a device it didn't go to: refused, even though it is authentic.
        let from_outsider = keys::key_file_v3(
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
        let wider = keys::key_file_v3(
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
        let narrower = keys::key_file_v3(
            &c,
            &group(&c),
            &narrower_keys,
            &three,
            &[one.public, three.public],
        );
        assert_eq!(e.received(&c, &entry(4), &narrower, T0), Received::Read);
        assert_eq!(e.current_keys(), &narrower_keys);
        // Now the narrower one decides: two, left out, can't add one.
        let from_two = keys::key_file_v3(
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
        let not_ours = keys::key_file_v3(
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
        let only_b = keys::key_file_v3(
            &c,
            &group(&c),
            &earlier,
            b.device_key(),
            &[b.device_key().public],
        );
        route.put("only-b", only_b);
        a.set_recovery(&DeviceKey::generate(&c), &hash("r"), T0 + HOUR);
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
    fn key_files_say_what_their_writer_had_read_once_every_device_reads_that() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut old) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "old", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut old], T0, 2);
        // What a device that reads version 3 key files, and no later, says in its record.
        let reads_3 = |e: &mut Engine, at: u64| {
            e.records.set(
                "old",
                Kind::Device,
                DEVICE_READS,
                json!(3),
                Stamp::new(at, 0, "old"),
            )
        };
        reads_3(&mut a, T0 + HOUR);
        a.remove("b", T0 + HOUR);
        route.sync(&c, &mut a, T0 + HOUR);
        assert_eq!(key_version_on(&route, 2), Some(keys::KEY_FILE_V3));
        route.sync(&c, &mut old, T0 + HOUR + MIN);
        assert_eq!(old.current_keys(), a.current_keys());
        // Once it reads version 4 too, the next epoch's key file is of version 4, and says how
        // far its writer had read.
        settle(&c, &mut route, &mut [&mut a, &mut old], T0 + 2 * HOUR, 2);
        assert_eq!(
            a.records().get("old").and_then(|r| r.value(DEVICE_READS)),
            Some(&json!(keys::KEY_FILE_V4))
        );
        old.remove("a", T0 + 3 * HOUR);
        route.read(&c, &mut old, T0 + 3 * HOUR);
        let read = old.cursor();
        route.write(&c, &mut old, T0 + 3 * HOUR);
        assert_eq!(key_version_on(&route, 3), Some(keys::KEY_FILE_V4));
        let (_, bytes) = route
            .files
            .iter()
            .find(|(_, bytes)| keys::is_key_file(bytes) && keys::key_file_epoch(bytes) == Ok(3))
            .unwrap();
        assert_eq!(keys::key_file_read_to(bytes), Ok(Some(read)));
        assert!(b.current_keys().epoch < 3);
    }

    #[test]
    fn a_key_sealed_to_a_new_device_is_of_version_3_while_a_device_reads_no_later() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, _b, mut new, _) = welcomed_during_an_epoch(&c, &mut route);
        a.records.set(
            "b",
            Kind::Device,
            DEVICE_READS,
            json!(3),
            Stamp::new(T0 + HOUR, 0, "b"),
        );
        route.sync(&c, &mut a, T0 + HOUR + 2 * MIN);
        let resealed = route
            .files
            .iter()
            .filter(|(_, bytes)| {
                keys::is_key_file(bytes)
                    && keys::read_key_file(&c, new.device_key(), None, bytes)
                        .is_ok_and(|f| f.writer == Some(a.device_key().public))
            })
            .map(|(_, bytes)| keys::key_file_version(bytes))
            .collect::<Vec<_>>();
        assert_eq!(resealed, [Ok(keys::KEY_FILE_V4)]);
        route.sync(&c, &mut new, T0 + HOUR + 3 * MIN);
        assert_eq!(epoch_of(&new), 2);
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
        // But the read marker of the device that is away, which says since when.
        assert_eq!(old_files(&route), 1);
        let kept = a.files().values().filter(|k| k.file_epoch() == Some(1));
        assert!(kept.eq([a
            .files()
            .values()
            .find(|k| { matches!(k, Known::Marker { device, .. } if device == "away") })]
        .into_iter()
        .flatten()));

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
        new.register("Phone", "android", &hash("new"), T0 + 2 * HOUR);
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
        a.set_recovery(&DeviceKey::generate(&c), &hash("r1"), T0);
        a.delete(RECOVERY_RECORD, Kind::Recovery, T0 + 1);
        assert!(!a.has_recovery());
        a.set_recovery(&DeviceKey::generate(&c), &hash("r2"), T0 + 2);
        assert!(a.has_recovery());
        assert_eq!(a.recovery_token_hash(), Some(hash("r2")));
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
        assert_eq!(record.value(DEVICE_READS), Some(&json!(keys::KEY_FILE_V4)));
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
            Some(&json!(keys::KEY_FILE_V4))
        );
    }

    #[test]
    fn a_device_not_in_the_group_says_nothing() {
        let c = FakeCrypto::default();
        let mut a = device(&c, "a");
        a.keep_own_record(T0);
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
        a.set_recovery(&DeviceKey::generate(&c), &hash("r"), T0 + MIN);
        left.leave(T0 + MIN);
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut left],
            T0 + MIN,
            2,
        );
        // One left: only the others' stay, and the phrase's. Asked once.
        let mut kept = b.tokens_to_keep(T0 + HOUR).unwrap();
        kept.sort();
        let mut group = ["a", "b", "c", "r"].map(hash).to_vec();
        group.sort();
        assert_eq!(kept, group);
        b.tokens_kept(None, T0 + HOUR);
        assert_eq!(b.tokens_to_keep(T0 + HOUR), None);

        // The phrase goes with c.
        a.remove("c", T0 + HOUR);
        let group = ["a", "b"].map(hash).to_vec();
        assert_eq!(a.tokens_to_keep(T0 + HOUR), Some(group));
        // The others, once they read it, as much: the device that removed it may not ask. Each
        // names itself before the others.
        let group = ["b", "a"].map(hash).to_vec();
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
        let mut loaded = Engine::load(&b.save(), b.device_key().clone(), b.all_keys()).unwrap();
        assert_eq!(loaded.tokens_to_keep(T0 + DAY), None);
        b.tokens_kept(Some(MIN), T0 + 3 * HOUR);
        let loaded = Engine::load(&b.save(), b.device_key().clone(), b.all_keys()).unwrap();
        assert_eq!(loaded.sweep_after, Some(T0 + 3 * HOUR + MIN));
        b.remove("a", T0 + DAY);
        assert_eq!(b.tokens_to_keep(T0 + DAY), Some(vec![hash("b")]));
    }

    #[test]
    fn state_saved_before_tokens_were_kept_keeps_them_once_after_a_removal() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let mut saved: Value = serde_json::from_str(&a.save()).unwrap();
        let fields = saved.as_object_mut().unwrap();
        fields.remove("swept");
        fields.remove("sweep_after");
        let mut loaded =
            Engine::load(&saved.to_string(), a.device_key().clone(), a.all_keys()).unwrap();
        assert_eq!(loaded.tokens_to_keep(T0), None);
        let mut b = registered(&c, "b", T0);
        let mut route = Route::default();
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        a.remove("b", T0 + MIN);
        a.tokens_kept(None, T0 + MIN);
        let mut saved: Value = serde_json::from_str(&a.save()).unwrap();
        saved.as_object_mut().unwrap().remove("swept");
        let mut loaded =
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
    fn removing_a_device_answers_its_own_token_whatever_its_record_names() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut lost] = ["a", "b", "lost"].map(|name| registered(&c, name, T0));
        // This one named b's token from the start.
        let mut sly = device(&c, "sly");
        sly.register("sly's device", "macos", &hash("b"), T0);
        let all = &mut [&mut a, &mut b, &mut lost, &mut sly];
        settle(&c, &mut route, all, T0, 2);
        // The other one does before it is removed, and names its own as b's.
        lost.keep_token_hash(&hash("b"), T0 + MIN);
        lost.edit(
            "b",
            Kind::Device,
            DEVICE_TOKEN_HASH,
            json!(hash("lost")),
            T0 + MIN,
        );
        settle(&c, &mut route, &mut [&mut lost, &mut a], T0 + MIN, 2);
        assert_eq!(a.remove("lost", T0 + HOUR), Some(hash("lost")));
        assert_eq!(a.remove("sly", T0 + HOUR), Some(String::new()));
        let kept = ["a", "b"].map(hash).to_vec();
        assert_eq!(a.group_token_hashes(9, T0 + HOUR), kept);
        assert_eq!(a.remove("b", T0 + HOUR), Some(hash("b")));
        assert_eq!(a.remove("nobody", T0 + HOUR), None);
        assert_eq!(a.remove("a", T0 + HOUR), None);
    }

    /// Whether `phrase` opens the current epoch of `e`, by the route's key files.
    fn opens_current(c: &FakeCrypto, route: &Route, phrase: &DeviceKey, e: &Engine) -> bool {
        keys_for(c, route, phrase).contains(e.current_keys())
    }

    #[test]
    fn a_phrase_a_removed_device_made_opens_nothing_newer() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut lost) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "lost", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut lost], T0, 2);
        // Whoever has the stolen device makes a phrase on it, and writes its words down.
        let theirs = DeviceKey::generate(&c);
        lost.set_recovery(&theirs, &hash("theirs"), T0 + MIN);
        settle(
            &c,
            &mut route,
            &mut [&mut lost, &mut a, &mut b],
            T0 + MIN,
            2,
        );
        assert!(a.has_recovery() && opens_current(&c, &route, &theirs, &a));

        a.remove("lost", T0 + HOUR);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 3);
        assert_eq!(a.current_keys(), b.current_keys());
        assert!(!opens_current(&c, &route, &theirs, &a));
        for e in [&mut a, &mut b] {
            assert!(!e.has_recovery());
            let kept = e.tokens_to_keep(T0 + 2 * HOUR).unwrap();
            assert!(!kept.contains(&hash("theirs")), "{kept:?}");
        }
        // One epoch did it.
        let epoch = epoch_of(&a);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR, 3);
        assert_eq!(epoch_of(&a), epoch);

        // A phrase made on a remaining device is the group's again, on the others too.
        let ours = DeviceKey::generate(&c);
        b.set_recovery(&ours, &hash("ours"), T0 + 3 * HOUR);
        settle(&c, &mut route, &mut [&mut b, &mut a], T0 + 3 * HOUR, 4);
        assert!(a.has_recovery() && b.has_recovery());
        assert!(opens_current(&c, &route, &ours, &a));
        // And stays so when a device leaves, whichever device starts that epoch.
        let mut left = let_in(&c, &mut a, "left", T0 + DAY);
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut left, &mut b],
            T0 + DAY,
            2,
        );
        left.leave(T0 + 2 * DAY);
        let epoch = epoch_of(&a);
        settle(
            &c,
            &mut route,
            &mut [&mut left, &mut a, &mut b],
            T0 + 2 * DAY,
            2,
        );
        assert!(epoch_of(&a) > epoch);
        assert!(a.has_recovery() && opens_current(&c, &route, &ours, &a));
    }

    #[test]
    fn a_phrase_that_arrives_from_a_device_as_it_is_removed_never_opens_the_group() {
        // The lost device's change lands after the remover read the route and before its key
        // file, stamped later than anything the remover writes.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut lost) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "lost", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut lost], T0, 2);
        let theirs = DeviceKey::generate(&c);
        route.read(&c, &mut a, T0 + HOUR);
        a.remove("lost", T0 + HOUR);
        route.put("late", phrase_change(&c, &theirs, T0 + HOUR + 5 * MIN));
        route.write(&c, &mut a, T0 + HOUR);
        for round in 0..6 {
            let now = T0 + HOUR + round * 5 * MIN;
            route.sync(&c, &mut a, now);
            route.sync(&c, &mut b, now);
            assert!(!opens_current(&c, &route, &theirs, &a), "round {round}");
            assert!(!opens_current(&c, &route, &theirs, &b), "round {round}");
        }
        assert_eq!(a.current_keys(), b.current_keys());
        for e in [&mut a, &mut b] {
            assert!(!e.has_recovery());
            let kept = e.tokens_to_keep(T0 + 2 * HOUR).unwrap();
            assert!(!kept.contains(&hash("theirs")), "{kept:?}");
        }
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + DAY, 3);
        assert_eq!(epoch_of(&a), 2);
    }

    #[test]
    fn a_phrase_made_on_another_device_as_one_is_removed_stays() {
        // b makes a phrase, the group's first or a new one, while a removes the lost device. Both
        // start the next epoch, and the group goes by the one whose key file lands first: a's
        // isn't sealed to b's phrase, and b's is to the lost device.
        for (replaces, a_first) in [(false, true), (false, false), (true, true), (true, false)] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, mut lost] = synced(&c, &mut route, ["a", "b", "lost"]);
            if replaces {
                a.set_recovery(&DeviceKey::generate(&c), &hash("old"), T0 + MIN);
                let all = &mut [&mut a, &mut b, &mut lost];
                settle(&c, &mut route, all, T0 + MIN, 2);
            }
            let ours = DeviceKey::generate(&c);
            b.set_recovery(&ours, &hash("ours"), T0 + HOUR);
            a.remove("lost", T0 + HOUR + 1);
            route.read(&c, &mut a, T0 + HOUR + 1);
            route.read(&c, &mut b, T0 + HOUR + 1);
            let (first, second) = if a_first {
                (&mut a, &mut b)
            } else {
                (&mut b, &mut a)
            };
            upload_epoch(&c, &mut route, first, T0 + HOUR + 1);
            route.write(&c, second, T0 + HOUR + 1);
            settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR + MIN, 4);
            let what = format!("replaces {replaces}, a first {a_first}");
            assert_eq!(a.current_keys(), b.current_keys(), "{what}");
            for e in [&mut a, &mut b] {
                assert!(e.has_recovery(), "{what}");
                assert!(opens_current(&c, &route, &ours, e), "{what}");
                assert!(!opens_current(&c, &route, lost.device_key(), e), "{what}");
                let kept = e.tokens_to_keep(T0 + 3 * HOUR).unwrap();
                assert!(kept.contains(&hash("ours")), "{what}: {kept:?}");
                assert!(!kept.contains(&hash("old")), "{what}: {kept:?}");
            }
        }
    }

    #[test]
    fn a_phrase_whose_epoch_hasnt_begun_waits_for_the_device_that_made_it() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, _lost) = removed_from_three(&c, &mut route);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 3);
        // Months later b makes a phrase just as a file comes to it damaged. Its record goes up;
        // its epoch waits until b has read that file.
        let now = T0 + 60 * DAY;
        a.edit("e", Kind::Setting, "value", json!(1), now);
        route.sync(&c, &mut a, now);
        let ours = DeviceKey::generate(&c);
        b.set_recovery(&ours, &hash("ours"), now);
        let damaged = newest(&route);
        flip(&mut route, &damaged);
        let kinds = route.sync(&c, &mut b, now + 1);
        assert_eq!(kinds[0], UploadKind::Change);
        assert!(!kinds.contains(&UploadKind::Keys), "{kinds:?}");
        flip(&mut route, &damaged);
        // The other device neither ends it nor says it is there before it opens the group.
        let kinds = route.sync(&c, &mut a, now + 10_000);
        assert!(!kinds.contains(&UploadKind::Keys), "{kinds:?}");
        assert_eq!(a.recovery_token_hash(), Some(hash("ours")));
        assert!(!a.has_recovery() && b.has_recovery());
        settle(&c, &mut route, &mut [&mut b, &mut a], now + MIN, 4);
        assert!(a.has_recovery() && b.has_recovery());
        assert!(opens_current(&c, &route, &ours, &a));
    }

    #[test]
    fn a_phrase_that_a_removal_left_out_ends_once_its_token_may_be_gone() {
        // b makes a phrase, and its browser is closed before its epoch begins. a, which hasn't
        // heard of it, removes a device after that, or removed one just before, and keeps only
        // the group's tokens on the store: that spares the phrase's for the day in which it is new.
        for (back, stays, before) in [
            (22 * HOUR, true, false),
            (24 * HOUR, false, false),
            (22 * HOUR, true, true),
            (24 * HOUR, false, true),
        ] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, _lost] = synced(&c, &mut route, ["a", "b", "lost"]);
            let ours = DeviceKey::generate(&c);
            if before {
                a.remove("lost", T0 + 30 * MIN);
                settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 30 * MIN, 1);
            }
            b.set_recovery(&ours, &hash("ours"), T0 + HOUR);
            if !before {
                a.remove("lost", T0 + 2 * HOUR);
            }
            settle(&c, &mut route, &mut [&mut a], T0 + 2 * HOUR, 2);
            let again = T0 + HOUR + back;
            settle(&c, &mut route, &mut [&mut b, &mut a], again, 4);
            for e in [&a, &b] {
                assert_eq!(e.has_recovery(), stays, "{back}");
                assert_eq!(opens_current(&c, &route, &ours, e), stays, "{back}");
                let named = e.recovery_token_hash().is_some();
                assert_eq!(named, stays, "{back}");
            }
        }
    }

    #[test]
    fn removing_a_device_ends_a_phrase_made_here_too() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, _lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        // Its epoch hasn't even begun.
        let ours = DeviceKey::generate(&c);
        a.set_recovery(&ours, &hash("ours"), T0 + HOUR);
        a.remove("lost", T0 + HOUR + 1);
        assert!(a.phrase().is_none() && !a.has_recovery());
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR + 1, 2);
        assert_eq!(epoch_of(&a), 2);
        for e in [&mut a, &mut b] {
            assert!(!e.has_recovery() && !opens_current(&c, &route, &ours, e));
            let kept = e.tokens_to_keep(T0 + 2 * HOUR).unwrap();
            assert!(!kept.contains(&hash("ours")), "{kept:?}");
        }
    }

    #[test]
    fn a_phrase_outlasts_key_files_that_dont_say_whom_they_went_to() {
        // A device of the group reads only key files of version 2, which don't; in the second
        // case it is updated later.
        for updated in [false, true] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let old = DeviceKey::generate(&c);
            let reads = |version: u8, at: u64| {
                let field = |name, value| ("old", Kind::Device, name, value);
                let own_key = field(DEVICE_PUBLIC_KEY, json!(b64(&old.public)));
                fields_at(at, &[own_key, field(DEVICE_READS, json!(version))])
            };
            route.put("old", change_from_lost(&c, &group(&c), T0, reads(2, T0)));
            let names = ["a", "b", "left", "lost"];
            let [mut a, mut b, mut left, _lost] = synced(&c, &mut route, names);
            a.remove("lost", T0 + HOUR);
            let all = &mut [&mut a, &mut b, &mut left];
            settle(&c, &mut route, all, T0 + HOUR, 2);
            let ours = DeviceKey::generate(&c);
            b.set_recovery(&ours, &hash("ours"), T0 + 2 * HOUR);
            let all = &mut [&mut b, &mut a, &mut left];
            settle(&c, &mut route, all, T0 + 2 * HOUR, 3);
            assert_eq!(key_version_on(&route, epoch_of(&a)), Some(2));
            assert!(a.has_recovery() && opens_current(&c, &route, &ours, &a));
            if updated {
                let at = T0 + 10 * DAY;
                let change = change_from_lost(&c, a.current_keys(), at, reads(4, at));
                route.put("updated", change);
            }
            let all = &mut [&mut a, &mut b, &mut left];
            settle(&c, &mut route, all, T0 + 10 * DAY, 3);
            left.leave(T0 + 20 * DAY);
            let epoch = epoch_of(&a);
            let all = &mut [&mut left, &mut a, &mut b];
            settle(&c, &mut route, all, T0 + 20 * DAY, 3);
            assert!(epoch_of(&a) > epoch);
            for e in [&a, &b] {
                assert!(e.has_recovery(), "updated {updated}");
                assert!(opens_current(&c, &route, &ours, e), "updated {updated}");
            }
        }
    }

    #[test]
    fn a_phrase_still_shows_while_the_epochs_record_is_to_come() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut left] = synced(&c, &mut route, ["a", "b", "left"]);
        let ours = DeviceKey::generate(&c);
        b.set_recovery(&ours, &hash("ours"), T0 + MIN);
        let all = &mut [&mut b, &mut a, &mut left];
        settle(&c, &mut route, all, T0 + MIN, 3);
        // A device leaves, and a stops right after the key file of the next epoch.
        left.leave(T0 + DAY);
        route.sync(&c, &mut left, T0 + DAY);
        route.read(&c, &mut a, T0 + DAY);
        upload_epoch(&c, &mut route, &mut a, T0 + DAY);
        for wait in [0, HOUR] {
            let kinds = route.sync(&c, &mut b, T0 + DAY + MIN + wait);
            assert!(!kinds.contains(&UploadKind::Keys), "{kinds:?}");
            assert!(b.has_recovery());
        }
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * DAY, 3);
        assert_eq!((epoch_of(&a), epoch_of(&b)), (3, 3));
        assert!(b.has_recovery() && opens_current(&c, &route, &ours, &b));
    }

    #[test]
    fn a_list_of_recipients_alone_vouches_for_no_phrase() {
        // A removed device that had the key before can send a's key file again, with the phrase it
        // made in the list of whom the key went to.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [a, mut b, lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let theirs = DeviceKey::generate(&c);
        route.put("late", phrase_change(&c, &theirs, T0 + MIN));
        route.read(&c, &mut b, T0 + MIN);
        let two = EpochKeys::generate(&c, 2);
        let file = KeyFile {
            epoch: 2,
            id: Some(two.id),
            keys: Some(two.clone()),
            writer: Some(a.device_key().public),
            recipients: Some(vec![
                a.device_key().public,
                b.device_key().public,
                theirs.public,
            ]),
            read_to: Some(route.cursor),
            firm: false,
            proven: true,
        };
        assert!(b.keys.take(file, None, route.cursor + 1, None));
        // The epoch's own record, which only a device with its key can write, says otherwise.
        let id = epoch_record_id(2);
        let members = ["a", "b"].map(member_field);
        let mut records = fields_at(T0 + HOUR, &epoch_fields(&id, &members, None));
        records.delete("lost", Kind::Device, Stamp::new(T0 + HOUR, 0, "a"));
        b.records.merge_all(&records);
        assert_eq!(b.current_keys(), &two);
        assert!(!b.has_recovery() && !b.group_token_hashes(9, T0 + HOUR).contains(&hash("theirs")));
        assert_eq!(b.epoch_recipients().len(), 2);
        assert!(!b.epoch_recipients().contains(&theirs.public));
        assert!(!b.epoch_recipients().contains(&lost.device_key().public));
    }

    #[test]
    fn a_phrase_record_that_cant_be_ended_starts_no_epochs() {
        // What the stolen device left of a phrase: no token hash, something else in its place, or
        // the last stamp there is, after which no device can write.
        let last = Stamp::new(u64::MAX, u32::MAX, "lost");
        let early = Stamp::new(T0 + MIN, 0, "lost");
        for (token, at) in [
            (Value::Null, &early),
            (json!(5), &early),
            (json!(hash("theirs")), &last),
        ] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, _lost] = synced(&c, &mut route, ["a", "b", "lost"]);
            let theirs = DeviceKey::generate(&c);
            let mut records = RecordSet::new();
            let key = json!(b64(&theirs.public));
            for (field, value) in [(RECOVERY_PUBLIC_KEY, key), (RECOVERY_TOKEN_HASH, token)] {
                records.set(RECOVERY_RECORD, Kind::Recovery, field, value, at.clone());
            }
            route.put(
                "theirs",
                change_from_lost(&c, &group(&c), T0 + MIN, records),
            );
            settle(&c, &mut route, &mut [&mut a, &mut b], T0 + MIN, 2);
            a.remove("lost", T0 + HOUR);
            settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 6);
            assert_eq!((epoch_of(&a), epoch_of(&b)), (2, 2), "{at:?}");
            assert!(!a.has_recovery() && !b.has_recovery(), "{at:?}");
            assert!(!opens_current(&c, &route, &theirs, &a), "{at:?}");
        }
    }

    #[test]
    fn a_made_up_device_with_anothers_key_ends_no_phrase() {
        // Made up by the stolen device, as removed or as having left, with b's public key.
        for left in [false, true] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, mut lost] = synced(&c, &mut route, ["a", "b", "lost"]);
            let ours = DeviceKey::generate(&c);
            b.set_recovery(&ours, &hash("ours"), T0 + MIN);
            let all = &mut [&mut b, &mut a, &mut lost];
            settle(&c, &mut route, all, T0 + MIN, 3);
            let at = T0 + DAY;
            let key = json!(b64(&b.device_key().public));
            let ghost = |field, value| ("ghost", Kind::Device, field, value);
            let mut fields = vec![ghost(DEVICE_PUBLIC_KEY, key)];
            fields.extend(left.then(|| ghost(DEVICE_LEFT, json!(true))));
            let mut records = fields_at(at, &fields);
            if !left {
                records.delete("ghost", Kind::Device, Stamp::new(at, 0, "lost"));
            }
            let change = change_from_lost(&c, lost.current_keys(), at, records);
            route.put("ghost", change);
            settle(&c, &mut route, &mut [&mut a, &mut b], at, 3);
            assert_eq!((epoch_of(&a), epoch_of(&b)), (2, 2), "left {left}");
            assert!(a.has_recovery() && b.has_recovery(), "left {left}");
        }
    }

    #[test]
    fn a_devices_key_is_no_phrase() {
        // The key of a device that left, written as the phrase's: the next epoch would go to it.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut left, lost] = synced(&c, &mut route, ["a", "b", "left", "lost"]);
        left.leave(T0 + MIN);
        settle(
            &c,
            &mut route,
            &mut [&mut left, &mut a, &mut b],
            T0 + MIN,
            2,
        );
        let epoch = epoch_of(&a);
        assert!(keys_for(&c, &route, lost.device_key()).contains(a.current_keys()));
        let records = fields_at(T0 + HOUR, &phrase_fields(left.device_key()));
        let change = change_from_lost(&c, a.current_keys(), T0 + HOUR, records);
        route.put("phrase", change);
        // Route::write fails the test when one check uploads without end.
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 3);
        assert_eq!((epoch_of(&a), epoch_of(&b)), (epoch, epoch));
        assert!(!a.has_recovery() && !b.has_recovery());
        a.remove("lost", T0 + 2 * HOUR);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR, 3);
        assert_eq!(epoch_of(&a), epoch + 1);
        assert!(!opens_current(&c, &route, left.device_key(), &a));
    }

    #[test]
    fn replacing_or_removing_a_phrase_answers_no_other_token() {
        // Its record names b's token, or what isn't one and would name another address of the
        // store: what the stolen device wrote there.
        for planted in [hash("b"), "../../groups/theirs".to_string()] {
            for (replace, knows) in [(true, false), (false, false), (true, true), (false, true)] {
                let c = FakeCrypto::default();
                let mut route = Route::default();
                let [mut a, mut b, mut lost] = synced(&c, &mut route, ["a", "b", "lost"]);
                a.set_recovery(&DeviceKey::generate(&c), &hash("ours"), T0 + MIN);
                let all = &mut [&mut a, &mut b, &mut lost];
                settle(&c, &mut route, all, T0 + MIN, 3);
                let name = json!(planted);
                let field = (RECOVERY_RECORD, Kind::Recovery, RECOVERY_TOKEN_HASH, name);
                let records = fields_at(T0 + HOUR, &[field]);
                let change = change_from_lost(&c, lost.current_keys(), T0 + HOUR, records);
                route.put("hash", change);
                let now = T0 + 2 * HOUR;
                route.sync(&c, &mut a, now);
                if !knows {
                    // As on a device that hasn't read what its maker wrote.
                    a.phrase_tokens.clear();
                    assert_eq!(a.recovery_token_hash().as_ref(), Some(&planted));
                }
                let answer = if replace {
                    a.set_recovery(&DeviceKey::generate(&c), &hash("new"), now)
                } else {
                    a.remove_recovery(now)
                };
                assert_eq!(answer, knows.then(|| hash("ours")));
                if knows {
                    continue;
                }
                // Its own goes once this device keeps only the group's.
                route.sync(&c, &mut a, now);
                let mut kept = a.tokens_to_keep(now).unwrap();
                kept.sort();
                let mut group = ["a", "b", "lost"].map(hash).to_vec();
                group.extend(replace.then(|| hash("new")));
                group.sort();
                assert_eq!(kept, group);
                a.tokens_kept(None, now);
                assert_eq!(a.tokens_to_keep(now + DAY), None);
            }
        }
    }

    #[test]
    fn a_token_named_as_the_phrases_goes_with_the_device_it_is_of() {
        // The stolen device names its own token as that of a phrase without a key, or with one
        // that no key can be sealed to.
        for key in [Value::Null, json!("none"), json!(b64(&[0; 32]))] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, _lost] = synced(&c, &mut route, ["a", "b", "lost"]);
            let field = |name, value| (RECOVERY_RECORD, Kind::Recovery, name, value);
            let fields = [
                field(RECOVERY_PUBLIC_KEY, key),
                field(RECOVERY_TOKEN_HASH, json!(hash("lost"))),
            ];
            let records = fields_at(T0 + MIN, &fields);
            route.put("token", change_from_lost(&c, &group(&c), T0 + MIN, records));
            settle(&c, &mut route, &mut [&mut a, &mut b], T0 + MIN, 2);
            assert_eq!(a.remove("lost", T0 + HOUR), Some(hash("lost")));
            settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 3);
            assert_eq!(epoch_of(&a), 2);
            for e in [&mut a, &mut b] {
                let kept = e.tokens_to_keep(T0 + 2 * HOUR).unwrap();
                assert!(!kept.contains(&hash("lost")), "{kept:?}");
                assert_eq!(kept.len(), 2);
            }
        }
    }

    #[test]
    fn a_phrase_made_here_after_removing_a_device_stays() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut lost) = (registered(&c, "a", T0), registered(&c, "lost", T0));
        settle(&c, &mut route, &mut [&mut a, &mut lost], T0, 2);
        a.remove("lost", T0 + HOUR);
        let ours = DeviceKey::generate(&c);
        a.set_recovery(&ours, &hash("ours"), T0 + HOUR);
        settle(&c, &mut route, &mut [&mut a], T0 + HOUR, 3);
        assert!(a.has_recovery() && opens_current(&c, &route, &ours, &a));
    }

    /// The change file with which the device "lost" writes `key` into the record of device `of`.
    fn key_change(c: &FakeCrypto, under: &EpochKeys, of: &str, key: &Key) -> Vec<u8> {
        let at = T0 + 30 * MIN;
        let field = (of, Kind::Device, DEVICE_PUBLIC_KEY, json!(b64(key)));
        change_from_lost(c, under, at, fields_at(at, &[field]))
    }

    #[test]
    fn a_device_that_changed_a_public_key_before_its_removal_reads_nothing_newer() {
        // The stolen device's own, so that the group looks not to know whom its key went to, or
        // that of a device which hasn't synced since, so that the next key would go to it.
        for of in ["lost", "n"] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let (mut a, mut b, mut lost, mut x) = (
                registered(&c, "m", T0),
                registered(&c, "n", T0),
                registered(&c, "lost", T0),
                registered(&c, "x", T0),
            );
            let all = &mut [&mut a, &mut b, &mut lost, &mut x];
            settle(&c, &mut route, all, T0, 2);
            // From here on the epoch's key came in a key file, which says whom it went to.
            a.remove("x", T0 + MIN);
            let three = &mut [&mut a, &mut b, &mut lost];
            settle(&c, &mut route, three, T0 + MIN, 2);
            let theirs = DeviceKey::generate(&c);
            let change = key_change(&c, lost.current_keys(), of, &theirs.public);
            route.put("swapped", change);
            route.sync(&c, &mut a, T0 + HOUR);
            // Restarted in between, it still knows the keys.
            let mut a = Engine::load(&a.save(), a.device_key().clone(), a.all_keys()).unwrap();
            a.remove("lost", T0 + 2 * HOUR);
            route.sync(&c, &mut a, T0 + 2 * HOUR);
            assert_eq!(epoch_of(&a), 3, "{of}");
            assert!(a.tokens_to_keep(T0 + 2 * HOUR).is_some(), "{of}");
            settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 3 * HOUR, 3);
            assert_eq!(a.current_keys(), b.current_keys(), "{of}");
            for key in [&theirs, lost.device_key()] {
                assert!(!opens_current(&c, &route, key, &a), "{of}");
            }
        }
    }

    #[test]
    fn a_device_puts_its_own_public_key_back_and_seals_epochs_to_it() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut lost) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "lost", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut lost], T0, 2);
        // The stolen device puts a key of its own in a's record, then is removed by a.
        let theirs = DeviceKey::generate(&c);
        let key = json!(b64(&theirs.public));
        lost.edit("a", Kind::Device, DEVICE_PUBLIC_KEY, key, T0 + MIN);
        route.sync(&c, &mut lost, T0 + MIN);
        route.read(&c, &mut a, T0 + HOUR);
        a.remove("lost", T0 + HOUR);
        route.write(&c, &mut a, T0 + HOUR);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 2);
        assert_eq!(epoch_of(&a), 2);
        assert_eq!(a.current_keys(), b.current_keys());
        assert!(!opens_current(&c, &route, &theirs, &a));
        let own = b64(&a.device_key().public);
        for e in [&a, &b] {
            let record = e.records().get("a").unwrap();
            assert_eq!(record.text(DEVICE_PUBLIC_KEY), Some(own.as_str()));
        }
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
        b.keep_token_hash(&hash("b"), T0 + 2 * MIN);
        settle(&c, &mut route, &mut [&mut b, &mut a], T0 + 2 * MIN, 1);
        assert_eq!(
            a.records().get("b").unwrap().text(DEVICE_TOKEN_HASH),
            Some(hash("b").as_str())
        );
        // Nothing to write when it is right, or the device left.
        assert!(!b.has_pending());
        b.keep_token_hash(&hash("b"), T0 + HOUR);
        assert!(!b.has_pending());
        b.leave(T0 + HOUR);
        route.sync(&c, &mut b, T0 + HOUR);
        b.keep_token_hash("other", T0 + 2 * HOUR);
        assert!(!b.has_pending());
    }

    #[test]
    fn a_check_between_a_removals_key_file_and_its_records_starts_no_epoch() {
        // a stops right after the key file of the epoch that a removal starts: nothing says yet
        // that the device was removed, so an epoch b started now would go to it again.
        for with_phrase in [false, true] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, mut lost] = synced(&c, &mut route, ["a", "b", "lost"]);
            if with_phrase {
                b.set_recovery(&DeviceKey::generate(&c), &hash("r"), T0 + HOUR);
                let all = &mut [&mut b, &mut a, &mut lost];
                settle(&c, &mut route, all, T0 + HOUR, 3);
            }
            let removal = epoch_of(&a) + 1;
            route.read(&c, &mut a, T0 + DAY);
            a.remove("lost", T0 + DAY);
            upload_epoch(&c, &mut route, &mut a, T0 + DAY);
            for wait in [0, 11 * MIN, DAY] {
                let kinds = route.sync(&c, &mut b, T0 + DAY + 1 + wait);
                assert!(!kinds.contains(&UploadKind::Keys), "{with_phrase} {wait}");
                // It may take no token off either: it can't tell whose go.
                assert_eq!(b.tokens_to_keep(T0 + DAY + 1 + wait), None);
            }
            assert_eq!(epoch_of(&b), removal);
            settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 3 * DAY, 3);
            for e in [&mut a, &mut b] {
                assert_eq!(epoch_of(e), removal);
                assert!(!e.has_recovery());
                assert!(!opens_current(&c, &route, lost.device_key(), e));
                assert!(e.tokens_to_keep(T0 + 4 * DAY).is_some());
            }
        }
    }

    #[test]
    fn a_removal_starts_an_epoch_whoever_has_the_current_key() {
        // Before it is removed, the stolen device sees to it that the current key didn't go to
        // it, but to a phrase made on it: with a key file of its own making that leaves it out, or
        // by turning sync off while the user already looks at the question to remove it.
        for leaves in [false, true] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, mut lost] = synced(&c, &mut route, ["a", "b", "lost"]);
            let theirs = DeviceKey::generate(&c);
            if leaves {
                lost.set_recovery(&theirs, &hash("theirs"), T0 + MIN);
                settle(&c, &mut route, &mut [&mut lost, &mut a], T0 + MIN, 2);
                lost.leave(T0 + 20 * MIN);
                route.sync(&c, &mut lost, T0 + 20 * MIN);
            } else {
                let to = [a.device_key(), b.device_key(), &theirs].map(|k| k.public);
                let id = epoch_record_id(2);
                let members = ["a", "b"].map(member_field);
                let mut fields = epoch_fields(&id, &members, Some(&theirs));
                fields.extend(phrase_fields(&theirs));
                let by = (&group(&c), &theirs);
                epoch_from_lost(&c, &mut route, by, &to, T0 + MIN, &fields);
            }
            settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 30 * MIN, 2);
            assert!(opens_current(&c, &route, &theirs, &a), "leaves {leaves}");
            assert!(
                !opens_current(&c, &route, lost.device_key(), &a),
                "leaves {leaves}"
            );
            let epoch = epoch_of(&a);
            assert!(a.remove("lost", T0 + 2 * HOUR).is_some());
            // Before that check it writes its phrase's record once more.
            let at = T0 + 2 * HOUR + MIN;
            let records = fields_at(at, &phrase_fields(&theirs));
            let change = change_from_lost(&c, a.current_keys(), at, records);
            route.put("late", change);
            // The browser may be closed before the check that starts it.
            let mut a = restarted(&a);
            settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR, 3);
            assert_eq!((epoch_of(&a), epoch_of(&b)), (epoch + 1, epoch + 1));
            for e in [&mut a, &mut b] {
                assert!(!e.has_recovery() && !opens_current(&c, &route, &theirs, e));
                let kept = e.tokens_to_keep(T0 + 3 * HOUR).unwrap();
                assert_eq!(kept.len(), 2, "{kept:?}");
            }
            // One epoch does it, and then the removal is over.
            assert_eq!(a.removal, None);
            settle(&c, &mut route, &mut [&mut a, &mut b], T0 + DAY, 2);
            assert_eq!(epoch_of(&a), epoch + 1);
        }
    }

    #[test]
    fn a_device_that_hears_of_a_removal_first_leaves_the_phrase_out_too() {
        // a removes the lost device, but can't start an epoch: a file came to it damaged. b, which
        // reads of it first, starts one; what the lost device wrote last makes a phrase of its own
        // the group's.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let theirs = DeviceKey::generate(&c);
        lost.set_recovery(&theirs, &hash("theirs"), T0 + MIN);
        let all = &mut [&mut lost, &mut a, &mut b];
        settle(&c, &mut route, all, T0 + MIN, 2);
        b.edit("e", Kind::Setting, "value", json!(1), T0 + HOUR);
        route.sync(&c, &mut b, T0 + HOUR);
        let damaged = newest(&route);
        flip(&mut route, &damaged);
        route.read(&c, &mut a, T0 + HOUR + 1);
        a.remove("lost", T0 + HOUR + 1);
        assert!(!route
            .write(&c, &mut a, T0 + HOUR + 1)
            .contains(&UploadKind::Keys));
        let at = T0 + 2 * HOUR;
        let records = fields_at(at, &phrase_fields(&theirs));
        route.put(
            "late",
            change_from_lost(&c, lost.current_keys(), at, records),
        );
        let kinds = route.sync(&c, &mut b, T0 + HOUR + MIN);
        assert_eq!(kinds[0], UploadKind::Keys);
        for key in [&theirs, lost.device_key()] {
            assert!(!opens_current(&c, &route, key, &b));
        }
        assert!(!b.has_recovery());
    }

    #[test]
    fn a_key_that_went_to_a_device_nobody_knows_holds_nothing_up_for_long() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut left, lost] = synced(&c, &mut route, ["a", "b", "left", "lost"]);
        // The stolen device starts an epoch that goes to a device that isn't there as well.
        let stranger = DeviceKey::generate(&c);
        let (one, two) = (group(&c), EpochKeys::generate(&c, 2));
        let there = [&a, &b, &left, &lost].map(|e| e.device_key().public);
        let to: Vec<Key> = [stranger.public].into_iter().chain(there).collect();
        let read_to = route.cursor;
        let sealed = |to: &[Key]| keys::key_file_v4(&c, &one, &two, lost.device_key(), to, read_to);
        route.put("theirs", sealed(&to));
        let id = epoch_record_id(2);
        let members = ["a", "b", "left", "lost"].map(member_field);
        let records = fields_at(T0 + 12 * MIN, &epoch_fields(&id, &members, None));
        route.put("record", change_from_lost(&c, &two, T0 + 12 * MIN, records));
        let read = T0 + 12 * MIN;
        let all = &mut [&mut a, &mut b, &mut left];
        settle(&c, &mut route, all, read, 1);
        assert_eq!(a.current_keys(), &two);
        // A device leaves. The others wait for the record of the one they don't know, which may
        // just have been let in, but ten minutes only, though the stolen device seals the key to
        // it again and again.
        left.leave(read + MIN);
        route.sync(&c, &mut left, read + MIN);
        for i in 2..10 {
            route.put(&format!("again-{i}"), sealed(&[stranger.public]));
            let kinds = route.sync(&c, &mut a, read + i * MIN);
            assert!(!kinds.contains(&UploadKind::Keys), "minute {i}: {kinds:?}");
        }
        // Not for a removal: a device removed here is out at once.
        let mut other = a.clone();
        other.remove("lost", read + 9 * MIN);
        let up = other.next_upload(&c, read + 9 * MIN).unwrap();
        assert_eq!(up.kind, UploadKind::Keys);

        let kinds = route.sync(&c, &mut a, read + 10 * MIN);
        assert_eq!(kinds[0], UploadKind::Keys);
        assert!(!opens_current(&c, &route, left.device_key(), &a));
        assert!(opens_current(&c, &route, b.device_key(), &a));
    }

    #[test]
    fn a_devices_tokens_go_though_the_key_went_to_a_device_nobody_knows() {
        // As above, but the removal's own epoch goes to a device that only a knows.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, _lost) = removed_from_three(&c, &mut route);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 1);
        let stranger = DeviceKey::generate(&c);
        let two = a.current_keys().clone();
        let to = [&stranger, a.device_key(), b.device_key()].map(|k| k.public);
        let id = epoch_record_id(3);
        let members = ["a", "b"].map(member_field);
        let fields = epoch_fields(&id, &members, None);
        let by = (&two, a.device_key());
        let three = epoch_from_lost(&c, &mut route, by, &to, T0 + 2 * HOUR, &fields);
        route.sync(&c, &mut b, T0 + 2 * HOUR);
        assert_eq!(b.current_keys(), &three);
        assert_eq!(b.tokens_to_keep(T0 + 2 * HOUR + 9 * MIN), None);
        let kept = b.tokens_to_keep(T0 + 2 * HOUR + 10 * MIN);
        assert_eq!(kept, Some(["b", "a"].map(hash).to_vec()));
    }

    #[test]
    fn what_is_said_of_an_epoch_before_it_begins_doesnt_count() {
        // The stolen device lists itself, and a phrase of its own, as what the keys of the epochs
        // to come went to.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, _lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let theirs = DeviceKey::generate(&c);
        let ids: Vec<String> = (2..=40).map(epoch_record_id).collect();
        let members = [member_field("lost")];
        let ahead = ids
            .iter()
            .flat_map(|id| epoch_fields(id, &members, Some(&theirs)));
        let fields: Vec<Field> = ahead.chain(phrase_fields(&theirs)).collect();
        let at = T0 + MIN;
        let change = change_from_lost(&c, &group(&c), at, fields_at(at, &fields));
        route.put("ahead", change);
        settle(&c, &mut route, &mut [&mut a, &mut b], at, 2);
        assert!(!a.has_recovery() && !b.has_recovery());
        a.remove("lost", T0 + HOUR);
        let kinds = route.sync(&c, &mut a, T0 + HOUR);
        let keys = kinds.iter().filter(|kind| **kind == UploadKind::Keys);
        assert_eq!(keys.count(), 1, "{kinds:?}");
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 3);
        assert_eq!((epoch_of(&a), epoch_of(&b)), (2, 2));
        assert!(!a.has_recovery() && !b.has_recovery());
    }

    #[test]
    fn loading_drops_what_an_earlier_version_took_of_epochs_to_come() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, _b] = synced(&c, &mut route, ["a", "b"]);
        let ids = [epoch_record_id(1), epoch_record_id(9)];
        let members = [member_field("b")];
        let fields = ids.iter().flat_map(|id| epoch_fields(id, &members, None));
        let fields: Vec<Field> = fields.collect();
        a.records.merge_all(&fields_at(T0, &fields));
        // The epoch this device is starting itself is the exception: its key file is on its way.
        a.remove("b", T0 + HOUR);
        assert_eq!(a.next_upload(&c, T0 + HOUR).unwrap().kind, UploadKind::Keys);
        let a = restarted(&a);
        let has = |epoch| a.records().get(&epoch_record_id(epoch)).is_some();
        assert_eq!([1, 2, 9].map(has), [true, true, false]);
    }

    #[test]
    fn a_device_that_hides_having_the_key_as_it_leaves_is_left_out_all_the_same() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut lost, _x] = synced(&c, &mut route, ["a", "b", "lost", "x"]);
        // From here on the epoch's key came in a key file, which says whom it went to.
        a.remove("x", T0 + MIN);
        let all = &mut [&mut a, &mut b, &mut lost];
        settle(&c, &mut route, all, T0 + MIN, 2);
        // Another key in its record, and no place in the epoch's.
        let other = json!(b64(&DeviceKey::generate(&c).public));
        let (id, member) = (epoch_record_id(2), member_field("lost"));
        let fields = [
            ("lost", Kind::Device, DEVICE_PUBLIC_KEY, other),
            ("lost", Kind::Device, DEVICE_LEFT, json!(true)),
            (id.as_str(), Kind::Epoch, member.as_str(), json!(false)),
        ];
        let records = fields_at(T0 + HOUR, &fields);
        let change = change_from_lost(&c, lost.current_keys(), T0 + HOUR, records);
        route.put("leaves", change);
        settle(&c, &mut route, &mut [&mut b, &mut a], T0 + HOUR, 2);
        assert_eq!((epoch_of(&a), epoch_of(&b)), (3, 3));
        assert!(!opens_current(&c, &route, lost.device_key(), &a));
    }

    #[test]
    fn a_removed_device_neither_comes_back_nor_hides() {
        use crate::sync::records::REVIVED;
        // As it is removed, it writes, stamped later, that it came back, or that its record is of
        // another kind. Before that, it writes that b's is.
        let odd = Kind::Other("zz".into());
        for (kind, field) in [(Kind::Device, REVIVED), (odd.clone(), "x")] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, lost] = synced(&c, &mut route, ["a", "b", "lost"]);
            let hides = fields_at(T0 + MIN, &[("b", odd.clone(), "x", json!(1))]);
            route.put("hides", change_from_lost(&c, &group(&c), T0 + MIN, hides));
            route.read(&c, &mut a, T0 + HOUR);
            a.remove("lost", T0 + HOUR);
            let at = T0 + HOUR + 5 * MIN;
            let records = fields_at(at, &[("lost", kind, field, json!(true))]);
            route.put("late", change_from_lost(&c, &group(&c), at, records));
            route.write(&c, &mut a, T0 + HOUR);
            settle(&c, &mut route, &mut [&mut a, &mut b], at, 3);
            for e in [&a, &b] {
                assert_eq!(epoch_of(e), 2);
                let mut listed: Vec<String> = e.devices(at).into_iter().map(|d| d.id).collect();
                listed.sort();
                assert_eq!(listed, ["a", "b"]);
                assert!(!opens_current(&c, &route, lost.device_key(), e));
            }
        }
    }

    #[test]
    fn a_device_let_in_goes_by_the_keys_that_who_let_it_in_knows() {
        // The stolen device wrote a key and a token's hash of its own into b's record, which is
        // the first the new device reads of b.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, _lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let theirs = DeviceKey::generate(&c);
        let at = T0 + 30 * MIN;
        let fields = [
            (
                "b",
                Kind::Device,
                DEVICE_PUBLIC_KEY,
                json!(b64(&theirs.public)),
            ),
            ("b", Kind::Device, DEVICE_TOKEN_HASH, json!(hash("lost"))),
        ];
        let change = change_from_lost(&c, &group(&c), at, fields_at(at, &fields));
        route.put("swapped", change);
        route.sync(&c, &mut a, T0 + HOUR);
        let mut new = let_in(&c, &mut a, "new", T0 + HOUR);
        route.sync(&c, &mut a, T0 + HOUR);
        let own = b64(&b.device_key().public);
        route.read(&c, &mut new, T0 + HOUR + MIN);
        let said = |e: &Engine| {
            e.records()
                .get("b")?
                .text(DEVICE_PUBLIC_KEY)
                .map(String::from)
        };
        assert_ne!(said(&new), Some(own.clone()));
        assert_eq!(new.remove("lost", T0 + 2 * HOUR), Some(hash("lost")));
        route.write(&c, &mut new, T0 + 2 * HOUR);
        assert!(!opens_current(&c, &route, &theirs, &new));
        assert!(opens_current(&c, &route, b.device_key(), &new));
        let kept = new.tokens_to_keep(T0 + 2 * HOUR).unwrap();
        assert!(
            kept.contains(&hash("b")) && !kept.contains(&hash("lost")),
            "{kept:?}"
        );
        let all = &mut [&mut b, &mut a, &mut new];
        settle(&c, &mut route, all, T0 + 3 * HOUR, 3);
        assert_eq!(b.current_keys(), new.current_keys());
        assert_eq!(said(&new), Some(own));
    }

    #[test]
    fn a_welcome_names_the_devices_whose_records_were_written_over_first() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let keys: Vec<(String, DeviceKey)> = (0..10)
            .map(|n| (format!("d{n}"), DeviceKey::generate(&c)))
            .collect();
        let token = |n: usize| Some([n as u8 + 1; 32]);
        for (n, (name, key)) in keys.iter().enumerate() {
            let own = Hello {
                token: token(n),
                ..hello(name, key)
            };
            a.admit(&c, &own, T0 + n as u64 * MIN);
        }
        let other = json!(b64(&[8; 32]));
        a.edit(
            "d2",
            Kind::Device,
            DEVICE_PUBLIC_KEY,
            other.clone(),
            T0 + HOUR,
        );
        a.edit("d5", Kind::Device, DEVICE_TOKEN_HASH, other, T0 + HOUR);
        a.edit("d9", Kind::Device, DEVICE_LEFT, json!(true), T0 + HOUR);
        let known = a.known_devices(4, T0 + HOUR);
        let mut first: Vec<&str> = known.iter().map(|d| d.id.as_str()).collect();
        first[..2].sort();
        // Then this device and the one that synced last; none that left.
        assert_eq!(first, ["d2", "d5", "a", "d8"]);
        for d in &known {
            let own = keys.iter().find(|(name, _)| *name == d.id);
            let own = own.map_or(a.device_key().public, |(_, key)| key.public);
            assert_eq!(d.public_key, own, "{}", d.id);
        }
        for d in &known {
            let n = keys.iter().position(|(name, _)| *name == d.id);
            let own = n.and_then(token);
            let own = own.map_or(hash("a"), |t| crate::sync::store::token_hash(&c, &t));
            assert_eq!(d.token_hash.map(|hash| b64(&hash)), Some(own), "{}", d.id);
        }
    }

    #[test]
    fn the_keys_devices_are_known_by_are_saved_and_noted_from_older_state() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [a, b, _lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        // As a version that didn't keep them saved it.
        let mut saved: Value = serde_json::from_str(&a.save()).unwrap();
        let fields = saved.as_object_mut().unwrap();
        for field in ["device_keys", "device_tokens", "removal", "in_use_since"] {
            assert!(fields.remove(field).is_some(), "{field}");
        }
        let load =
            |saved: &Value| Engine::load(&saved.to_string(), a.device_key().clone(), a.all_keys());
        let mut older = load(&saved).unwrap();
        // Another key in b's record comes only then.
        let theirs = DeviceKey::generate(&c);
        let change = key_change(&c, &group(&c), "b", &theirs.public);
        route.put("swapped", change);
        route.read(&c, &mut older, T0 + HOUR);
        let own = b.device_key().public;
        for e in [&older, &restarted(&older)] {
            let there = e.remaining_devices();
            let b_there = there.iter().find(|(id, _)| id == "b");
            assert_eq!(b_there.map(|(_, key)| *key), Some(own));
        }
        for (field, value) in [
            ("device_keys", json!("b")),
            ("device_tokens", json!([1])),
            ("removal", json!({"key": "short"})),
            ("in_use_since", json!(["short", 1])),
        ] {
            let mut bad = saved.clone();
            bad[field] = value;
            assert_eq!(load(&bad).err(), Some(LoadError(field.into())));
        }
    }

    #[test]
    fn a_device_goes_by_no_key_or_token_that_isnt_one() {
        // The first a record gives may be anything: the first that is a key counts.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b] = synced(&c, &mut route, ["a", "b"]);
        let new = DeviceKey::generate(&c);
        let own = |key: Value, token: Value| {
            let field = |name, value| ("new", Kind::Device, name, value);
            [
                field(DEVICE_PUBLIC_KEY, key),
                field(DEVICE_TOKEN_HASH, token),
            ]
        };
        let (key, token) = (json!(b64(&new.public)), json!(hash("new")));
        for (n, fields) in [own(json!("junk"), json!(5)), own(key, token)]
            .iter()
            .enumerate()
        {
            let at = T0 + (1 + n as u64) * HOUR;
            let change = change_from_lost(&c, &group(&c), at, fields_at(at, fields));
            route.put(&format!("new-{n}"), change);
            settle(&c, &mut route, &mut [&mut a, &mut b], at, 1);
        }
        let there = a.remaining_devices();
        assert!(
            there.contains(&("new".to_string(), new.public)),
            "{there:?}"
        );
        assert_eq!(a.remove("new", T0 + DAY), Some(hash("new")));
    }

    #[test]
    fn a_device_waits_for_its_key_though_who_let_it_in_was_written_over() {
        // The stolen device writes a key of its own into a's record, and a's into its own, which it
        // says left. Then a lets a new device in while b starts an epoch.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, _lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let field = |id, name, value| (id, Kind::Device, name, value);
        let fields = [
            field(
                "a",
                DEVICE_PUBLIC_KEY,
                json!(b64(&DeviceKey::generate(&c).public)),
            ),
            field(
                "lost",
                DEVICE_PUBLIC_KEY,
                json!(b64(&a.device_key().public)),
            ),
            field("lost", DEVICE_LEFT, json!(true)),
        ];
        let at = T0 + 30 * MIN;
        let change = change_from_lost(&c, &group(&c), at, fields_at(at, &fields));
        route.put("swapped", change);
        let mut new = let_in(&c, &mut a, "new", T0 + HOUR);
        b.remove("lost", T0 + HOUR);
        route.sync(&c, &mut b, T0 + HOUR);
        route.read(&c, &mut new, T0 + HOUR + MIN);
        assert!(new.keys.lacking().is_some());
        assert!(!new.is_left_out(T0 + HOUR + MIN));
        let all = &mut [&mut a, &mut new, &mut b];
        settle(&c, &mut route, all, T0 + 2 * HOUR, 3);
        assert_eq!(new.current_keys(), a.current_keys());
    }

    #[test]
    fn a_device_leaves_only_when_it_says_so_itself() {
        // The stolen device writes that a left: stamped so that a can put that right, or so that no
        // device ever can.
        let last = Stamp::new(u64::MAX, u32::MAX, "lost");
        for at in [Stamp::new(T0 + MIN, 0, "lost"), last.clone()] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, lost] = synced(&c, &mut route, ["a", "b", "lost"]);
            let mut records = RecordSet::new();
            records.set("a", Kind::Device, DEVICE_LEFT, json!(true), at.clone());
            route.put("left", change_from_lost(&c, &group(&c), T0 + MIN, records));
            route.read(&c, &mut a, T0 + MIN);
            assert!(!a.is_leaving());
            assert_eq!(a.devices(T0 + MIN).len(), 3);
            a.remove("lost", T0 + HOUR);
            assert_eq!(route.write(&c, &mut a, T0 + HOUR)[0], UploadKind::Keys);
            assert_eq!(epoch_of(&a), 2);
            assert!(opens_current(&c, &route, a.device_key(), &a));
            assert!(!opens_current(&c, &route, lost.device_key(), &a));
            let kept = a.tokens_to_keep(T0 + HOUR).unwrap();
            assert_eq!(kept, ["a", "b"].map(hash));
            if at != last {
                route.sync(&c, &mut b, T0 + 2 * HOUR);
                assert_eq!(b.devices(T0 + 2 * HOUR).len(), 2);
                assert_eq!(b.current_keys(), a.current_keys());
            }
        }
    }

    #[test]
    fn a_device_that_leaves_still_does_after_a_restart() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut left] = synced(&c, &mut route, ["a", "b", "left"]);
        left.leave(T0 + HOUR);
        route.sync(&c, &mut left, T0 + HOUR);
        a.leave(T0 + HOUR);
        let mut a = restarted(&a);
        assert!(a.is_leaving() && !b.is_leaving());
        // Nor does it start the epoch that comes after the other one left.
        let kinds = route.sync(&c, &mut a, T0 + HOUR);
        assert!(!kinds.contains(&UploadKind::Keys), "{kinds:?}");
        assert_eq!(route.sync(&c, &mut b, T0 + HOUR)[0], UploadKind::Keys);
        assert_eq!(b.devices(T0 + HOUR).len(), 1);
        assert!(!opens_current(&c, &route, a.device_key(), &b));
        // State from before this was saved is of a device that stays.
        let mut saved: Value = serde_json::from_str(&a.save()).unwrap();
        assert!(saved.as_object_mut().unwrap().remove("leaving").is_some());
        let load =
            |saved: &Value| Engine::load(&saved.to_string(), a.device_key().clone(), a.all_keys());
        assert!(!load(&saved).unwrap().is_leaving());
        saved["leaving"] = json!("yes");
        assert_eq!(load(&saved).err(), Some(LoadError("leaving".into())));
    }

    #[test]
    fn nothing_a_device_writes_into_a_keys_record_drops_it() {
        // Its own record, the phrase's or the epoch's: that it is in a deleted profile, or in a
        // space of one, or in a folder deleted over a year ago; or that it was deleted then itself.
        let set = |records: &mut RecordSet, id: &str, kind, field, value: &str, at: u64| {
            records.set(id, kind, field, json!(value), Stamp::new(at, 0, "lost"));
        };
        // The profile's delete stays for as long as the stolen device hasn't confirmed it.
        for (case, confirmed) in [
            ("profile", false),
            ("profile", true),
            ("space", false),
            ("space", true),
            ("folder", true),
            ("deleted", true),
        ] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, mut lost] = synced(&c, &mut route, ["a", "b", "lost"]);
            let ours = DeviceKey::generate(&c);
            a.set_recovery(&ours, &hash("ours"), T0 + MIN);
            let all = &mut [&mut a, &mut b, &mut lost];
            settle(&c, &mut route, all, T0 + MIN, 3);
            let epoch = epoch_record_id(epoch_of(&a));
            let mut records = RecordSet::new();
            let long_ago = Stamp::new(2, 0, "lost");
            let done = format!("{}lost", profiles::DONE);
            let at = T0 + HOUR;
            records.delete("p", Kind::Profile, Stamp::new(at, 0, "lost"));
            if confirmed {
                records.set(
                    "p",
                    Kind::Profile,
                    &done,
                    json!(true),
                    Stamp::new(at, 0, "lost"),
                );
            }
            set(&mut records, "s", Kind::Space, "profile", "p", at);
            records.delete("x", Kind::BookmarkFolder, long_ago.clone());
            for (id, kind) in [
                ("lost", Kind::Device),
                (RECOVERY_RECORD, Kind::Recovery),
                (&epoch, Kind::Epoch),
            ] {
                match case {
                    "profile" => set(&mut records, id, kind, "profile", "p", at),
                    "space" => set(&mut records, id, kind, "space", "s", at),
                    "folder" => set(&mut records, id, kind, "parent", "x", 1),
                    // Deleting the phrase's ends the phrase, as emptying it does.
                    _ if kind != Kind::Recovery => {
                        records.delete(id, kind, long_ago.clone());
                    }
                    _ => {}
                }
            }
            route.put(
                "hides",
                change_from_lost(&c, lost.current_keys(), at, records),
            );
            let mut e = [a, b];
            for round in 0..3 {
                for e in &mut e {
                    route.read(&c, e, at + round);
                    e.confirm_profile_gone("p", at + round);
                    route.write(&c, e, at + round);
                    e.after_merge(at + round);
                }
            }
            let [mut a, mut b] = e;
            assert_eq!(a.records().get("p").is_none(), confirmed, "{case}");
            assert_eq!(a.has_recovery(), case != "deleted", "{case}");
            if case != "deleted" {
                assert_eq!(a.devices(at).len(), 3, "{case}");
                assert_eq!(a.remove("lost", at + HOUR), Some(hash("lost")), "{case}");
            }
            settle(&c, &mut route, &mut [&mut a, &mut b], at + HOUR, 3);
            for e in [&mut a, &mut b] {
                assert_eq!(epoch_of(e), 3, "{case}");
                assert!(!opens_current(&c, &route, lost.device_key(), e), "{case}");
                // Nor does time: it stays removed.
                e.after_merge(at + 1000 * DAY);
                let device = e.records().get("lost");
                assert!(device.is_some_and(Record::is_deleted), "{case}");
                assert!(e.records().get(&epoch).is_some(), "{case}");
                assert!(e.records().get(RECOVERY_RECORD).is_some(), "{case}");
            }
        }
    }

    #[test]
    fn an_epochs_devices_are_noted_though_its_record_was_deleted() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b] = synced(&c, &mut route, ["a", "b"]);
        let mut records = RecordSet::new();
        let at = T0 + MIN;
        records.delete(&epoch_record_id(1), Kind::Epoch, Stamp::new(at, 0, "lost"));
        route.put("deleted", change_from_lost(&c, &group(&c), at, records));
        settle(&c, &mut route, &mut [&mut a, &mut b], at, 1);
        let mut new = let_in(&c, &mut a, "new", T0 + HOUR);
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut new, &mut b],
            T0 + HOUR,
            1,
        );
        for e in [&a, &b, &new] {
            assert!(e.is_member("new"), "{}", e.device());
        }
    }

    #[test]
    fn a_removed_device_doesnt_stay_in_as_another() {
        // The stolen device makes up a device that has its own key and token: before it is
        // removed, or in a file that the device removing it reads right after.
        for late in [false, true] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, lost] = synced(&c, &mut route, ["a", "b", "lost"]);
            let ghost = |field, value| ("0-ghost", Kind::Device, field, value);
            let fields = [
                ghost(DEVICE_NAME, json!("Tablet")),
                ghost(DEVICE_PUBLIC_KEY, json!(b64(&lost.device_key().public))),
                ghost(DEVICE_TOKEN_HASH, json!(hash("lost"))),
                ghost(DEVICE_LET_IN_BY, json!("a")),
            ];
            let at = T0 + HOUR;
            let change = change_from_lost(&c, &group(&c), at, fields_at(at, &fields));
            if late {
                a.remove("lost", at);
            }
            route.put("ghost", change);
            route.read(&c, &mut a, at);
            if !late {
                assert_eq!(a.remove("lost", at), Some(hash("lost")));
            }
            route.write(&c, &mut a, at);
            settle(&c, &mut route, &mut [&mut a, &mut b], at + MIN, 3);
            for e in [&mut a, &mut b] {
                assert_eq!(epoch_of(e), 2, "late {late}");
                assert!(
                    !opens_current(&c, &route, lost.device_key(), e),
                    "late {late}"
                );
                let kept = e.tokens_to_keep(at + 2 * HOUR).unwrap();
                assert!(!kept.contains(&hash("lost")), "late {late}: {kept:?}");
            }
            // Where a version that didn't note whose key is whose saved both: the removed one's.
            let mut saved: Value = serde_json::from_str(&a.save()).unwrap();
            for field in ["device_keys", "device_tokens"] {
                saved.as_object_mut().unwrap().remove(field);
            }
            let older = Engine::load(&saved.to_string(), a.device_key().clone(), a.all_keys());
            let older = older.unwrap();
            assert_eq!(
                older.epoch_recipients(),
                a.epoch_recipients(),
                "late {late}"
            );
            assert!(!older.epoch_recipients().contains(&lost.device_key().public));
            assert!(!older.group_token_hashes(9, at).contains(&hash("lost")));
        }
    }

    #[test]
    fn a_device_goes_by_its_own_key_and_token_whatever_others_say() {
        // In its own record, whose last stamp the stolen device took, and in a welcome.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [_a, mut b, _lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let theirs = DeviceKey::generate(&c);
        b.take_known_devices(&[KnownDevice {
            id: "b".into(),
            public_key: theirs.public,
            token_hash: key_from(&hash("lost")),
        }]);
        let last = Stamp::new(u64::MAX, u32::MAX, "lost");
        let mut records = RecordSet::new();
        let key = json!(b64(&theirs.public));
        records.set("b", Kind::Device, DEVICE_PUBLIC_KEY, key, last);
        route.put("last", change_from_lost(&c, &group(&c), T0 + HOUR, records));
        route.read(&c, &mut b, T0 + HOUR);
        assert_eq!(b.remove("lost", T0 + HOUR), Some(hash("lost")));
        route.write(&c, &mut b, T0 + HOUR);
        assert!(opens_current(&c, &route, b.device_key(), &b));
        assert!(!opens_current(&c, &route, &theirs, &b));
        assert_eq!(b.group_token_hashes(9, T0 + HOUR), ["b", "a"].map(hash));
    }

    #[test]
    fn a_phrase_that_isnt_there_leaves_nothing_to_take_off() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b] = synced(&c, &mut route, ["a", "b"]);
        assert_eq!(a.remove_recovery(T0 + HOUR), None);
        let kinds = route.sync(&c, &mut a, T0 + HOUR);
        assert!(!kinds.contains(&UploadKind::Keys), "{kinds:?}");
        assert_eq!(a.tokens_to_keep(T0 + HOUR), None);
        // Nor does the group's first one.
        let ours = DeviceKey::generate(&c);
        assert_eq!(a.set_recovery(&ours, &hash("ours"), T0 + 2 * HOUR), None);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR, 3);
        assert_eq!(a.tokens_to_keep(T0 + 5 * DAY), None);
    }

    #[test]
    fn a_phrase_ends_whatever_the_epochs_record_says_of_it() {
        // The stolen device writes there that the key didn't go to the phrase. Then the phrase is
        // removed; or a device that started no epoch for that had emptied its record.
        for emptied in [false, true] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let names = ["a", "b", "lost", "left"];
            let [mut a, mut b, mut lost, mut left] = synced(&c, &mut route, names);
            let ours = DeviceKey::generate(&c);
            a.set_recovery(&ours, &hash("ours"), T0 + MIN);
            let all = &mut [&mut a, &mut b, &mut lost, &mut left];
            settle(&c, &mut route, all, T0 + MIN, 3);
            // The phrase wrote the key file of its own epoch, and a device that of this one.
            left.leave(T0 + 2 * HOUR);
            let all = &mut [&mut left, &mut a, &mut b, &mut lost];
            settle(&c, &mut route, all, T0 + 2 * HOUR, 2);
            assert!(a.phrase().is_none() && a.has_recovery());
            assert_ne!(a.keys.current().writer, Some(ours.public));
            assert_eq!(epoch_of(&a), 3);
            let id = epoch_record_id(3);
            let fields = if emptied {
                let field = |name| (RECOVERY_RECORD, Kind::Recovery, name, Value::Null);
                vec![field(RECOVERY_PUBLIC_KEY), field(RECOVERY_TOKEN_HASH)]
            } else {
                epoch_fields(&id, &[], None)
            };
            let records = fields_at(T0 + DAY, &fields);
            let change = change_from_lost(&c, lost.current_keys(), T0 + DAY, records);
            route.put("change", change);
            route.read(&c, &mut a, T0 + DAY);
            if !emptied {
                assert_eq!(a.remove_recovery(T0 + DAY), Some(hash("ours")));
            }
            assert_eq!(route.write(&c, &mut a, T0 + DAY)[0], UploadKind::Keys);
            assert!(!a.has_recovery() && !opens_current(&c, &route, &ours, &a));
        }
    }

    #[test]
    fn a_phrase_that_opens_the_group_outlasts_a_removal() {
        // It is kept here for as long as one device may not have read its epoch.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, _away, _lost] = synced(&c, &mut route, ["a", "b", "away", "lost"]);
        a.remove("lost", T0 + HOUR);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 2);
        let ours = DeviceKey::generate(&c);
        a.set_recovery(&ours, &hash("ours"), T0 + 2 * HOUR);
        for at in [T0 + 2 * HOUR, T0 + 3 * DAY] {
            settle(&c, &mut route, &mut [&mut a, &mut b], at, 3);
            assert!(a.phrase().is_some() && a.has_recovery() && b.has_recovery());
            assert_eq!(epoch_of(&a), 3);
            assert!(opens_current(&c, &route, &ours, &a));
        }
    }

    #[test]
    fn a_phrase_outlives_an_epoch_whose_record_is_days_late() {
        // In a group that had a removal, where a phrase that lacks the key after a day ends. The
        // device that starts the next epoch stops right after its key file: one of version 2
        // doesn't say whom it went to.
        for says_whom in [true, false] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let names = ["a", "b", "c", "lost", "left"];
            let [mut a, mut b, mut d, _lost, mut left] = synced(&c, &mut route, names);
            if !says_whom {
                let reads = ("c", Kind::Device, DEVICE_READS, json!(2));
                let records = fields_at(T0 + MIN, &[reads]);
                route.put("reads", change_from_lost(&c, &group(&c), T0 + MIN, records));
            }
            a.remove("lost", T0 + HOUR);
            settle(
                &c,
                &mut route,
                &mut [&mut a, &mut b, &mut left],
                T0 + HOUR,
                2,
            );
            // c is away, so a keeps the phrase's key: a copy of the words is all b has to go by.
            let ours = DeviceKey::generate(&c);
            a.set_recovery(&ours, &hash("ours"), T0 + 2 * HOUR);
            let there = &mut [&mut a, &mut b, &mut left];
            settle(&c, &mut route, there, T0 + 2 * HOUR, 2);
            assert!(a.phrase().is_some() && b.is_the_phrase(&ours.public));
            left.leave(T0 + 2 * DAY);
            route.sync(&c, &mut left, T0 + 2 * DAY);
            route.read(&c, &mut b, T0 + 2 * DAY);
            upload_epoch(&c, &mut route, &mut b, T0 + 2 * DAY);
            route.sync(&c, &mut a, T0 + 2 * DAY + MIN);
            assert!(a.epoch_untold(), "{says_whom}");
            assert_eq!(a.keys.current().recipients.is_some(), says_whom);
            assert!(a.is_the_phrase(&ours.public) || !says_whom);
            assert_eq!(a.recovery_key(), Some(ours.public), "{says_whom}");
            // Nor once it goes on without b.
            settle(
                &c,
                &mut route,
                &mut [&mut a, &mut d],
                T0 + 2 * DAY + 20 * MIN,
                3,
            );
            assert!(!a.epoch_untold() && a.has_recovery(), "{says_whom}");
            assert!(opens_current(&c, &route, &ours, &a), "{says_whom}");
        }
    }

    #[test]
    fn a_phrase_ends_after_a_day_when_a_key_file_left_it_out_even_without_its_record() {
        // Nothing of a's phrase goes up before its browser closes, and b stops right after the key
        // file of the epoch that it starts meanwhile.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let names = ["a", "b", "lost", "left"];
        let [mut a, mut b, _lost, mut left] = synced(&c, &mut route, names);
        a.remove("lost", T0 + HOUR);
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut left],
            T0 + HOUR,
            2,
        );
        let ours = DeviceKey::generate(&c);
        a.set_recovery(&ours, &hash("ours"), T0 + 2 * HOUR);
        left.leave(T0 + 3 * HOUR);
        route.sync(&c, &mut left, T0 + 3 * HOUR);
        route.read(&c, &mut b, T0 + 3 * HOUR);
        upload_epoch(&c, &mut route, &mut b, T0 + 3 * HOUR);
        for minute in [0, 20] {
            route.sync(&c, &mut a, T0 + 2 * DAY + minute * MIN);
            assert!(a.epoch_untold() && !a.has_recovery(), "minute {minute}");
        }
        assert!(!opens_current(&c, &route, &ours, &a));
    }

    #[test]
    fn a_phrase_stays_the_groups_while_an_epochs_record_is_still_to_come() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut left] = synced(&c, &mut route, ["a", "b", "left"]);
        let (ours, other) = (DeviceKey::generate(&c), DeviceKey::generate(&c));
        a.set_recovery(&ours, &hash("ours"), T0 + HOUR);
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut left],
            T0 + HOUR,
            3,
        );
        assert!(a.phrase().is_none() && a.is_the_phrase(&ours.public));
        left.leave(T0 + DAY);
        route.sync(&c, &mut left, T0 + DAY);
        route.read(&c, &mut b, T0 + DAY);
        upload_epoch(&c, &mut route, &mut b, T0 + DAY);
        route.read(&c, &mut a, T0 + DAY);
        assert!(a.epoch_untold() && a.phrase_key().is_none());
        assert!(a.is_the_phrase(&ours.public) && !a.is_the_phrase(&other.public));
        // One that a removal's epoch leaves out isn't, before the record says so.
        settle(&c, &mut route, &mut [&mut b, &mut a], T0 + DAY + MIN, 2);
        b.remove("left", T0 + 2 * DAY);
        upload_epoch(&c, &mut route, &mut b, T0 + 2 * DAY);
        route.read(&c, &mut a, T0 + 2 * DAY);
        assert!(a.epoch_untold() && a.recovery_key() == Some(ours.public));
        assert!(!a.is_the_phrase(&ours.public));
    }

    #[test]
    fn a_phrase_lost_for_days_ends_where_a_device_only_left() {
        // Its maker's browser was closed before its epoch began, while another epoch did. The
        // others keep only the group's tokens after a device left, too, so its own is gone.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut left] = synced(&c, &mut route, ["a", "b", "left"]);
        let ours = DeviceKey::generate(&c);
        b.set_recovery(&ours, &hash("ours"), T0 + HOUR);
        left.leave(T0 + 2 * HOUR);
        settle(&c, &mut route, &mut [&mut left, &mut a], T0 + 2 * HOUR, 2);
        assert_eq!(epoch_of(&a), 2);
        settle(&c, &mut route, &mut [&mut b, &mut a], T0 + 5 * DAY, 3);
        assert!(!a.has_recovery() && !b.has_recovery());
    }

    #[test]
    fn a_removal_leaves_out_the_device_that_an_epoch_just_left_out() {
        // a stops right after the key file of the epoch that removing "lost" starts, and b
        // removes "old" before it has heard why that began. A key file of version 2 doesn't say
        // whom it went to: then it goes to every device b knows.
        for says_whom in [true, false] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let names = ["a", "b", "lost", "old"];
            let [mut a, mut b, lost, old] = synced(&c, &mut route, names);
            if !says_whom {
                let reads = ("c", Kind::Device, DEVICE_READS, json!(2));
                let records = fields_at(T0 + MIN, &[reads]);
                route.put("reads", change_from_lost(&c, &group(&c), T0 + MIN, records));
            }
            route.read(&c, &mut a, T0 + HOUR);
            a.remove("lost", T0 + HOUR);
            upload_epoch(&c, &mut route, &mut a, T0 + HOUR);
            route.read(&c, &mut b, T0 + HOUR);
            assert_eq!(b.keys.current().recipients.is_some(), says_whom);
            b.remove("old", T0 + HOUR);
            upload_epoch(&c, &mut route, &mut b, T0 + HOUR);
            assert_eq!(epoch_of(&b), 3);
            assert!(opens_current(&c, &route, a.device_key(), &b), "{says_whom}");
            assert!(
                !opens_current(&c, &route, old.device_key(), &b),
                "{says_whom}"
            );
            let again = opens_current(&c, &route, lost.device_key(), &b);
            assert_eq!(again, !says_whom);
            // Once b hears of it, it starts another.
            settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR, 3);
            assert_eq!(a.current_keys(), b.current_keys());
            assert!(
                !opens_current(&c, &route, lost.device_key(), &b),
                "{says_whom}"
            );
        }
    }

    #[test]
    fn a_device_that_left_doesnt_come_back_as_the_phrase() {
        // The stolen device starts an epoch that goes to one that left, and calls its key the
        // phrase's: with every epoch that leaves it out, the phrase would get the key again.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut left, lost] = synced(&c, &mut route, ["a", "b", "left", "lost"]);
        let to = [&a, &b, &lost, &left].map(|e| e.device_key().public);
        left.leave(T0 + MIN);
        settle(
            &c,
            &mut route,
            &mut [&mut left, &mut a, &mut b],
            T0 + MIN,
            2,
        );
        assert_eq!(epoch_of(&a), 2);
        let id = epoch_record_id(3);
        let members = ["a", "b", "lost"].map(member_field);
        let mut fields = epoch_fields(&id, &members, Some(left.device_key()));
        fields.extend(phrase_fields(left.device_key()));
        let before = a.current_keys().clone();
        epoch_from_lost(
            &c,
            &mut route,
            (&before, lost.device_key()),
            &to,
            T0 + HOUR,
            &fields,
        );
        // Route::write fails the test when one check uploads without end.
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 3);
        assert_eq!((epoch_of(&a), epoch_of(&b)), (4, 4));
        assert!(!a.has_recovery() && !opens_current(&c, &route, left.device_key(), &a));
    }

    #[test]
    fn an_epochs_record_alone_vouches_for_no_phrase() {
        // The stolen device writes there that the key went to its phrase. The key file doesn't.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut lost, _x] = synced(&c, &mut route, ["a", "b", "lost", "x"]);
        a.remove("x", T0 + MIN);
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut lost],
            T0 + MIN,
            2,
        );
        let theirs = DeviceKey::generate(&c);
        let id = epoch_record_id(2);
        let mut fields = epoch_fields(&id, &[], Some(&theirs));
        fields.extend(phrase_fields(&theirs));
        let records = fields_at(T0 + HOUR, &fields);
        let change = change_from_lost(&c, lost.current_keys(), T0 + HOUR, records);
        route.put("theirs", change);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 3);
        for e in [&a, &b] {
            // Nor does it start an epoch, to leave out what never had the key.
            assert_eq!(epoch_of(e), 2);
            assert!(!e.has_recovery());
            assert!(!e.group_token_hashes(9, T0 + HOUR).contains(&hash("theirs")));
        }
        // The next epoch's record doesn't name it either.
        b.leave(T0 + DAY);
        settle(&c, &mut route, &mut [&mut b, &mut a], T0 + DAY, 1);
        let record = a.records().get(&epoch_record_id(3)).unwrap();
        assert_eq!(record.value(EPOCH_RECOVERY), Some(&Value::Null));
    }

    #[test]
    fn a_key_that_no_device_of_the_group_wrote_is_replaced() {
        // After ten minutes: its writer may have been let in just now, its record still to come.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b] = synced(&c, &mut route, ["a", "b"]);
        let made_up = DeviceKey::generate(&c);
        let id = epoch_record_id(2);
        let members = ["a", "b"].map(member_field);
        let to = [a.device_key(), b.device_key(), &made_up].map(|k| k.public);
        let fields = epoch_fields(&id, &members, None);
        epoch_from_lost(
            &c,
            &mut route,
            (&group(&c), &made_up),
            &to,
            T0 + HOUR,
            &fields,
        );
        for minute in 0..10 {
            let kinds = route.sync(&c, &mut b, T0 + HOUR + minute * MIN);
            assert_eq!(epoch_of(&b), 2);
            assert!(!kinds.contains(&UploadKind::Keys), "minute {minute}");
        }
        let kinds = route.sync(&c, &mut b, T0 + HOUR + 10 * MIN);
        assert_eq!(kinds.first(), Some(&UploadKind::Keys));
        assert!(!opens_current(&c, &route, &made_up, &b));
        route.sync(&c, &mut a, T0 + HOUR + 11 * MIN);
        assert_eq!(a.current_keys(), b.current_keys());
    }

    #[test]
    fn a_device_that_stopped_after_its_key_file_starts_the_epoch_again_whoever_wrote_that() {
        // For a device that left, written by the device; for a phrase, by the phrase. What it had
        // saved doesn't have the epoch.
        for for_phrase in [false, true] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, mut left] = synced(&c, &mut route, ["a", "b", "left"]);
            let ours = DeviceKey::generate(&c);
            if for_phrase {
                a.set_recovery(&ours, &hash("ours"), T0 + HOUR);
            } else {
                left.leave(T0 + HOUR);
                route.sync(&c, &mut left, T0 + HOUR);
                route.read(&c, &mut a, T0 + HOUR);
            }
            let before = a.clone();
            upload_epoch(&c, &mut route, &mut a, T0 + HOUR);
            let mut a = restarted(&before);
            a.keep_phrase(&ours);
            let kinds = route.sync(&c, &mut a, T0 + HOUR + 1);
            assert_eq!(kinds[0], UploadKind::Keys, "{for_phrase}");
            assert_eq!(epoch_of(&a), 3);
            assert!(a.records().get(&epoch_record_id(3)).is_some());
            settle(&c, &mut route, &mut [&mut b, &mut a], T0 + 2 * HOUR, 2);
            assert_eq!((epoch_of(&a), epoch_of(&b)), (3, 3));
            assert_eq!(b.has_recovery(), for_phrase);
        }
    }

    #[test]
    fn one_removal_starts_one_epoch_though_the_browser_stops_right_after_its_key_file() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, _lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        a.remove("lost", T0 + HOUR);
        upload_epoch(&c, &mut route, &mut a, T0 + HOUR);
        let mut a = restarted(&a);
        assert!(a.removal.is_some() && !a.removal_open());
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 2);
        assert_eq!((epoch_of(&a), epoch_of(&b)), (2, 2));
    }

    #[test]
    fn a_phrases_maker_waits_to_hear_why_an_epoch_left_it_out() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, _away, _lost] = synced(&c, &mut route, ["a", "b", "away", "lost"]);
        let ours = DeviceKey::generate(&c);
        a.set_recovery(&ours, &hash("ours"), T0 + HOUR);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 3);
        assert!(a.phrase().is_some());
        // Because b removed a device, which ended the phrase: b stops right after its key file.
        b.remove("lost", T0 + DAY);
        upload_epoch(&c, &mut route, &mut b, T0 + DAY);
        let kinds = route.sync(&c, &mut a, T0 + DAY + 1);
        assert!(!kinds.contains(&UploadKind::Keys), "{kinds:?}");
        settle(&c, &mut route, &mut [&mut b, &mut a], T0 + DAY + MIN, 2);
        assert_eq!((epoch_of(&a), epoch_of(&b)), (3, 3));
        assert!(a.phrase().is_none() && !a.has_recovery());
    }

    #[test]
    fn an_epoch_nobody_tells_of_is_replaced_when_its_key_file_doesnt_say_whom_it_went_to() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, _lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let reads = ("c", Kind::Device, DEVICE_READS, json!(2));
        let records = fields_at(T0 + MIN, &[reads]);
        route.put("reads", change_from_lost(&c, &group(&c), T0 + MIN, records));
        route.read(&c, &mut a, T0 + HOUR);
        a.remove("lost", T0 + HOUR);
        upload_epoch(&c, &mut route, &mut a, T0 + HOUR);
        assert_eq!(
            key_version_on(&route, 2),
            Some(keys::LEGACY_KEY_FILE_VERSION)
        );
        for minute in 0..10 {
            let kinds = route.sync(&c, &mut b, T0 + HOUR + minute * MIN);
            assert!(!kinds.contains(&UploadKind::Keys), "minute {minute}");
        }
        let kinds = route.sync(&c, &mut b, T0 + HOUR + 10 * MIN);
        assert_eq!(kinds[0], UploadKind::Keys);
    }

    #[test]
    fn how_long_a_key_has_been_in_use_is_counted_here() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        a.read_through(T0);
        assert!(!a.abandoned(T0 + 9 * MIN) && a.abandoned(T0 + 10 * MIN));
        // From when this device got the key: not from an older one's time.
        start_epoch(&mut a, EpochKeys::generate(&c, 2), 1);
        assert!(!a.abandoned(T0 + DAY));
        a.read_through(T0 + DAY);
        assert!(!a.abandoned(T0 + DAY + 9 * MIN));
        // Across a restart, and not from a time that this device's clock, since set back, hasn't
        // reached again.
        let mut a = restarted(&a);
        a.read_through(T0 + DAY + 9 * MIN);
        assert!(a.abandoned(T0 + DAY + 10 * MIN));
        a.read_through(T0 + HOUR);
        assert!(!a.abandoned(T0 + HOUR + 9 * MIN) && a.abandoned(T0 + HOUR + 10 * MIN));
    }

    #[test]
    fn a_phrase_starts_an_epoch_of_its_own_though_another_went_to_it() {
        // As an older version's device starts it for any phrase that the group's record names.
        // Restoring from the phrase trusts only a key file that the phrase wrote.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, b] = synced(&c, &mut route, ["a", "b"]);
        let ours = DeviceKey::generate(&c);
        a.set_recovery(&ours, &hash("ours"), T0 + HOUR);
        let id = epoch_record_id(2);
        let members = ["a", "b"].map(member_field);
        let to = [a.device_key(), b.device_key(), &ours].map(|k| k.public);
        let fields = epoch_fields(&id, &members, Some(&ours));
        epoch_from_lost(
            &c,
            &mut route,
            (&group(&c), b.device_key()),
            &to,
            T0 + HOUR,
            &fields,
        );
        assert_eq!(route.sync(&c, &mut a, T0 + HOUR)[0], UploadKind::Keys);
        assert_eq!(epoch_of(&a), 3);
        assert_eq!(a.keys.current().writer, Some(ours.public));
        let kinds = route.sync(&c, &mut a, T0 + HOUR + 1);
        assert!(!kinds.contains(&UploadKind::Keys), "{kinds:?}");
    }

    #[test]
    fn a_phrases_key_written_as_a_devices_starts_no_epochs_without_end() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let ours = DeviceKey::generate(&c);
        a.set_recovery(&ours, &hash("ours"), T0 + HOUR);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 3);
        assert!(a.phrase().is_some(), "one device hasn't read its epoch");
        let key = json!(b64(&ours.public));
        let records = fields_at(T0 + DAY, &[("lost2", Kind::Device, DEVICE_PUBLIC_KEY, key)]);
        let mut lost = lost;
        route.read(&c, &mut lost, T0 + DAY);
        let change = change_from_lost(&c, lost.current_keys(), T0 + DAY, records);
        route.put("key", change);
        // Route::write fails the test when one check uploads without end.
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + DAY, 3);
        let epoch = epoch_of(&a);
        assert!(epoch <= 3 && !a.has_recovery() && !b.has_recovery());
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * DAY, 3);
        assert_eq!((epoch_of(&a), epoch_of(&b)), (epoch, epoch));
    }

    #[test]
    fn a_device_waits_for_its_key_whatever_key_it_first_saw_of_who_let_it_in() {
        // Let in by a version whose welcome doesn't say whose key is whose, it reads what the
        // stolen device wrote over a's record first, and over its own, which it says left.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let mut new = let_in(&c, &mut a, "new", T0 + HOUR);
        let (theirs, own) = (b64(&lost.device_key().public), b64(&a.device_key().public));
        new.device_keys = [("a".to_string(), theirs), ("lost".to_string(), own)].into();
        let left = fields_at(
            T0 + HOUR,
            &[("lost", Kind::Device, DEVICE_LEFT, json!(true))],
        );
        route.put("left", change_from_lost(&c, &group(&c), T0 + HOUR, left));
        b.remove("lost", T0 + HOUR);
        route.sync(&c, &mut b, T0 + HOUR);
        route.read(&c, &mut new, T0 + HOUR + MIN);
        assert!(new.keys.lacking().is_some());
        assert!(!new.is_left_out(T0 + HOUR + MIN));
    }

    #[test]
    fn a_device_back_after_a_year_goes_by_the_first_keys_it_reads() {
        use crate::sync::records::TOMBSTONE_MILLIS;
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b] = synced(&c, &mut route, ["a", "b"]);
        let mut new = let_in(&c, &mut b, "new", T0 + DAY);
        settle(&c, &mut route, &mut [&mut b, &mut new], T0 + DAY, 2);
        let later = T0 + TOMBSTONE_MILLIS + 2 * DAY;
        settle(&c, &mut route, &mut [&mut b, &mut new, &mut a], later, 2);
        assert!(a.replaced_after_away());
        // Only then does another device write a key of its own into the new one's record.
        let theirs = json!(b64(&DeviceKey::generate(&c).public));
        let at = later + HOUR;
        let records = fields_at(at, &[("new", Kind::Device, DEVICE_PUBLIC_KEY, theirs)]);
        route.put(
            "swapped",
            change_from_lost(&c, a.current_keys(), at, records),
        );
        route.read(&c, &mut a, at);
        let there = a.remaining_devices();
        let own = ("new".to_string(), new.device_key().public);
        assert!(there.contains(&own), "{there:?}");
    }

    #[test]
    fn an_edit_that_no_stamp_wins_isnt_sent() {
        // Over the last stamp there is: written again at every check, it would never end.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, _lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let last = Stamp::new(u64::MAX, u32::MAX, "lost");
        let mut records = RecordSet::new();
        let key = json!(b64(&DeviceKey::generate(&c).public));
        records.set("b", Kind::Device, DEVICE_PUBLIC_KEY, key, last.clone());
        let theirs = json!("Theirs");
        records.set("kept", Kind::Bookmark, "title", theirs, last.clone());
        records.delete("gone", Kind::Bookmark, last);
        route.put("last", change_from_lost(&c, &group(&c), T0 + HOUR, records));
        // Route::write fails the test when one check uploads without end.
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 2);
        assert!(!b.edit("kept", Kind::Bookmark, "title", json!("Ours"), T0 + DAY));
        assert!(!b.revive("gone", Kind::Bookmark, T0 + DAY));
        assert!(!b.delete("gone", Kind::Bookmark, T0 + DAY));
        assert!(!b.has_pending());
        assert_eq!(title(&b, "kept").as_deref(), Some("Theirs"));
    }

    /// The writer of the key file `e` uploads next, as `e` reads it.
    fn next_key_file_writer(c: &FakeCrypto, e: &mut Engine, now: u64) -> Option<Key> {
        let upload = e.next_upload(c, now)?;
        assert_eq!(upload.kind, UploadKind::Keys);
        keys::read_key_file(c, e.device_key(), None, &upload.bytes)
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
        a.set_recovery(&phrase, &hash("r"), T0 + MIN);
        // The shell keeps the phrase's key with the others until it isn't needed: a browser that
        // quits before the key file went up, or before it heard that it did, writes it all the
        // same.
        let restarted = |a: &Engine| {
            let mut again = Engine::load(&a.save(), a.device_key().clone(), a.all_keys()).unwrap();
            assert!(again.phrase().is_none(), "the saved state has it");
            again.keep_phrase(a.phrase().unwrap());
            again
        };
        let mut a = restarted(&a);
        assert_eq!(
            next_key_file_writer(&c, &mut a, T0 + MIN),
            Some(phrase.public)
        );
        route.write(&c, &mut a, T0 + MIN);
        let mut a = restarted(&a);
        route.sync(&c, &mut b, T0 + MIN);
        assert_eq!(b.current_keys(), a.current_keys());
        assert!(!a.rotation_due(T0) && !b.rotation_due(T0));
        // Until a copy of everything has been up under the epoch's key for a while.
        route.sync(&c, &mut a, T0 + 2 * MIN);
        assert_eq!(a.phrase().map(|p| p.public), Some(phrase.public));
        route.sync(&c, &mut a, T0 + MIN + MARKER_MIN_MILLIS);
        assert!(a.phrase().is_none());
    }

    #[test]
    fn a_device_that_leaves_a_lost_group_puts_no_key_files_back() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        a.remove("x", T0);
        let next = EpochKeys::generate(&c, 2);
        start_epoch(&mut a, next, 9);
        a.route_lost();
        assert!(a.keys.off_route().is_some());
        a.leave(T0 + MIN);
        let mut route = Route::default();
        for _ in 0..10 {
            route.sync(&c, &mut a, T0 + MIN);
        }
        let key_files = route.files.iter().filter(|(_, b)| keys::is_key_file(b));
        assert_eq!(key_files.count(), 0);
        // Another device of the group does.
        assert!(route.files.iter().any(|(_, b)| !keys::is_key_file(b)));
    }

    #[test]
    fn a_phrases_epoch_goes_to_the_devices_the_group_has_when_it_starts() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0);
        let mut b = registered(&c, "b", T0);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        let phrase = DeviceKey::generate(&c);
        a.remove("b", T0 + MIN);
        a.set_recovery(&phrase, &hash("r"), T0 + MIN);
        let upload = a.next_upload(&c, T0 + MIN).unwrap();
        let file = keys::read_key_file(&c, a.device_key(), None, &upload.bytes).unwrap();
        assert_eq!(file.writer, Some(phrase.public));
        assert!(!file.recipients.unwrap().contains(&b.device_key().public));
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
        a.keep_phrase(&phrase);
        assert!(a.phrase().is_none());
        // Replaced, or removed, before it went up.
        a.set_recovery(&phrase, &hash("r"), T0 + MIN);
        assert!(a.phrase().is_some());
        let other = DeviceKey::generate(&c);
        a.set_recovery(&other, &hash("r2"), T0 + MIN);
        a.keep_phrase(&phrase);
        assert!(a.phrase().is_none());
        a.set_recovery(&phrase, &hash("r"), T0 + MIN);
        a.remove_recovery(T0 + MIN);
        assert!(a.phrase().is_none());
        // By another device.
        a.set_recovery(&phrase, &hash("r"), T0 + MIN);
        route.sync(&c, &mut a, T0 + MIN);
        route.sync(&c, &mut b, T0 + MIN);
        b.set_recovery(&DeviceKey::generate(&c), &hash("r2"), T0 + 2 * MIN);
        route.sync(&c, &mut b, T0 + 2 * MIN);
        route.sync(&c, &mut a, T0 + 2 * MIN);
        assert!(a.phrase().is_none());
        // While a device reads only key files that name no writer, none does.
        a.set_recovery(&phrase, &hash("r"), T0 + HOUR);
        a.v3_at = None;
        a.edit("b", Kind::Device, DEVICE_READS, json!(2), T0 + HOUR);
        assert_eq!(next_key_file_writer(&c, &mut a, T0 + HOUR), None);
    }

    #[test]
    fn a_delete_or_a_return_here_wins_over_a_clock_running_ahead() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let kind = Kind::PinnedTab;
        let ahead = |counter| Stamp::new(T0 + 3 * DAYS, counter, "b");
        a.records.set(
            "p",
            kind.clone(),
            "title",
            json!("P"),
            Stamp::new(T0, 0, "b"),
        );
        // Deleted by a device whose clock runs ahead, made again here: back.
        a.records.delete("p", kind.clone(), ahead(0));
        assert!(a.revive("p", kind.clone(), T0 + MIN));
        assert!(!a.records().get("p").unwrap().is_deleted());
        // Made again by that device, deleted here: gone.
        a.records.delete("p", kind.clone(), ahead(5));
        a.records.revive("p", kind.clone(), ahead(9));
        assert!(!a.records().get("p").unwrap().is_deleted());
        assert!(a.delete("p", kind, T0 + 2 * MIN));
        assert!(a.records().get("p").unwrap().is_deleted());
    }

    #[test]
    fn a_phrase_made_or_removed_here_wins_over_one_from_a_clock_running_ahead() {
        let c = FakeCrypto::default();
        for replacing in [true, false] {
            let mut route = Route::default();
            let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
            settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
            let ahead = T0 + 3 * DAY;
            a.set_recovery(&DeviceKey::generate(&c), &hash("old"), ahead);
            route.sync(&c, &mut a, ahead);
            route.sync(&c, &mut b, T0 + HOUR);
            assert_eq!(b.recovery_token_hash(), Some(hash("old")));
            let old = if replacing {
                let new = DeviceKey::generate(&c);
                let old = b.set_recovery(&new, &hash("new"), T0 + 2 * HOUR);
                assert_eq!(b.recovery_token_hash(), Some(hash("new")));
                assert_eq!(b.recovery_public_key(), Some(b64(&new.public).as_str()));
                old
            } else {
                let old = b.remove_recovery(T0 + 2 * HOUR);
                assert!(!b.has_recovery());
                old
            };
            assert_eq!(old, Some(hash("old")));
            // One stamp for both fields, so another device's edit keeps both or neither.
            let record = b.records().get(RECOVERY_RECORD).unwrap();
            assert_eq!(
                record.fields[RECOVERY_PUBLIC_KEY].stamp,
                record.fields[RECOVERY_TOKEN_HASH].stamp
            );
        }
    }

    #[test]
    fn a_node_moved_here_from_another_scope_goes_up_whole() {
        let c = FakeCrypto::default();
        let (mut a, _, _) = with_profile(&c);
        a.edit("q", Kind::Profile, "name", json!("Home"), T0 + MIN);
        a.pending = RecordSet::new();
        let profile = json!("q");
        let scope = Scope {
            field: "profile",
            value: &profile,
        };
        assert!(a.mirror_local(
            "bm|q",
            &[bookmark("bk", "q")],
            &[Kind::Bookmark],
            Some(scope),
            Report::Changed,
            T0 + 2 * MIN,
        ));
        // Its title is as the records have it, and goes along: a device that dropped the
        // bookmark with its old profile gets all of it.
        let up = a.pending.get("bk").unwrap();
        assert_eq!(up.value("profile"), Some(&json!("q")));
        assert_eq!(up.value("title"), Some(&json!("bk")));
    }

    #[test]
    fn the_base_of_a_kind_kept_by_key_follows_its_items() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let item = |id: &str, value: i64| LocalNode {
            id: id.into(),
            kind: Kind::Setting,
            parent: None,
            fields: [("value".to_string(), json!(value))].into(),
        };
        let report = |a: &mut Engine, nodes: &[LocalNode], report, now| {
            a.mirror_local("s", nodes, &[Kind::Setting], None, report, now);
        };
        report(&mut a, &[item("x", 1), item("y", 1)], Report::Changed, T0);
        report(&mut a, &[item("z", 1)], Report::Items, T0 + MIN);
        report(&mut a, &[item("x", 2)], Report::Items, T0 + 2 * MIN);
        assert!(a.delete("y", Kind::Setting, T0 + 3 * MIN));
        // What the platform has now: what it lacks at its next start was removed there, and what
        // differs was changed there.
        let base: Vec<(&str, &Value)> = a
            .mirror_base("s")
            .unwrap()
            .iter()
            .map(|n| (n.id.as_str(), &n.fields["value"]))
            .collect();
        assert_eq!(base, [("z", &json!(1)), ("x", &json!(2))]);
    }

    #[test]
    fn items_of_a_deleted_profile_dont_go_up() {
        let c = FakeCrypto::default();
        let extension = LocalNode {
            id: "ext|p".into(),
            kind: Kind::Extension,
            parent: None,
            fields: [("profile".to_string(), json!("p"))].into(),
        };
        for away in [false, true] {
            let (mut a, _, _) = with_profile(&c);
            a.delete("p", Kind::Profile, T0 + MIN);
            a.away = away.then(RecordSet::new);
            for report in [Report::Items, Report::Changed] {
                assert!(!a.mirror_local(
                    "x|p",
                    std::slice::from_ref(&extension),
                    &[Kind::Extension],
                    None,
                    report,
                    T0 + 2 * MIN,
                ));
            }
            assert!(a.records().get("ext|p").is_none(), "away: {away}");
        }
    }

    #[test]
    fn a_profiles_confirmation_says_it_is_deleted_too() {
        let c = FakeCrypto::default();
        let (mut a, mut b, mut route) = with_profile(&c);
        a.delete("p", Kind::Profile, T0 + MIN);
        route.sync(&c, &mut a, T0 + MIN);
        route.sync(&c, &mut b, T0 + 2 * MIN);
        assert!(b.confirm_profile_gone("p", T0 + 2 * MIN));
        // A device that reads b's file alone gets a deleted profile, not one with no name.
        let mut alone = RecordSet::new();
        alone.merge(b.pending.get("p").unwrap());
        assert!(alone.get("p").unwrap().is_deleted());
    }

    #[test]
    fn a_renewed_profile_takes_its_folders_along_and_its_own_base() {
        let c = FakeCrypto::default();
        let (mut a, _, _) = with_profile(&c);
        a.edit("f", Kind::BookmarkFolder, "profile", json!("p"), T0 + MIN);
        a.edit("f", Kind::BookmarkFolder, "title", json!("Trips"), T0 + MIN);
        let profile = profiles::Profile {
            id: "p".into(),
            name: "Work".into(),
        };
        let nodes = profiles::to_nodes(&[profile]);
        let kinds = [Kind::Profile];
        a.mirror_local("profile", &nodes, &kinds, None, Report::Applied, T0 + MIN);
        a.delete("p", Kind::Profile, T0 + 2 * MIN);
        let new = a.renew_profile(&c, "p", T0 + 3 * MIN).unwrap();
        let folder = a.records().get("f").unwrap();
        assert_eq!(folder.text("profile"), Some(new.as_str()));
        assert_eq!(folder.text("title"), Some("Trips"));
        // Renamed here, not made and deleted: its base has it under the new id.
        assert_eq!(a.mirror_base("profile").unwrap()[0].id, new);
    }

    #[test]
    fn a_device_that_left_holds_back_neither_tab_records_nor_a_profiles_end() {
        let c = FakeCrypto::default();
        let (mut a, mut b, mut route) = with_profile(&c);
        // One from before tab records, which turned sync off.
        let mut old = registered(&c, "old", T0 + MIN);
        old.edit("old", Kind::Device, DEVICE_TABS, Value::Null, T0 + MIN);
        old.leave(T0 + MIN);
        let own = old.records.get("old").unwrap().clone();
        a.records.merge(&own);
        b.records.merge(&own);
        assert!(a.group_knows_tabs());
        a.delete("p", Kind::Profile, T0 + 2 * MIN);
        a.confirm_profile_gone("p", T0 + 2 * MIN);
        route.sync(&c, &mut a, T0 + 2 * MIN);
        route.sync(&c, &mut b, T0 + 3 * MIN);
        b.confirm_profile_gone("p", T0 + 3 * MIN);
        route.sync(&c, &mut b, T0 + 3 * MIN);
        assert_eq!(b.prune(T0 + 4 * MIN), 3);
        assert!(b.records().get("bk").is_none());
    }

    #[test]
    fn a_device_waiting_for_its_key_takes_nothing_from_a_removed_one() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut gone) = (
            registered(&c, "a", T0),
            registered(&c, "b", T0),
            registered(&c, "c", T0),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut gone], T0, 2);
        // a lets a device in while b removes c: b's key file leaves the new device out.
        let key = DeviceKey::generate(&c);
        a.admit(&c, &hello("new", &key), T0 + HOUR);
        let by = Some(a.device_key().public);
        let keys = a.give_keys(&key.public);
        let mut new = Engine::welcomed("new", key, keys, by).unwrap();
        b.remove("c", T0 + HOUR);
        let up = b.next_upload(&c, T0 + HOUR).unwrap();
        assert_eq!(up.kind, UploadKind::Keys);
        let at = route.put(&up.name, up.bytes);
        b.uploaded(at);
        // Right after it, c writes with the older key, which that key file replaced.
        route.put("planted", change_under(&c, &group(&c), "c", "planted", 99));
        let read = route.read(&c, &mut new, T0 + HOUR + MIN);
        assert!(!read.contains(&Received::Removed), "{read:?}");
        assert_eq!(epoch_of(&new), 1);
        assert!(new.records().get("planted").is_none());
        assert_eq!(new.files().get("planted"), Some(&Known::Refused));
    }

    #[test]
    fn a_device_whose_admitter_left_doesnt_wait_for_its_key_any_more() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, _, mut new, _) = welcomed_during_an_epoch(&c, &mut route);
        let entry = FileEntry {
            name: "late".into(),
            cursor: 99,
            size: 0,
        };
        new.records.merge(a.records.get("a").unwrap());
        for _ in 0..3 * READ_TRIES {
            assert!(new.read_again(&entry, &FileError::Epoch(2)));
        }
        a.leave(T0 + HOUR + 2 * MIN);
        new.records.merge(a.records.get("a").unwrap());
        let tries = (0..=READ_TRIES)
            .take_while(|_| new.read_again(&entry, &FileError::Epoch(2)))
            .count();
        assert!(tries < READ_TRIES as usize, "{tries}");
    }

    #[test]
    fn what_was_on_its_way_up_when_a_device_came_back_after_a_year_stays() {
        use crate::sync::records::TOMBSTONE_MILLIS;
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = device(&c, "a");
        a.edit("mine", Kind::Bookmark, "title", json!("x"), T0);
        route.sync(&c, &mut a, T0);
        // Made offline, and in an upload the store never answered.
        a.edit("new", Kind::Bookmark, "title", json!("n"), T0 + HOUR);
        assert!(a.next_upload(&c, T0 + HOUR).is_some());
        let back = T0 + HOUR + TOMBSTONE_MILLIS + 1;
        assert!(a.came_back(back));
        route.sync(&c, &mut a, back);
        assert_eq!(title(&a, "new").as_deref(), Some("n"));
        assert_eq!(title(&a, "mine").as_deref(), Some("x"));
        assert!(!a.has_pending());
    }

    #[test]
    fn an_edit_kept_while_a_device_reads_again_after_a_year_survives_a_restart() {
        use crate::sync::records::TOMBSTONE_MILLIS;
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = device(&c, "a");
        a.edit("mine", Kind::Bookmark, "title", json!("x"), T0);
        a.edit("mine", Kind::Bookmark, "url", json!("https://x/"), T0);
        route.sync(&c, &mut a, T0);
        let back = T0 + TOMBSTONE_MILLIS + 1;
        a.edit("mine", Kind::Bookmark, "title", json!("renamed"), back);
        // It reads the group's files, and the browser quits before the check goes on.
        route.read(&c, &mut a, back);
        let mut a = Engine::load(&a.save(), a.device_key().clone(), a.all_keys()).unwrap();
        route.sync(&c, &mut a, back + MIN);
        assert_eq!(title(&a, "mine").as_deref(), Some("renamed"));
        assert_eq!(
            a.records().get("mine").unwrap().text("url"),
            Some("https://x/")
        );
    }

    #[test]
    fn a_profile_deleted_while_the_store_cant_be_reached_stays_deleted() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0);
        a.edit("p", Kind::Profile, "name", json!("Work"), T0);
        a.edit("bk", Kind::Bookmark, "title", json!("Payroll"), T0);
        a.edit("bk", Kind::Bookmark, "profile", json!("p"), T0);
        route.sync(&c, &mut a, T0);
        // The group's only device deletes the profile offline. Its check ends at the first
        // request, and the shell then drops what sync no longer keeps, as after every check.
        a.delete("p", Kind::Profile, T0 + MIN);
        a.confirm_profile_gone("p", T0 + MIN);
        a.after_merge(T0 + 2 * MIN);
        // Online again, and then a second device joins.
        route.sync(&c, &mut a, T0 + HOUR);
        a.after_merge(T0 + HOUR);
        let mut b = registered(&c, "b", T0 + 2 * HOUR);
        route.sync(&c, &mut b, T0 + 2 * HOUR);
        let live: Vec<&str> = b
            .records()
            .live()
            .filter(|r| r.kind == Kind::Profile)
            .map(|r| r.id.as_str())
            .collect();
        assert!(live.is_empty(), "the deleted profile is back: {live:?}");
    }

    #[test]
    fn a_confirmation_that_hasnt_gone_up_yet_isnt_dropped_with_its_profile() {
        let c = FakeCrypto::default();
        let (mut a, mut b, mut route) = with_profile(&c);
        a.delete("p", Kind::Profile, T0 + MIN);
        a.confirm_profile_gone("p", T0 + MIN);
        route.sync(&c, &mut a, T0 + MIN);
        a.after_merge(T0 + MIN);
        route.sync(&c, &mut b, T0 + 2 * MIN);
        b.after_merge(T0 + 2 * MIN);
        // b deletes it too, the last to; its next check can't reach the store.
        assert!(b.confirm_profile_gone("p", T0 + 3 * MIN));
        b.after_merge(T0 + 3 * MIN);
        // The next can.
        route.sync(&c, &mut b, T0 + 4 * MIN);
        b.after_merge(T0 + 4 * MIN);
        route.sync(&c, &mut a, T0 + 5 * MIN);
        a.after_merge(T0 + 5 * MIN);
        for e in [&a, &b] {
            let left: Vec<&str> = ["p", "bk", "sp"]
                .into_iter()
                .filter(|id| e.records().get(id).is_some())
                .collect();
            assert!(left.is_empty(), "{} keeps {left:?}", e.device());
        }
    }

    #[test]
    fn a_wrong_clock_is_told_by_when_its_marker_was_first_read() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        // a's clock runs three days ahead when it writes its read marker.
        route.sync(&c, &mut a, T0 + 3 * DAY);
        route.sync(&c, &mut b, T0);
        let wrong = |now| {
            let devices = b.devices(now);
            devices.iter().find(|d| d.id == "a").unwrap().wrong_clock
        };
        assert!(wrong(T0));
        // Once that time has passed, its clock is no less wrong.
        assert!(wrong(T0 + 4 * DAY));
    }

    #[test]
    fn a_route_that_lost_its_files_needs_the_waiting_devices_key_again() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, _, _, _) = welcomed_during_an_epoch(&c, &mut route);
        route.sync(&c, &mut a, T0 + HOUR + 2 * MIN);
        assert_eq!(a.keys.current().given.len(), 1);
        a.route_lost();
        assert!(a.keys.off_route().is_some(), "its key file is gone too");
    }

    /// `by` lets a device in, whose first check is still to come.
    fn let_in(c: &FakeCrypto, by: &mut Engine, name: &str, now: u64) -> Engine {
        let key = DeviceKey::generate(c);
        by.admit(c, &hello(name, &key), now);
        let given = by.give_keys(&key.public);
        let admitter = Some(by.device_key().public);
        let mut new = Engine::welcomed(name, key, given, admitter).unwrap();
        new.take_known_devices(&by.known_devices(8, now));
        new.register("Phone", "android", &hash(name), now);
        new
    }

    /// The device's next key file, uploaded with nothing after it yet.
    fn upload_epoch(c: &FakeCrypto, route: &mut Route, e: &mut Engine, now: u64) {
        let up = e.next_upload(c, now).unwrap();
        assert_eq!(up.kind, UploadKind::Keys);
        let cursor = route.put(&up.name, up.bytes);
        e.uploaded(cursor);
    }

    #[test]
    fn a_device_let_in_later_refuses_what_a_removed_one_wrote() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, lost) = removed_from_three(&c, &mut route);
        // Under the key the removed device had: a record, and a recovery phrase of its own.
        let one = group(&c);
        route.put("planted", change_under(&c, &one, "lost", "planted", 99));
        let back = DeviceKey::generate(&c);
        route.put("phrase", phrase_change(&c, &back, T0 + 2 * HOUR));
        route.sync(&c, &mut a, T0 + 3 * HOUR);
        let mut new = let_in(&c, &mut a, "new", T0 + 3 * HOUR);
        // The new device reads first, before anyone deleted those files.
        route.sync(&c, &mut new, T0 + 3 * HOUR + MIN);
        for name in ["planted", "phrase"] {
            assert_eq!(new.files().get(name), Some(&Known::Refused), "{name}");
        }
        let all = &mut [&mut a, &mut b, &mut new];
        settle(&c, &mut route, all, T0 + 4 * HOUR, 4);
        for e in [&a, &b, &new] {
            assert!(e.records().get("planted").is_none() && !e.has_recovery());
            assert_eq!(e.current_keys(), a.current_keys());
        }
        assert!(keys_for(&c, &route, &back).is_empty());
        assert!(keys_for(&c, &route, lost.device_key()).is_empty());
    }

    // The same key as before, in the epoch after: it was in epoch 2, and epoch 3 left it out.
    #[test]
    fn a_removed_device_cannot_bring_back_the_epoch_it_was_in() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, lost) = removed_from_three(&c, &mut route);
        let mut out = let_in(&c, &mut a, "out", T0 + HOUR + MIN);
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut out],
            T0 + 2 * HOUR,
            2,
        );
        assert_eq!(epoch_of(&out), 2);
        a.remove("out", T0 + DAY);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + DAY, 2);
        assert_eq!((epoch_of(&a), epoch_of(&b)), (3, 3));
        // A second key file of epoch 2, authentic, to the devices that remain.
        let theirs = EpochKeys::generate(&c, 2);
        let to = [a.device_key(), b.device_key(), out.device_key()].map(|k| k.public);
        let again = keys::key_file_v4(&c, &group(&c), &theirs, out.device_key(), &to, out.cursor());
        route.put("again", again);
        route.put("planted", change_under(&c, &theirs, "out", "planted", 99));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + DAY + HOUR, 2);
        for e in [&a, &b] {
            assert_eq!(e.files().get("again"), Some(&Known::Unreadable));
            assert!(e.records().get("planted").is_none());
            assert_eq!(epoch_of(e), 3);
        }
        assert!(keys_for(&c, &route, lost.device_key()).is_empty());
    }

    // a and b each remove another device at the same moment, b two of them one after the other.
    #[test]
    fn epochs_started_at_once_bring_everyone_to_one_key_and_lose_no_edit() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut x, mut y, mut z] =
            ["a", "b", "x", "y", "z"].map(|name| registered(&c, name, T0));
        let all = &mut [&mut a, &mut b, &mut x, &mut y, &mut z];
        settle(&c, &mut route, all, T0, 2);
        let now = T0 + DAY;
        a.remove("x", now);
        b.remove("y", now);
        a.edit("from-a", Kind::Setting, "value", json!(1), now);
        b.edit("from-b", Kind::Setting, "value", json!(1), now);
        // Both have read the same route; a's files land first.
        route.write(&c, &mut a, now + 1);
        upload_epoch(&c, &mut route, &mut b, now + 2);
        b.remove("x", now + 3);
        route.write(&c, &mut b, now + 4);
        for i in 0..4 {
            let at = now + HOUR + i * 11 * MIN;
            settle(&c, &mut route, &mut [&mut a, &mut b], at, 1);
        }
        assert_eq!(a.current_keys(), b.current_keys());
        // A day of use, over which files are tidied away, before z is opened again.
        for i in 0..24 {
            let at = now + DAY + i * HOUR;
            a.edit(&format!("a{i}"), Kind::Setting, "value", json!(i), at);
            b.edit(&format!("b{i}"), Kind::Setting, "value", json!(i), at);
            settle(&c, &mut route, &mut [&mut a, &mut b], at, 1);
        }
        settle(&c, &mut route, &mut [&mut a, &mut z], now + 3 * DAY, 1);
        assert_eq!(z.current_keys(), a.current_keys());
        for e in [&a, &b, &z] {
            let has = |id: &str| e.records().get(id).is_some();
            assert!(has("from-a") && has("from-b"), "{}", e.device());
            let all = (0..24).all(|i| has(&format!("a{i}")) && has(&format!("b{i}")));
            assert!(all, "{}", e.device());
        }
        for gone in [&x, &y] {
            let opens = keys_for(&c, &route, gone.device_key());
            assert!(!opens.contains(a.current_keys()), "{}", gone.device());
        }
    }

    #[test]
    fn a_device_waiting_for_an_epochs_key_starts_none_itself() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut x] = ["a", "b", "x"].map(|name| registered(&c, name, T0));
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut x], T0, 2);
        let now = T0 + DAY;
        x.leave(now);
        route.sync(&c, &mut x, now);
        // b starts the epoch without x as a lets a phone in.
        route.read(&c, &mut b, now + MIN);
        let mut new = let_in(&c, &mut a, "new", now + MIN);
        upload_epoch(&c, &mut route, &mut b, now + MIN);
        // The phone reads that x left, and a key file not sealed to it.
        assert!(!route
            .sync(&c, &mut new, now + 2 * MIN)
            .contains(&UploadKind::Keys));
        assert!(!new.is_left_out(now + 2 * MIN));
        let all = &mut [&mut a, &mut b, &mut new];
        settle(&c, &mut route, all, now + 3 * MIN, 3);
        for e in [&a, &new] {
            assert_eq!(e.current_keys(), b.current_keys(), "{}", e.device());
        }
        assert_eq!(epoch_of(&b), 2);
    }

    // Until `tokens/keep`, a removed device can still upload: files nobody can open.
    #[test]
    fn a_removed_device_cannot_put_its_removal_off() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut lost] = ["a", "b", "lost"].map(|name| registered(&c, name, T0));
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut lost], T0, 2);
        let wrong = EpochKeys::generate(&c, 1);
        a.remove("lost", T0 + DAY);
        // It goes on until the epoch leaves it out and its tokens go off the store.
        let mut kept = None;
        for i in 0..10 {
            let junk = change_under(&c, &wrong, "lost", "junk", 50 + i);
            route.put(&format!("junk{i}"), junk);
            let at = T0 + DAY + i * 10 * MIN;
            settle(&c, &mut route, &mut [&mut b, &mut a], at, 1);
            kept = a.tokens_to_keep(at).filter(|_| epoch_of(&a) > 1);
            if kept.is_some() {
                break;
            }
        }
        let keep = kept.unwrap();
        assert!(!keep.contains(&hash("lost")));
        assert!(!keys_for(&c, &route, lost.device_key()).contains(a.current_keys()));
    }

    #[test]
    fn a_device_let_in_lets_another_in_and_removes_one() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, _lost) = removed_from_three(&c, &mut route);
        let mut phone = let_in(&c, &mut a, "phone", T0 + DAY);
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut phone],
            T0 + DAY,
            2,
        );
        let mut tablet = let_in(&c, &mut phone, "tablet", T0 + 2 * DAY);
        phone.remove("b", T0 + 2 * DAY);
        route.sync(&c, &mut phone, T0 + 2 * DAY);
        assert_eq!(key_version_on(&route, 3), Some(keys::KEY_FILE_V4));
        let all = &mut [&mut tablet, &mut a, &mut phone];
        settle(&c, &mut route, all, T0 + 2 * DAY + MIN, 3);
        for e in [&a, &tablet] {
            assert_eq!(e.current_keys(), phone.current_keys(), "{}", e.device());
            assert_eq!(epoch_of(e), 3);
        }
        assert!(route
            .read(&c, &mut b, T0 + 3 * DAY)
            .contains(&Received::Removed));
    }

    #[test]
    fn what_a_waiting_device_wrote_under_the_old_key_goes_up_again() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, mut new, _) = welcomed_during_an_epoch(&c, &mut route);
        let now = T0 + HOUR + 2 * MIN;
        new.edit("mine", Kind::Setting, "value", json!(1), now);
        route.write(&c, &mut new, now);
        let all = &mut [&mut a, &mut b, &mut new];
        settle(&c, &mut route, all, now + MIN, 4);
        assert_eq!(epoch_of(&new), 2);
        for e in [&a, &b] {
            assert!(e.records().get("mine").is_some(), "{}", e.device());
        }
    }

    // Its first upload landed and the answer was lost, so it reads its own file.
    #[test]
    fn its_own_file_doesnt_tell_a_device_that_the_group_knows_it() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b] = ["a", "b"].map(|name| registered(&c, name, T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        let mut new = let_in(&c, &mut a, "new", T0 + HOUR);
        route.read(&c, &mut new, T0 + HOUR);
        let up = new.next_upload(&c, T0 + HOUR).unwrap();
        route.put(&up.name, up.bytes);
        new.upload_failed();
        route.read(&c, &mut new, T0 + HOUR + 1);
        assert_eq!(new.known(), None);
        route.sync(&c, &mut a, T0 + HOUR + 2);
        route.read(&c, &mut new, T0 + HOUR + 3);
        assert!(new.known().is_some());
    }

    // It keeps its own records until it has read the group's, tab records among them.
    #[test]
    fn pinned_tabs_reported_while_a_device_back_after_a_year_reads_arent_doubled() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b] = ["a", "b"].map(|name| registered(&c, name, T0));
        let pinned = [ptab("", "https://a/"), ptab("", "https://b/")];
        let (pinned, _) = report_in((&mut a, "s"), &c, &pinned, &[], T0);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        let later = T0 + crate::sync::records::TOMBSTONE_MILLIS + DAY;
        settle(&c, &mut route, &mut [&mut b], later - HOUR, 1);
        assert!(a.came_back(later));
        assert!(a.group_knows_tabs());
        // Its saved session lost the ids.
        let unnamed = [ptab("", "https://a/"), ptab("", "https://b/")];
        report_in((&mut a, "s"), &c, &unnamed, &[], later);
        settle(&c, &mut route, &mut [&mut a, &mut b], later, 2);
        let ids: Vec<String> = pinned.iter().map(|t| t.id.clone()).collect();
        for e in [&a, &b] {
            assert_eq!(tab_ids(e, "s"), (ids.clone(), vec![]), "{}", e.device());
        }
    }

    #[test]
    fn the_tab_bases_of_a_space_that_is_gone_go_with_it() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let space = |id: &str| LocalNode {
            id: id.into(),
            kind: Kind::Space,
            parent: None,
            fields: [("name".to_string(), json!(id))].into(),
        };
        let kinds = [Kind::Space];
        let both = [space("s1"), space("s2")];
        a.mirror_local("spaces", &both, &kinds, None, Report::Changed, T0);
        let of = |id: &str| format!("tab,tab_group|space,pinned|[\"{id}\",true]");
        for id in ["s1", "s2"] {
            a.mirrors.insert(of(id), Arc::default());
        }
        a.mirror_local("spaces", &both, &kinds, None, Report::Changed, T0 + 1);
        assert!(a.has_mirror_base(&of("s1")) && a.has_mirror_base(&of("s2")));
        a.mirror_local("spaces", &both[1..], &kinds, None, Report::Changed, T0 + 2);
        assert!(!a.has_mirror_base(&of("s1")));
        assert!(a.has_mirror_base(&of("s2")));
    }

    /// Device `a` back after over a year: `gone` was deleted meanwhile and is forgotten, `kept`
    /// is still there; its platform's tree hasn't taken the group's copy yet.
    fn back_after_a_year(c: &FakeCrypto) -> (Engine, u64) {
        use crate::sync::records::TOMBSTONE_MILLIS;
        let mut route = Route::default();
        let (mut a, mut b) = (registered(c, "a", T0), registered(c, "b", T0));
        let nodes = [bookmark("gone", "p"), bookmark("kept", "p")];
        let kinds = [Kind::Bookmark];
        a.mirror_local("bm|p", &nodes, &kinds, None, Report::Changed, T0);
        a.edit("set", Kind::Setting, "value", json!(1), T0);
        settle(c, &mut route, &mut [&mut a, &mut b], T0, 2);
        b.delete("gone", Kind::Bookmark, T0 + HOUR);
        b.delete("set", Kind::Setting, T0 + HOUR);
        route.sync(c, &mut b, T0 + HOUR);
        let later = T0 + HOUR + TOMBSTONE_MILLIS + 1;
        b.prune(later);
        b.snapshot_first = true;
        route.sync(c, &mut b, later);
        route.sync(c, &mut b, later + 2 * HOUR);
        // Made while away.
        a.edit("new", Kind::Bookmark, "title", json!("new"), later);
        route.sync(c, &mut a, later + 3 * HOUR);
        assert!(a.replaced_after_away() && a.records().get("gone").is_none());
        assert!(a.records().get("new").is_some() && a.before_away.get("new").is_none());
        (a, later + 3 * HOUR)
    }

    #[test]
    fn what_a_device_had_before_a_year_away_never_goes_up_again() {
        let c = FakeCrypto::default();
        let (mut a, now) = back_after_a_year(&c);
        let kinds = [Kind::Bookmark];
        let report = |a: &mut Engine, ids: &[&str], report, now| {
            let nodes: Vec<_> = ids.iter().map(|id| bookmark(id, "p")).collect();
            let profile = json!("p");
            let scope = Scope {
                field: "profile",
                value: &profile,
            };
            a.mirror_local("bm|p", &nodes, &kinds, Some(scope), report, now)
        };
        // Its old tree, with one made meanwhile: only that one goes up.
        report(&mut a, &["gone", "kept", "made"], Report::Changed, now + 1);
        assert!(a.records().get("gone").is_none());
        assert!(a.records().get("made").is_some());
        // The platform couldn't remove it: it still doesn't.
        report(&mut a, &["gone", "kept", "made"], Report::Applied, now + 2);
        report(&mut a, &["gone", "kept", "made"], Report::Changed, now + 3);
        assert!(a.records().get("gone").is_none());
        assert!(!a.records().get("kept").unwrap().is_deleted());
        // Of another kind, what was before is still told apart.
        assert!(a.before_away.get("set").is_some());
        // Gone from the platform's tree too: one with its id later is one the user brought back.
        assert!(report(&mut a, &["kept", "made"], Report::Applied, now + 4));
        assert!(a.before_away.get("gone").is_none());
        assert!(a.before_away.get("kept").is_none());
        assert!(a.before_away.get("set").is_some());
        report(&mut a, &["gone", "kept", "made"], Report::Changed, now + 5);
        assert!(a.records().get("gone").is_some());
    }

    #[test]
    fn a_profile_of_ones_own_comes_through_a_year_away_whole() {
        use crate::sync::records::TOMBSTONE_MILLIS;
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        let later = T0 + TOMBSTONE_MILLIS + DAY;
        route.sync(&c, &mut b, later);
        // Made while away.
        a.edit("mine", Kind::Profile, "name", json!("Mine"), later);
        a.edit("sp", Kind::Space, "profile", json!("mine"), later);
        route.sync(&c, &mut a, later + 1);
        assert!(a.replaced_after_away());
        for id in ["mine", "sp"] {
            assert!(a.records().get(id).is_some(), "{id}");
            assert!(a.before_away.get(id).is_none(), "{id}");
        }
        route.sync(&c, &mut b, later + 2);
        assert!(b.records().get("sp").is_some());
    }

    #[test]
    fn a_confirmation_carries_only_the_other_confirmations() {
        let c = FakeCrypto::default();
        let (mut a, mut b, mut route) = with_profile(&c);
        a.delete("p", Kind::Profile, T0 + MIN);
        a.confirm_profile_gone("p", T0 + MIN);
        route.sync(&c, &mut a, T0 + MIN);
        route.sync(&c, &mut b, T0 + 2 * MIN);
        assert!(b.confirm_profile_gone("p", T0 + 2 * MIN));
        let fields: Vec<&String> = b.pending.get("p").unwrap().fields.keys().collect();
        assert_eq!(fields, ["done:a", "done:b"]);
    }

    #[test]
    fn an_edit_that_names_a_dropped_profile_doesnt_go_up() {
        let c = FakeCrypto::default();
        let (mut a, mut b, mut route) = with_profile(&c);
        a.delete("p", Kind::Profile, T0 + MIN);
        for (e, at) in [(&mut a, T0 + MIN), (&mut b, T0 + 2 * MIN)] {
            route.sync(&c, e, at);
            e.confirm_profile_gone("p", at);
            route.sync(&c, e, at);
        }
        route.read(&c, &mut a, T0 + 3 * MIN);
        a.edit("bk", Kind::Bookmark, "title", json!("late"), T0 + 3 * MIN);
        assert!(a.prune(T0 + 3 * MIN) > 0);
        assert!(a.pending.get("bk").is_none());
    }

    #[test]
    fn a_profile_not_confirmed_yet_keeps_its_id_and_a_confirmed_one_is_renewed() {
        let c = FakeCrypto::default();
        let local = [crate::sync::profiles::Profile {
            id: "p".into(),
            name: "Work".into(),
        }];
        let new = crate::sync::ids::derived(&c, "p");
        let (mut a, _, _) = with_profile(&c);
        let had = Arc::new(profiles::to_nodes(&local));
        a.mirrors.insert("profile||".into(), had);
        a.delete("p", Kind::Profile, T0 + MIN);
        // Another device kept it under the new id: here it is still to be deleted.
        a.edit(&new, Kind::Profile, "name", json!("Work"), T0 + MIN);
        let same = vec!["p".to_string()];
        assert_eq!(a.meet_profiles(&c, &local, T0 + 2 * MIN), (same, false));
        // Confirmed, and yet the profile is here: it is kept under a new id.
        let (mut a, _, _) = with_profile(&c);
        let had = Arc::new(profiles::to_nodes(&local));
        a.mirrors.insert("profile||".into(), had);
        a.delete("p", Kind::Profile, T0 + MIN);
        a.confirm_profile_gone("p", T0 + MIN);
        assert_eq!(a.meet_profiles(&c, &local, T0 + 2 * MIN), (vec![new], true));
    }

    #[test]
    fn the_token_hashes_of_a_group_are_whole_different_and_no_more_than_asked() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        for (id, value) in [("b", hash("b")), ("c", hash("b")), ("d", "short".into())] {
            a.edit(id, Kind::Device, DEVICE_TOKEN_HASH, json!(value), T0);
        }
        a.note_devices();
        assert_eq!(a.group_token_hashes(10, T0), [hash("a"), hash("b")]);
        assert_eq!(a.group_token_hashes(1, T0), [hash("a")]);
    }

    #[test]
    fn no_tokens_are_taken_off_while_a_file_waits_to_be_read_again() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, _lost) = removed_from_three(&c, &mut route);
        b.edit("x", Kind::Setting, "value", json!(1), T0 + 2 * HOUR);
        route.sync(&c, &mut b, T0 + 2 * HOUR);
        let damaged = newest(&route);
        flip(&mut route, &damaged);
        route.read(&c, &mut a, T0 + 3 * HOUR);
        assert_eq!(a.tokens_to_keep(T0 + 3 * HOUR), None);
        flip(&mut route, &damaged);
        route.read(&c, &mut a, T0 + 4 * HOUR);
        assert!(a.tokens_to_keep(T0 + 4 * HOUR).is_some());
    }

    #[test]
    fn a_device_that_left_starts_no_epoch() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, _lost) = removed_from_three(&c, &mut route);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR, 2);
        a.leave(T0 + DAY);
        let kinds = route.sync(&c, &mut a, T0 + DAY);
        assert!(!kinds.contains(&UploadKind::Keys));
        // The other one does.
        let kinds = route.sync(&c, &mut b, T0 + DAY + HOUR);
        assert!(kinds.contains(&UploadKind::Keys));
    }

    #[test]
    fn only_the_newest_read_marker_of_a_device_is_kept_track_of() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        let mut markers = 0;
        for i in 0..6 {
            let at = T0 + i * 2 * DAY;
            b.edit("x", Kind::Setting, "value", json!(i), at);
            markers += usize::from(route.sync(&c, &mut b, at).contains(&UploadKind::Marker));
            a.edit("y", Kind::Setting, "value", json!(i), at);
            // Before a tidies the route.
            route.read(&c, &mut a, at + MIN);
        }
        assert!(markers > 1, "{markers}");
        let of_b = |k: &&Known| matches!(k, Known::Marker { device, .. } if device == "b");
        assert_eq!(a.files().values().filter(of_b).count(), 1);
    }

    // Which key file version the group is at outlives the devices' records of what they read.
    #[test]
    fn once_a_key_file_named_its_writer_one_that_doesnt_is_refused() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, lost) = removed_from_three(&c, &mut route);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR, 2);
        for e in [&a, &b] {
            assert!(e.v3_at.is_some(), "written or read");
        }
        // Even if a device's record says that it reads no later version.
        a.edit("old", Kind::Device, "name", json!("Old"), T0 + 3 * HOUR);
        assert!(a.writes_v3());
        let two = a.current_keys().clone();
        let to = [a.device_key().public, b.device_key().public];
        let theirs = EpochKeys::generate(&c, 3);
        route.put("legacy", keys::legacy_key_file(&c, &two, &theirs, &to));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 4 * HOUR, 2);
        for e in [&a, &b] {
            assert_eq!(e.files().get("legacy"), Some(&Known::Unreadable));
            assert_ne!(e.current_keys(), &theirs);
        }
        // On a route made again too, where cursors begin anew.
        a.route_lost();
        assert_eq!(a.v3_at, Some(0));
        let _ = lost;
    }

    // It waits for longer than a file that doesn't open is tried, then reads all it passed by.
    #[test]
    fn a_device_reads_what_it_passed_by_once_its_key_comes_however_late() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        let mut lost = registered(&c, "lost", T0);
        let mut other = registered(&c, "other", T0);
        let all = &mut [&mut a, &mut b, &mut lost, &mut other];
        settle(&c, &mut route, all, T0, 2);
        // b removes a device at the moment a lets one in, and then another.
        let mut new = let_in(&c, &mut a, "new", T0 + HOUR);
        b.remove("lost", T0 + HOUR);
        route.sync(&c, &mut b, T0 + HOUR);
        b.remove("other", T0 + HOUR);
        route.sync(&c, &mut b, T0 + HOUR);
        assert_eq!(epoch_of(&b), 3);
        b.edit("x", Kind::Setting, "value", json!(1), T0 + HOUR + 1);
        route.sync(&c, &mut b, T0 + HOUR + 1);
        for i in 0..2 * u64::from(READ_TRIES) {
            route.sync(&c, &mut new, T0 + HOUR + (i + 1) * MIN);
            assert!(new.records().get("x").is_none());
            assert!(!new.is_left_out(T0 + HOUR + (i + 1) * MIN));
        }
        // Each epoch's key in turn, then what it passed by.
        settle(&c, &mut route, &mut [&mut a, &mut new], T0 + 2 * HOUR, 4);
        assert_eq!(new.current_keys(), b.current_keys());
        assert!(new.records().get("x").is_some());
        assert_eq!(new.waiting_since, None);
        // The device that gave it the key counts it in the epoch.
        let record = a.records().get(&epoch_record_id(3)).unwrap();
        assert_eq!(record.value(&member_field("new")), Some(&json!(true)));
    }

    #[test]
    fn a_file_given_up_on_is_read_once_a_key_file_brings_its_key() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        let two = EpochKeys::generate(&c, 2);
        route.put("early", change_under(&c, &two, "b", "early", 99));
        settle(&c, &mut route, &mut [&mut a], T0 + HOUR, 5);
        assert_eq!(a.files().get("early"), Some(&Known::Unreadable));
        let to = [a.device_key().public, b.device_key().public];
        let file = keys::key_file_v4(&c, &group(&c), &two, b.device_key(), &to, b.cursor());
        route.put("keys", file);
        for i in 0..2 {
            route.sync(&c, &mut a, T0 + 3 * HOUR + i);
        }
        assert_eq!(a.current_keys(), &two);
        assert!(a.records().get("early").is_some());
    }

    #[test]
    fn key_files_of_version_2_follow_each_other() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0);
        route.sync(&c, &mut a, T0);
        let to = [a.device_key().public];
        let (two, three) = (EpochKeys::generate(&c, 2), EpochKeys::generate(&c, 3));
        route.put("two", keys::legacy_key_file(&c, &group(&c), &two, &to));
        route.put("three", keys::legacy_key_file(&c, &two, &three, &to));
        route.read(&c, &mut a, T0 + MIN);
        assert_eq!(a.current_keys(), &three);
        assert_eq!(a.v3_at, None);
    }

    // The epoch's key went to a device whose record hasn't come yet, or the epoch's own hasn't: a
    // device may just have been removed.
    #[test]
    fn no_tokens_are_taken_off_before_every_device_of_the_epoch_is_known() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b, _lost) = removed_from_three(&c, &mut route);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR, 2);
        let stranger = DeviceKey::generate(&c);
        let to = [a.device_key(), b.device_key(), &stranger].map(|k| k.public);
        // The last may be a recovery phrase's.
        let to = [to[2], to[0], to[1]];
        let two = a.current_keys().clone();
        let three = EpochKeys::generate(&c, 3);
        route.put(
            "three",
            keys::key_file_v4(&c, &two, &three, b.device_key(), &to, b.cursor()),
        );
        route.read(&c, &mut a, T0 + 3 * HOUR);
        assert_eq!(a.current_keys(), &three);
        assert_eq!(a.tokens_to_keep(T0 + 3 * HOUR), None);
        let key = json!(b64(&stranger.public));
        a.edit("s", Kind::Device, DEVICE_PUBLIC_KEY, key, T0 + 3 * HOUR);
        a.note_devices();
        assert_eq!(a.tokens_to_keep(T0 + 3 * HOUR), None);
        // Whom a device let in doesn't tell of it, nor does another key's.
        a.count_member("b", T0 + 3 * HOUR);
        let id = epoch_record_id(3);
        for (key, told) in [(&two, false), (&three, true)] {
            a.edit(
                &id,
                Kind::Epoch,
                &began_field(&key.id),
                json!(true),
                T0 + 3 * HOUR,
            );
            assert_eq!(a.tokens_to_keep(T0 + 3 * HOUR).is_some(), told);
        }
    }

    // Read once whole, the key file refuses what a removed device wrote after it.
    #[test]
    fn nothing_after_a_key_file_that_came_damaged_counts_before_it_does() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (_a, mut b, _lost) = removed_from_three(&c, &mut route);
        let planted = change_under(&c, &group(&c), "lost", "planted", 99);
        route.put("planted", planted);
        let mut files = route.files.iter();
        let key_file = files.find(|(_, bytes)| keys::is_key_file(bytes));
        let key_file = key_file.unwrap().0.name.clone();
        flip(&mut route, &key_file);
        route.read(&c, &mut b, T0 + 2 * HOUR);
        assert!(b.records().get("planted").is_none());
        flip(&mut route, &key_file);
        route.read(&c, &mut b, T0 + 3 * HOUR);
        assert_eq!(epoch_of(&b), 2);
        assert!(b.records().get("planted").is_none());
        assert_eq!(b.files().get("planted"), Some(&Known::Refused));
    }

    #[test]
    fn a_deleted_profile_goes_with_a_snapshot_only_of_one_who_knew_it_was_confirmed() {
        let c = FakeCrypto::default();
        let none = RecordSet::new();
        let (mut a, mut b, mut route) = with_profile(&c);
        a.delete("p", Kind::Profile, T0 + MIN);
        route.sync(&c, &mut a, T0 + MIN);
        route.sync(&c, &mut b, T0 + 2 * MIN);
        let covers = |b: &Engine, seq: u64| -> Seqs { [(b.device().to_string(), seq)].into() };
        let all = covers(&b, u64::MAX);
        assert!(!b.drop_with_snapshot(&none, &all), "not confirmed");
        b.confirm_profile_gone("p", T0 + 2 * MIN);
        assert!(!b.drop_with_snapshot(&none, &all), "still to go up");
        route.sync(&c, &mut b, T0 + 3 * MIN);
        let before = covers(&b, b.seq - 1);
        assert!(!b.drop_with_snapshot(&none, &before), "not merged there");
        let has_it = b.records.clone();
        assert!(!b.drop_with_snapshot(&has_it, &all), "still in it");
        assert!(b.drop_with_snapshot(&none, &all));
        assert!(b.records().get("p").is_none() && b.records().get("bk").is_none());
    }

    #[test]
    fn a_lost_routes_cursors_mean_nothing_on_the_new_one() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, mut b) = (registered(&c, "a", T0), registered(&c, "b", T0));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0, 2);
        let mut new = let_in(&c, &mut a, "new", T0 + HOUR);
        settle(&c, &mut route, &mut [&mut a, &mut new], T0 + HOUR, 2);
        assert!(new.known().is_some_and(|at| at > 0));
        new.sweep_after = Some(T0 + 2 * HOUR);
        new.route_lost();
        assert_eq!(new.known(), Some(0));
        assert!(new.known_under.is_empty() && new.sweep_after.is_none());
    }

    /// The stolen device starts the next epoch itself, between the last read of the one that
    /// removes it and its key file: sealed to a phrase of its own, and leaving out one of those
    /// that the other goes to.
    #[test]
    fn a_key_file_that_lands_just_before_a_removals_keeps_no_phrase() {
        let mut opened = Vec::new();
        for leaves_out in ["b", "ghost"] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, mut lost] = synced(&c, &mut route, ["a", "b", "lost"]);
            let ghost = DeviceKey::generate(&c);
            if leaves_out == "ghost" {
                let key = json!(b64(&ghost.public));
                lost.edit("ghost", Kind::Device, DEVICE_PUBLIC_KEY, key, T0 + MIN);
                let all = &mut [&mut lost, &mut a, &mut b];
                settle(&c, &mut route, all, T0 + MIN, 2);
            }
            let theirs = DeviceKey::generate(&c);
            let made_up = DeviceKey::generate(&c);
            let now = T0 + 2 * HOUR;
            route.read(&c, &mut a, now);
            a.remove("lost", now);
            // Lands after a's read, before a's key file.
            let mut to = vec![a.device_key().public, made_up.public, theirs.public];
            if leaves_out == "ghost" {
                to.insert(1, b.device_key().public);
            }
            let id = epoch_record_id(2);
            let members = [member_field("a")];
            let mut fields = epoch_fields(&id, &members, Some(&theirs));
            fields.extend(phrase_fields(&theirs));
            let by = (&group(&c), &made_up);
            epoch_from_lost(&c, &mut route, by, &to, now + 5 * MIN, &fields);
            route.write(&c, &mut a, now);
            for minute in [2, 4, 14, 16, 30] {
                route.sync(&c, &mut a, now + minute * MIN);
                if leaves_out == "ghost" {
                    route.sync(&c, &mut b, now + minute * MIN);
                }
            }
            let kept = a.tokens_to_keep(now + DAY).unwrap_or_default();
            assert!(!kept.contains(&hash("theirs")), "{leaves_out}");
            if opens_current(&c, &route, &theirs, &a) {
                opened.push(leaves_out);
            }
        }
        assert!(opened.is_empty(), "{opened:?}");
    }

    /// The remover stops right after its key file, and another device lets a new one in.
    #[test]
    fn letting_a_device_in_doesnt_tell_of_the_epoch() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b] = synced(&c, &mut route, ["a", "b"]);
        let mut lost = let_in(&c, &mut b, "lost", T0 + HOUR);
        let all = &mut [&mut b, &mut lost, &mut a];
        settle(&c, &mut route, all, T0 + HOUR, 3);
        let now = T0 + DAY;
        route.read(&c, &mut a, now);
        a.remove("lost", now);
        upload_epoch(&c, &mut route, &mut a, now);
        route.sync(&c, &mut b, now + MIN);
        assert_eq!(epoch_of(&b), 2);
        assert!(!keys_for(&c, &route, lost.device_key()).contains(b.current_keys()));
        // The new phone, let in on b.
        let mut new = let_in(&c, &mut b, "new", now + 2 * MIN);
        route.sync(&c, &mut b, now + 2 * MIN);
        route.sync(&c, &mut new, now + 3 * MIN);
        // What is synced from here on.
        b.edit(
            "secret",
            Kind::Bookmark,
            "title",
            json!("after"),
            now + 4 * MIN,
        );
        route.sync(&c, &mut b, now + 4 * MIN);
        route.read(&c, &mut lost, now + 5 * MIN);
        assert_eq!(title(&lost, "secret"), None);
        assert!(!keys_for(&c, &route, lost.device_key()).contains(b.current_keys()));
    }

    /// As above, where the stolen device wrote that b let it in.
    #[test]
    fn a_removed_device_doesnt_get_the_key_from_one_it_says_let_it_in() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut lost, _x] = synced(&c, &mut route, ["a", "b", "lost", "x"]);
        a.remove("x", T0 + MIN);
        let all = &mut [&mut a, &mut b, &mut lost];
        settle(&c, &mut route, all, T0 + MIN, 3);
        let by = json!("b");
        lost.edit("lost", Kind::Device, DEVICE_LET_IN_BY, by, T0 + HOUR);
        let all = &mut [&mut lost, &mut a, &mut b];
        settle(&c, &mut route, all, T0 + HOUR, 2);
        let now = T0 + DAY;
        route.read(&c, &mut a, now);
        a.remove("lost", now);
        upload_epoch(&c, &mut route, &mut a, now);
        route.sync(&c, &mut b, now + MIN);
        assert_eq!(epoch_of(&b), 3);
        let _new = let_in(&c, &mut b, "new", now + 2 * MIN);
        route.sync(&c, &mut b, now + 2 * MIN);
        assert!(!keys_for(&c, &route, lost.device_key()).contains(b.current_keys()));
    }

    /// As above; then b starts an epoch, for a phrase made on it.
    #[test]
    fn an_epoch_after_an_untold_removal_leaves_the_removed_device_out() {
        for lets_in in [false, true] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, lost] = synced(&c, &mut route, ["a", "b", "lost"]);
            let now = T0 + DAY;
            route.read(&c, &mut a, now);
            a.remove("lost", now);
            upload_epoch(&c, &mut route, &mut a, now);
            route.sync(&c, &mut b, now + MIN);
            if lets_in {
                let mut new = let_in(&c, &mut b, "new", now + 2 * MIN);
                route.sync(&c, &mut b, now + 2 * MIN);
                route.sync(&c, &mut new, now + 3 * MIN);
            }
            let ours = DeviceKey::generate(&c);
            b.set_recovery(&ours, &hash("ours"), now + 20 * MIN);
            settle(&c, &mut route, &mut [&mut b], now + 20 * MIN, 2);
            assert_eq!(epoch_of(&b), 3);
            assert!(
                !opens_current(&c, &route, lost.device_key(), &b),
                "{lets_in}"
            );
        }
    }

    /// Another device started the same epoch at once, and its key file was refused.
    #[test]
    fn an_attempt_at_the_same_epoch_doesnt_tell_of_the_other() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let names = ["a", "b", "c", "e", "lost"];
        let [mut a, mut b, mut d, mut e, lost] = synced(&c, &mut route, names);
        let now = T0 + DAY;
        route.read(&c, &mut a, now);
        // e turns sync off, and c starts the epoch for that, as a removes "lost".
        e.leave(now);
        route.sync(&c, &mut e, now);
        route.read(&c, &mut d, now);
        a.remove("lost", now);
        upload_epoch(&c, &mut route, &mut a, now);
        route.write(&c, &mut d, now);
        // a stops there.
        settle(&c, &mut route, &mut [&mut d, &mut b], now + MIN, 2);
        assert!(!opens_current(&c, &route, lost.device_key(), &d));
    }

    /// The remover stopped after its key file, and two epochs follow.
    #[test]
    fn no_later_epoch_goes_to_a_device_that_an_untold_removal_left_out() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, lost, _old] = synced(&c, &mut route, ["a", "b", "lost", "old"]);
        let now = T0 + DAY;
        route.read(&c, &mut a, now);
        a.remove("lost", now);
        upload_epoch(&c, &mut route, &mut a, now);
        // On b the user removes another device, and makes a phrase later.
        route.read(&c, &mut b, now + MIN);
        b.remove("old", now + MIN);
        settle(&c, &mut route, &mut [&mut b], now + MIN, 2);
        assert_eq!(epoch_of(&b), 3);
        assert!(!opens_current(&c, &route, lost.device_key(), &b));
        let ours = DeviceKey::generate(&c);
        b.set_recovery(&ours, &hash("ours"), now + HOUR);
        settle(&c, &mut route, &mut [&mut b], now + HOUR, 2);
        assert_eq!(epoch_of(&b), 4);
        assert!(!opens_current(&c, &route, lost.device_key(), &b));
    }

    /// As `a_removed_device_cannot_put_its_removal_off`, with a forged key file every other check.
    #[test]
    fn a_removed_device_cannot_put_its_removal_off_with_forged_key_files() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        a.remove("lost", T0 + DAY);
        let checks = 721;
        let mut swept = false;
        for i in 0..checks {
            if i % 2 == 0 {
                let (_, junk) = forged_key_file(&c, 2, &[lost.device_key().public]);
                route.put(&format!("junk{i}"), junk);
            }
            let at = T0 + DAY + i * 2 * MIN;
            if i == checks - 1 {
                let secret = json!("a day after the removal");
                a.edit("secret", Kind::Bookmark, "title", secret, at);
            }
            settle(&c, &mut route, &mut [&mut b, &mut a], at, 1);
            swept |= a.tokens_to_keep(at).is_some();
        }
        // What opens with the key that the removed device has.
        let reads = route.files.iter().rev().find_map(|(_, bytes)| {
            let file = open_file(&c, lost.current_keys(), bytes).ok()?;
            Some(file.records.get("secret")?.text("title")?.to_string())
        });
        assert!(epoch_of(&a) > 1 && swept && reads.is_none());
    }

    /// a was away when "new" was let in. The stolen device wrote another key into its record, and a
    /// snapshot in place of the files that say otherwise.
    #[test]
    fn a_device_that_was_away_seals_nothing_to_a_key_it_isnt_sure_of() {
        away_as_a_key_was_swapped(false);
    }

    /// As above, where the stolen device also starts an epoch that goes to its key.
    #[test]
    fn a_removed_devices_key_file_makes_no_key_sure() {
        away_as_a_key_was_swapped(true);
    }

    fn away_as_a_key_was_swapped(starts_an_epoch: bool) {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let now = T0 + DAY;
        let mut new = let_in(&c, &mut b, "new", now);
        let all = &mut [&mut b, &mut new, &mut lost];
        settle(&c, &mut route, all, now, 3);
        let theirs = DeviceKey::generate(&c);
        let at = now + HOUR;
        let key = json!(b64(&theirs.public));
        lost.edit("new", Kind::Device, DEVICE_PUBLIC_KEY, key, at);
        let token = json!(hash("theirs"));
        lost.edit("new", Kind::Device, DEVICE_TOKEN_HASH, token, at);
        let covers = lost.covers();
        let snapshot = lost.snapshot(&c, covers, at).upload;
        // Any device may delete any file on the store; the others would have an hour later.
        let is_key_file = |bytes: &Vec<u8>| keys::is_key_file(bytes);
        route.files.retain(|(_, bytes)| is_key_file(bytes));
        route.put("snapshot", snapshot.bytes);
        // "new" puts its own back into its record.
        route.read(&c, &mut new, at + MIN);
        new.keep_token_hash(&hash("new"), at + MIN);
        settle(&c, &mut route, &mut [&mut new, &mut b], at + MIN, 2);
        let own = b64(&new.device_key().public);
        let said = |e: &Engine| Some(e.records().get("new")?.text(DEVICE_PUBLIC_KEY)?.to_string());
        assert_eq!(said(&b), Some(own.clone()));
        if starts_an_epoch {
            let two = EpochKeys::generate(&c, 2);
            let to = [a.device_key(), b.device_key(), lost.device_key(), &theirs];
            let to = to.map(|k| k.public);
            let by = lost.device_key();
            let file = keys::key_file_v4(&c, &group(&c), &two, by, &to, route.cursor);
            route.put("keys-2", file);
        }
        // a comes back, and the user removes the stolen device there.
        let later = now + 2 * DAY;
        route.sync(&c, &mut a, later);
        assert_eq!(said(&a), Some(own));
        a.remove("lost", later);
        route.sync(&c, &mut a, later);
        let told = route
            .read(&c, &mut new, later + MIN)
            .contains(&Received::Removed);
        // It loses nothing for that: not its token, and b gives it the key.
        assert!(a.tokens_to_keep(later).unwrap().contains(&hash("new")));
        assert!(!opens_current(&c, &route, &theirs, &a));
        // The stolen device's own key file says that it was.
        assert_eq!(told, starts_an_epoch);
    }

    #[test]
    fn a_device_goes_by_the_key_of_one_it_let_in_whatever_the_record_says() {
        let now = T0 + DAY;
        // With the last stamp there is, the device itself can't write its own back.
        let last = Stamp::new(u64::MAX, u32::MAX, "lost");
        for stamp in [Stamp::new(now + MIN, 0, "lost"), last] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, lost] = synced(&c, &mut route, ["a", "lost"]);
            let new = let_in(&c, &mut a, "new", now);
            route.sync(&c, &mut a, now);
            let theirs = DeviceKey::generate(&c);
            let key = json!(b64(&theirs.public));
            let mut records = RecordSet::new();
            records.set("new", Kind::Device, DEVICE_PUBLIC_KEY, key, stamp);
            let change = change_from_lost(&c, lost.current_keys(), now + MIN, records);
            route.put("swapped", change);
            route.sync(&c, &mut a, now + HOUR);
            a.remove("lost", now + HOUR);
            route.sync(&c, &mut a, now + HOUR);
            assert_eq!(epoch_of(&a), 2);
            // With the epoch's own key file, not one more.
            let key_files = route.files.iter().filter(|(_, b)| keys::is_key_file(b));
            assert_eq!(key_files.count(), 1);
            assert!(opens_current(&c, &route, new.device_key(), &a));
            assert!(!opens_current(&c, &route, &theirs, &a));
        }
    }

    #[test]
    fn a_phrases_token_counts_only_as_written_with_its_key() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, lost] = synced(&c, &mut route, ["a", "lost"]);
        let ours = DeviceKey::generate(&c);
        let mut records = fields_at(T0 + MIN, &phrase_fields(&ours)[..1]);
        records.merge_all(&fields_at(T0 + 2 * MIN, &phrase_fields(&ours)[1..]));
        let change = change_from_lost(&c, lost.current_keys(), T0 + 2 * MIN, records);
        route.put("apart", change);
        route.read(&c, &mut a, T0 + HOUR);
        assert_eq!(a.recovery_key(), Some(ours.public));
        assert!(a.phrase_tokens.is_empty());
        // Of the phrases made here, the last one's is kept.
        for name in ["one", "two"] {
            a.set_recovery(&DeviceKey::generate(&c), &hash(name), T0 + HOUR);
        }
        assert_eq!(a.phrase_tokens.len(), 2);
        route.sync(&c, &mut a, T0 + HOUR);
        let kept: Vec<&String> = a.phrase_tokens.values().collect();
        assert_eq!(kept, [&hash("two")]);
    }

    #[test]
    fn a_clock_set_back_doesnt_keep_a_phrase_new() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        a.set_recovery(&DeviceKey::generate(&c), &hash("ours"), T0 + 10 * DAY);
        for now in [T0, T0 + HOUR] {
            a.read_through(now);
            assert_eq!(a.phrase_made, Some(T0));
        }
    }

    /// The stolen device named a token of its own as the phrase's, stamped ahead, and the user
    /// makes a phrase before that file was read.
    #[test]
    fn a_new_phrases_token_is_the_one_its_maker_wrote() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, _lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let now = T0 + DAY;
        route.sync(&c, &mut a, now);
        let at = T0 + 365 * DAY;
        let name = json!(hash("theirs"));
        let field = (RECOVERY_RECORD, Kind::Recovery, RECOVERY_TOKEN_HASH, name);
        let change = change_from_lost(&c, a.current_keys(), at, fields_at(at, &[field]));
        route.put("hash", change);
        a.remove("lost", now + MIN);
        let ours = DeviceKey::generate(&c);
        a.set_recovery(&ours, &hash("ours"), now + MIN);
        settle(&c, &mut route, &mut [&mut a, &mut b], now + 2 * MIN, 4);
        assert!(a.has_recovery() && b.has_recovery());
        assert!(opens_current(&c, &route, &ours, &a));
        for e in [&mut a, &mut b] {
            let record = e.records().get(RECOVERY_RECORD).unwrap();
            assert_eq!(
                record.text(RECOVERY_TOKEN_HASH),
                Some(hash("ours").as_str())
            );
            let kept = e.tokens_to_keep(now + 2 * DAY).unwrap();
            assert!(!kept.contains(&hash("theirs")) && kept.contains(&hash("ours")));
        }
    }

    /// "new" is let in by c as b starts an epoch without having heard of it, and stops right after
    /// its key file; a, which knows "new", removes "lost" then. Once b is back, c gives "new" the
    /// two keys it lacks, one key file each; "new" checks after the first.
    #[test]
    fn a_device_just_let_in_isnt_told_it_was_removed_by_a_later_epoch() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let names = ["a", "b", "c", "e", "lost"];
        let [mut a, mut b, mut d, _e, _lost] = synced(&c, &mut route, names);
        let now = T0 + DAY;
        route.read(&c, &mut b, now);
        let mut new = let_in(&c, &mut d, "new", now);
        route.sync(&c, &mut d, now);
        route.sync(&c, &mut new, now);
        b.remove("e", now);
        upload_epoch(&c, &mut route, &mut b, now);
        route.read(&c, &mut a, now + MIN);
        assert!(a.devices(now).iter().any(|d| d.id == "new"));
        a.remove("lost", now + MIN);
        route.write(&c, &mut a, now + MIN);
        route.sync(&c, &mut new, now + 2 * MIN);
        // b is back an hour later.
        let at = now + HOUR;
        route.sync(&c, &mut b, at);
        route.read(&c, &mut d, at);
        upload_epoch(&c, &mut route, &mut d, at);
        let mut told = false;
        for check in 1..3 {
            told |= route
                .read(&c, &mut new, at + check * 2 * MIN)
                .contains(&Received::Removed);
            route.write(&c, &mut new, at + check * 2 * MIN);
        }
        let in_group = a.devices(now).iter().any(|d| d.id == "new");
        assert!(in_group && !told);
    }

    /// As `a_phrase_that_a_removal_left_out_ends_once_its_token_may_be_gone`, where an earlier
    /// phrase's record was stamped by a clock running ahead.
    #[test]
    fn a_phrase_grows_old_by_when_it_was_made() {
        for ahead in [false, true] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, mut lost] = synced(&c, &mut route, ["a", "b", "lost"]);
            if ahead {
                let theirs = DeviceKey::generate(&c);
                let at = T0 + 365 * DAY;
                let change =
                    change_from_lost(&c, &group(&c), at, fields_at(at, &phrase_fields(&theirs)));
                route.put("ahead", change);
                let all = &mut [&mut a, &mut b, &mut lost];
                settle(&c, &mut route, all, T0, 1);
            }
            let ours = DeviceKey::generate(&c);
            b.set_recovery(&ours, &hash("ours"), T0 + HOUR);
            a.remove("lost", T0 + 2 * HOUR);
            settle(&c, &mut route, &mut [&mut a], T0 + 2 * HOUR, 2);
            // b is back after 24 hours: the store dropped the phrase's token by then.
            settle(&c, &mut route, &mut [&mut b, &mut a], T0 + 25 * HOUR, 4);
            assert!(!b.has_recovery(), "{ahead}");
        }
    }

    /// The remover stops right after its key file, and the stolen device deletes the group.
    #[test]
    fn a_group_made_again_still_leaves_out_who_an_untold_removal_did() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let now = T0 + DAY;
        route.read(&c, &mut a, now);
        a.remove("lost", now);
        upload_epoch(&c, &mut route, &mut a, now);
        route.sync(&c, &mut b, now + MIN);
        assert!(!opens_current(&c, &route, lost.device_key(), &b));
        // `DELETE /v1/groups/{id}` with a second token; b makes the group again.
        let mut route = Route::default();
        b.route_lost();
        route.sync(&c, &mut b, now + 2 * MIN);
        assert!(!opens_current(&c, &route, lost.device_key(), &b));
    }

    /// A device is removed on one device while another makes a new phrase, and the phrase before
    /// was stamped by a clock more than a day ahead.
    #[test]
    fn a_phrase_made_as_another_ends_stays_whatever_the_clocks() {
        for (remover, maker) in [("a", "b"), ("b", "a")] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut r, mut m, mut lost] = synced(&c, &mut route, [remover, maker, "lost"]);
            let old = DeviceKey::generate(&c);
            let at = T0 + 3 * DAY;
            let change = change_from_lost(&c, &group(&c), at, fields_at(at, &phrase_fields(&old)));
            route.put("ahead", change);
            let all = &mut [&mut r, &mut m, &mut lost];
            settle(&c, &mut route, all, T0 + MIN, 2);
            let ours = DeviceKey::generate(&c);
            m.set_recovery(&ours, &hash("ours"), T0 + HOUR);
            r.remove("lost", T0 + HOUR);
            settle(&c, &mut route, &mut [&mut r, &mut m], T0 + HOUR + MIN, 4);
            assert!(m.has_recovery(), "{maker} made it, {remover} removed");
        }
    }

    /// The stolen device says that it merged the last change file that each device can number.
    #[test]
    fn no_claim_ends_the_numbers_of_change_files() {
        let last = Seqs::from([("a".into(), 1 << 53), ("b".into(), 1 << 53)]);
        let marker = Content::Marker {
            merged: last.clone(),
        };
        let claims = [
            vec![("lost", 1, marker)],
            vec![("lost", 1, Content::Snapshot { covers: last })],
            vec![
                ("a", 1 << 53, Content::Change),
                ("b", 1 << 53, Content::Change),
            ],
        ];
        for claim in claims {
            numbers_go_on_after(claim);
        }
    }

    /// Two devices still read what the other writes after files of these writers, with these
    /// numbers and contents.
    fn numbers_go_on_after(claim: Vec<(&str, u64, Content)>) {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        for (device, seq, content) in claim {
            let file = SyncFile {
                device: device.into(),
                seq,
                time: T0 + MIN,
                content,
                records: RecordSet::new(),
            };
            let sealed = seal_file(&c, lost.current_keys(), &file);
            route.put(&format!("claim-{device}"), sealed);
        }
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + MIN, 2);
        a.remove("lost", T0 + HOUR);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 4);
        // The devices go on syncing for a month.
        for day in 1..30 {
            let now = T0 + day * DAY;
            a.edit(
                "of a",
                Kind::Bookmark,
                "title",
                json!(format!("{day}")),
                now,
            );
            b.edit(
                "of b",
                Kind::Bookmark,
                "title",
                json!(format!("{day}")),
                now,
            );
            settle(&c, &mut route, &mut [&mut a, &mut b], now, 2);
        }
        assert_eq!(title(&b, "of a").as_deref(), Some("29"));
        assert_eq!(title(&a, "of b").as_deref(), Some("29"));
    }

    /// a starts an epoch (for a phrase) without having heard of "new", which b just let in, and its
    /// browser quits right after the key file. It goes on from the state before that check.
    #[test]
    fn a_starter_that_quit_tells_of_its_epoch_with_the_next() {
        for quits in [false, true] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b] = synced(&c, &mut route, ["a", "b"]);
            let now = T0 + DAY;
            route.sync(&c, &mut a, now);
            let mut new = let_in(&c, &mut b, "new", now);
            let ours = DeviceKey::generate(&c);
            a.set_recovery(&ours, &hash("ours"), now);
            let (saved, keys) = (a.save(), a.all_keys());
            upload_epoch(&c, &mut route, &mut a, now);
            if quits {
                a = Engine::load(&saved, a.device_key().clone(), keys).unwrap();
                a.keep_phrase(&ours);
            }
            // All three are there from then on, for more than a week.
            let all = &mut [&mut b, &mut new, &mut a];
            settle(&c, &mut route, all, now + MIN, 8 * 24 * 6);
            let at = now + 9 * DAY;
            assert_eq!(new.current_keys(), a.current_keys(), "quits {quits}");
            assert!(!new.is_left_out(at), "quits {quits}");
        }
    }

    /// The stolen device had started the epoch just before the remover's key file replaced it. It
    /// starts the next one under that key, as a phrase of its own, while it still has a token:
    /// before the remover's check ends, or before the next one does.
    #[test]
    fn an_epoch_on_a_replaced_key_is_refused() {
        let mut opened = Vec::new();
        for next_check in [false, true] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, lost] = synced(&c, &mut route, ["a", "b", "lost"]);
            let mut now = T0 + DAY;
            route.read(&c, &mut a, now);
            a.remove("lost", now);
            // Lands between a's last read and a's key file, and goes to everyone.
            let two = EpochKeys::generate(&c, 2);
            let (a_key, b_key) = (a.device_key().public, b.device_key().public);
            let to = [a_key, b_key, lost.device_key().public];
            let file =
                keys::key_file_v4(&c, &group(&c), &two, lost.device_key(), &to, route.cursor);
            route.put("keys-2", file);
            upload_epoch(&c, &mut route, &mut a, now);
            if next_check {
                now += 2 * MIN;
                route.read(&c, &mut a, now);
                // It has read everything: the removal took. a's key replaced lost's.
                assert!(a.next_upload(&c, now).is_some() && a.removal.is_none());
                assert_eq!((epoch_of(&a), a.current_keys() == &two), (2, false));
                assert!(!opens_current(&c, &route, lost.device_key(), &a));
            }

            // Lost's next files, as its last token still works.
            let theirs = DeviceKey::generate(&c);
            let id = epoch_record_id(3);
            let members = ["a", "b"].map(member_field);
            let mut fields = epoch_fields(&id, &members, Some(&theirs));
            fields.extend(phrase_fields(&theirs));
            let to = [a_key, b_key, theirs.public];
            epoch_from_lost(&c, &mut route, (&two, &theirs), &to, now + MIN, &fields);

            // a's check goes on to its end, `tokens/keep`.
            route.write(&c, &mut a, now);
            let kept = a.tokens_to_keep(now).expect("a sweep after a removal");
            assert_eq!(kept, ["a", "b"].map(hash));
            a.tokens_kept(None, now);
            // Both go on for two months.
            settle(
                &c,
                &mut route,
                &mut [&mut a, &mut b],
                now + 2 * MIN,
                60 * 24 * 6,
            );
            let later = now + 61 * DAY;
            b.edit("secret", Kind::Bookmark, "title", json!("after"), later);
            route.sync(&c, &mut b, later);
            let opens = opens_current(&c, &route, &theirs, &b);
            if opens {
                opened.push(next_check);
            }
        }
        assert!(opened.is_empty(), "{opened:?}");
    }

    #[test]
    fn a_key_with_the_last_stamp_there_is_gets_no_epochs_key() {
        // The device it is said to be of can't write its own back over it. The one that let it in
        // knows its key, and gives it the epoch's.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let now = T0 + DAY;
        let mut new = let_in(&c, &mut b, "new", now);
        let theirs = DeviceKey::generate(&c);
        let mut records = b.records().clone();
        let last = Stamp::new(u64::MAX, u32::MAX, "lost");
        let key = json!(b64(&theirs.public));
        records.set("new", Kind::Device, DEVICE_PUBLIC_KEY, key, last.clone());
        // Its own token there would outlast its removal.
        let token = json!(hash("lost"));
        records.set("new", Kind::Device, DEVICE_TOKEN_HASH, token, last);
        let change = change_from_lost(&c, lost.current_keys(), now, records);
        route.put("swapped", change);
        route.sync(&c, &mut a, now + MIN);
        a.remove("lost", now + HOUR);
        assert!(!a.group_token_hashes(16, now + HOUR).contains(&hash("lost")));
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut new],
            now + HOUR,
            4,
        );
        assert!(!opens_current(&c, &route, &theirs, &a));
        assert_eq!(new.current_keys(), a.current_keys());
        assert!(!new.is_removed() && !new.is_left_out(now + HOUR));
    }

    #[test]
    fn what_is_known_of_devices_phrases_and_junk_is_saved() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        a.set_recovery(&DeviceKey::generate(&c), &hash("ours"), T0);
        a.vouched.insert("b".into());
        a.unsure.insert("d".into());
        a.junk.insert("file".into());
        let load = |saved: &str| Engine::load(saved, a.device_key().clone(), a.all_keys()).unwrap();
        let again = load(&a.save());
        assert_eq!(again.vouched, a.vouched);
        assert_eq!(again.unsure, a.unsure);
        assert_eq!(again.junk, a.junk);
        assert_eq!(again.phrase_made, Some(T0));
        assert_eq!(again.phrase_tokens, a.phrase_tokens);
        assert_eq!(again.phrase_tokens.len(), 1);
        // State from before: the devices it knew are taken for who they are.
        let mut old: Value = serde_json::from_str(&a.save()).unwrap();
        for name in ["vouched", "unsure", "junk", "phrase_made", "phrase_tokens"] {
            old.as_object_mut().unwrap().remove(name);
        }
        old["device_keys"] = json!({"b": b64(&[7; 32])});
        let old = load(&old.to_string());
        assert_eq!(old.vouched, BTreeSet::from(["b".to_string()]));
        assert!(old.unsure.is_empty() && old.junk.is_empty() && old.phrase_made.is_none());
    }

    #[test]
    fn a_file_of_a_newer_version_is_no_junk() {
        // Other devices may read it.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, _b] = synced(&c, &mut route, ["a", "b"]);
        let mut newer = vec![1; 600];
        newer[0] = 200;
        route.put("newer", newer);
        let mut forged = vec![1; 600];
        forged[1..5].copy_from_slice(&9u32.to_be_bytes());
        route.put("forged", forged);
        for check in 1..=u64::from(READ_TRIES) {
            assert!(a.junk().is_empty());
            route.sync(&c, &mut a, T0 + HOUR + check * MIN);
        }
        assert_eq!(a.junk(), ["forged"]);
        // While something is still to be read, it may be what opens it.
        (a.held_at, a.gave_up) = (Some(1), false);
        assert!(a.junk().is_empty());
        a.held_at = None;
        a.deleted("forged");
        assert!(a.junk().is_empty());
        // What passes for a key file, but is larger than any.
        let (_, mut key_file) = forged_key_file(&c, 1, &[a.device_key().public]);
        route.put("small", key_file.clone());
        key_file.resize(file::MIN_FILE_LEN, 1);
        route.put("large", key_file);
        for check in 1..=u64::from(READ_TRIES) {
            route.sync(&c, &mut a, T0 + 2 * HOUR + check * MIN);
        }
        assert_eq!(a.junk(), ["large"]);
    }

    // ------------------------------------------------------------------- what the user knows

    /// Whom `e` has news of: whether of a phrase, and of which devices.
    fn news_of(e: &Engine, now: u64) -> (bool, Vec<String>) {
        let news = e.news(now);
        let devices = news.devices.into_iter().map(|d| d.id).collect();
        (news.phrase.is_some(), devices)
    }

    /// The device a, as another device says where something came from.
    fn from_a(here: bool) -> Maker {
        let name = "a's device".to_string();
        Maker::Device { name, here }
    }

    const NO_NEWS: (bool, Vec<String>) = (false, Vec::new());

    /// Devices a, b and c of one group, whose users know of all three.
    fn three_told(c: &FakeCrypto, route: &mut Route) -> [Engine; 3] {
        let mut all = synced(c, route, ["a", "b", "c"]);
        for e in &mut all {
            e.tell_devices(&["a", "b", "c"].map(str::to_string));
            assert_eq!(news_of(e, T0 + HOUR), NO_NEWS, "{}", e.device());
        }
        all
    }

    fn sync_all(c: &FakeCrypto, route: &mut Route, all: &mut [Engine], now: u64) {
        let mut each: Vec<&mut Engine> = all.iter_mut().collect();
        settle(c, route, &mut each, now, 3);
    }

    fn reloaded(e: &Engine) -> Engine {
        Engine::load(&e.save(), e.device_key().clone(), e.all_keys()).unwrap()
    }

    #[test]
    fn a_phrase_made_elsewhere_is_news_until_the_user_answered() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route);
        let phrase = DeviceKey::generate(&c);
        all[0].set_recovery(&phrase, &hash("r"), T0 + HOUR);
        assert_eq!(news_of(&all[0], T0 + HOUR), NO_NEWS, "made here");
        sync_all(&c, &mut route, &mut all, T0 + HOUR);
        let now = T0 + 2 * HOUR;
        assert_eq!(news_of(&all[0], now), NO_NEWS, "made here");
        for e in &all[1..] {
            let news = e.news(now).phrase.unwrap();
            assert_eq!(news.key, b64(&phrase.public));
            assert_eq!(news.came.by, from_a(true));
            assert_eq!(news.came.at, Some(T0 + HOUR));
        }
        let own = all[0].phrase_info(now).unwrap();
        assert_eq!(own.came.by, Maker::ThisDevice);

        // Each device asks its own user, after a restart too.
        assert!(!all[1].tell_phrase("another"));
        assert!(all[1].tell_phrase(&b64(&phrase.public)));
        assert!(!all[1].tell_phrase(&b64(&phrase.public)), "once");
        sync_all(&c, &mut route, &mut all, now);
        assert_eq!(news_of(&reloaded(&all[1]), now), NO_NEWS);
        assert!(news_of(&reloaded(&all[2]), now).0);
        // The card still says where it is from.
        let info = all[1].phrase_info(now).unwrap();
        assert_eq!(info.came.by, from_a(true));

        // A newer phrase is news again, and an answer to the old one isn't one to it.
        let newer = DeviceKey::generate(&c);
        all[0].set_recovery(&newer, &hash("r2"), T0 + 5 * HOUR);
        sync_all(&c, &mut route, &mut all, T0 + 5 * HOUR);
        assert!(!all[2].tell_phrase(&b64(&phrase.public)));
        for e in &all[1..] {
            let key = e.news(T0 + 6 * HOUR).phrase.unwrap().key;
            assert_eq!(key, b64(&newer.public));
        }
        // Removed, it is no news any more, anywhere.
        all[1].remove_recovery(T0 + 7 * HOUR);
        sync_all(&c, &mut route, &mut all, T0 + 7 * HOUR);
        for e in &all {
            assert_eq!(news_of(e, T0 + 8 * HOUR), NO_NEWS);
            assert_eq!(e.phrase_info(T0 + 8 * HOUR), None);
        }
    }

    // The device that a thief has: it makes a phrase, then turns sync off to be out of the list.
    #[test]
    fn a_phrase_is_news_once_its_maker_left() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route);
        let phrase = DeviceKey::generate(&c);
        all[0].set_recovery(&phrase, &hash("r"), T0 + HOUR);
        route.sync(&c, &mut all[0], T0 + HOUR);
        all[0].leave(T0 + HOUR + MIN);
        route.sync(&c, &mut all[0], T0 + HOUR + MIN);
        let [mut lost, b, e] = all;
        let mut rest = [b, e];
        sync_all(&c, &mut route, &mut rest, T0 + 2 * HOUR);
        let now = T0 + 3 * HOUR;
        assert_eq!(rest[0].devices(now).len(), 2);
        for e in &rest {
            let news = e.news(now).phrase.unwrap();
            assert_eq!(news.came.by, from_a(false));
        }
        assert_eq!(news_of(&lost, now), NO_NEWS);
        // Removing it leaves both the phrase and the device that left without the next key.
        rest[0].remove_recovery(now);
        sync_all(&c, &mut route, &mut rest, now);
        let epoch = epoch_of(&rest[0]);
        for key in [&phrase, &lost.device_key().clone()] {
            assert!(keys_for(&c, &route, key).iter().all(|k| k.epoch < epoch));
        }
        route.sync(&c, &mut lost, now + HOUR);
        assert_eq!(news_of(&lost, now + HOUR), NO_NEWS);
    }

    #[test]
    fn a_phrase_that_does_not_count_here_is_no_news() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route);
        // Only written into the record, with no epoch that goes to it.
        let planted = DeviceKey::generate(&c);
        let file = phrase_change(&c, &planted, T0 + HOUR);
        route.put("planted", file);
        sync_all(&c, &mut route, &mut all[1..], T0 + HOUR);
        assert_eq!(all[1].recovery_key(), Some(planted.public));
        assert_eq!(all[1].phrase_info(T0 + 2 * HOUR), None);
        assert_eq!(news_of(&all[1], T0 + 2 * HOUR), NO_NEWS);
    }

    #[test]
    fn a_device_let_in_elsewhere_is_news_until_the_user_answered() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route).to_vec();
        let new = let_in(&c, &mut all[0], "new", T0 + HOUR);
        all.push(new);
        sync_all(&c, &mut route, &mut all, T0 + HOUR);
        let now = T0 + 2 * HOUR;
        assert_eq!(news_of(&all[0], now), NO_NEWS, "let in here");
        assert_eq!(news_of(&all[3], now), NO_NEWS, "the new one itself");
        let of_new = (false, vec!["new".to_string()]);
        for e in &all[1..3] {
            assert_eq!(news_of(e, now), of_new);
            let added = &e.news(now).devices[0].added;
            assert_eq!(added.by, from_a(true));
            assert_eq!(added.at, Some(T0 + HOUR));
        }
        let listed = |e: &Engine, id: &str| {
            let devices = e.devices(now);
            devices.into_iter().find(|d| d.id == id).unwrap().added
        };
        assert_eq!(listed(&all[0], "new").by, Maker::ThisDevice);
        assert_eq!(listed(&all[0], "b"), Came::default(), "it doesn't say");

        // One device's answer is its own, after a restart too; an unknown id is none.
        assert!(!all[1].tell_devices(&["nobody".to_string()]));
        assert!(all[1].tell_devices(&["new".to_string()]));
        assert!(!all[1].tell_devices(&["new".to_string()]), "once");
        sync_all(&c, &mut route, &mut all, now);
        assert_eq!(news_of(&reloaded(&all[1]), now), NO_NEWS);
        assert_eq!(news_of(&reloaded(&all[2]), now), of_new);

        // Removed, it is no news any more.
        all[1].remove("new", T0 + 4 * HOUR);
        sync_all(&c, &mut route, &mut all[..3], T0 + 4 * HOUR);
        assert_eq!(news_of(&all[2], T0 + 5 * HOUR), NO_NEWS);
    }

    /// `e` as it is once its user has been told of nothing, and nothing was made there.
    fn told_nothing(e: &Engine) -> Engine {
        let mut saved: Value = serde_json::from_str(&e.save()).unwrap();
        for field in ["told", "made_here"] {
            saved[field] = Told::default().save();
        }
        Engine::load(&saved.to_string(), e.device_key().clone(), e.all_keys()).unwrap()
    }

    #[test]
    fn devices_are_news_in_the_order_they_came_with_those_of_unknown_date_last() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route).to_vec();
        for (n, id) in ["z", "m"].into_iter().enumerate() {
            let now = T0 + (n as u64 + 1) * HOUR;
            let new = let_in(&c, &mut all[0], id, now);
            all.push(new);
            sync_all(&c, &mut route, &mut all, now);
        }
        // How b and c came isn't known.
        let devices = news_of(&told_nothing(&all[0]), T0 + 9 * HOUR).1;
        assert_eq!(devices[..2], ["z", "m"]);
        assert_eq!(devices.len(), 4);
    }

    #[test]
    fn a_device_that_left_is_news_when_it_is_back() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route);
        all[2].leave(T0 + HOUR);
        route.sync(&c, &mut all[2], T0 + HOUR);
        sync_all(&c, &mut route, &mut all[..2], T0 + 2 * HOUR);
        assert_eq!(all[0].devices(T0 + 3 * HOUR).len(), 2);
        assert_eq!(news_of(&all[0], T0 + 3 * HOUR), NO_NEWS);
        // Whoever has b says that c never left.
        let at = T0 + 4 * HOUR;
        all[1].edit("c", Kind::Device, DEVICE_LEFT, json!(false), at);
        route.sync(&c, &mut all[1], at);
        route.sync(&c, &mut all[0], at);
        assert_eq!(news_of(&all[0], at), (false, vec!["c".to_string()]));
    }

    #[test]
    fn a_device_that_joins_has_no_news_of_what_is_there() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route).to_vec();
        let phrase = DeviceKey::generate(&c);
        all[1].set_recovery(&phrase, &hash("r"), T0 + HOUR);
        sync_all(&c, &mut route, &mut all, T0 + HOUR);
        let new = let_in(&c, &mut all[0], "new", T0 + 2 * HOUR);
        assert_eq!(news_of(&new, T0 + 2 * HOUR), NO_NEWS, "nothing read yet");
        all.push(new);
        sync_all(&c, &mut route, &mut all, T0 + 2 * HOUR);
        assert!(all[3].has_recovery());
        assert_eq!(all[3].devices(T0 + 3 * HOUR).len(), 4);
        assert_eq!(news_of(&all[3], T0 + 3 * HOUR), NO_NEWS);
    }

    #[test]
    fn state_from_before_it_was_kept_has_no_news_of_what_is_there() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route).to_vec();
        let phrase = DeviceKey::generate(&c);
        all[0].set_recovery(&phrase, &hash("r"), T0 + HOUR);
        let new = let_in(&c, &mut all[0], "new", T0 + HOUR);
        all.push(new);
        sync_all(&c, &mut route, &mut all, T0 + HOUR);
        let old = |e: &Engine| {
            let mut saved: Value = serde_json::from_str(&e.save()).unwrap();
            saved.as_object_mut().unwrap().remove("told");
            saved.as_object_mut().unwrap().remove("made_here");
            let saved = saved.to_string();
            Engine::load(&saved, e.device_key().clone(), e.all_keys()).unwrap()
        };
        assert_eq!(news_of(&all[1], T0 + 2 * HOUR), (true, vec!["new".into()]));
        let mut updated = old(&all[1]);
        assert_eq!(news_of(&updated, T0 + 2 * HOUR), NO_NEWS);
        // What comes from then on is, before its first check too.
        let newer = let_in(&c, &mut all[0], "newer", T0 + 3 * HOUR);
        route.sync(&c, &mut all[0], T0 + 3 * HOUR);
        route.sync(&c, &mut updated, T0 + 3 * HOUR);
        let of_newer = (false, vec!["newer".to_string()]);
        assert_eq!(news_of(&updated, T0 + 4 * HOUR), of_newer);
        // One that had never read the group takes what its first check brings.
        assert_eq!(old(&newer).told, None);
        for field in ["told", "made_here"] {
            for broken in [json!(1), json!({"phrase": 2, "devices": []})] {
                let mut saved: Value = serde_json::from_str(&all[1].save()).unwrap();
                saved[field] = broken;
                let e = &all[1];
                let loaded = Engine::load(&saved.to_string(), e.device_key().clone(), e.all_keys());
                assert_eq!(loaded.unwrap_err(), LoadError(field.to_string()));
            }
        }
    }

    // Every device can write any record, so what one says of another may be made up.
    #[test]
    fn where_a_device_came_from_is_only_what_its_record_says() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route);
        let now = T0 + HOUR;
        let late = now + clock::MAX_AHEAD_MILLIS + 1;
        for (by, stamp, expected) in [
            (json!("a"), now, (from_a(true), Some(now))),
            (json!("b"), now, (Maker::Unknown, Some(now))),
            (json!("nobody"), now, (Maker::Unknown, Some(now))),
            (json!(LET_IN_BY_PHRASE), now, (Maker::Phrase, Some(now))),
            (json!("a"), late, (from_a(true), None)),
            (Value::Null, now, (Maker::Unknown, None)),
        ] {
            let mut b = all[1].clone();
            let id = "ghost";
            let at = Stamp::new(stamp, 0, "c");
            let key = json!(b64(&DeviceKey::generate(&c).public));
            for (field, value) in [(DEVICE_PUBLIC_KEY, key), (DEVICE_LET_IN_BY, by.clone())] {
                b.records.set(id, Kind::Device, field, value, at.clone());
            }
            let news = b.news(now);
            assert_eq!(news.devices.len(), 1, "{by}");
            let added = news.devices[0].added.clone();
            assert_eq!((added.by, added.at), expected, "{by}");
        }
        // A phrase stamped as this device's, which it never made.
        let phrase = DeviceKey::generate(&c);
        all[0].set_recovery(&phrase, &hash("r"), now);
        sync_all(&c, &mut route, &mut all, now);
        let b = &mut all[1];
        let field = b.records.get(RECOVERY_RECORD).unwrap().fields[RECOVERY_PUBLIC_KEY].clone();
        let theirs = Stamp::new(field.stamp.millis + 1, 0, "b");
        let id = RECOVERY_RECORD;
        b.records
            .set(id, Kind::Recovery, RECOVERY_PUBLIC_KEY, field.value, theirs);
        assert_eq!(b.news(now + HOUR).phrase.unwrap().came.by, Maker::Unknown);
    }

    #[test]
    fn several_new_devices_come_in_order() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route).to_vec();
        for (name, at) in [("z", T0 + HOUR), ("y", T0 + 2 * HOUR), ("x", T0 + 3 * HOUR)] {
            let new = let_in(&c, &mut all[0], name, at);
            all.push(new);
        }
        sync_all(&c, &mut route, &mut all, T0 + 3 * HOUR);
        let expected = ["z", "y", "x"].map(str::to_string).to_vec();
        assert_eq!(news_of(&all[1], T0 + 4 * HOUR), (false, expected.clone()));
        assert!(all[1].tell_devices(&expected[..2]));
        assert_eq!(news_of(&all[1], T0 + 4 * HOUR), (false, vec!["x".into()]));
    }

    // The notice of a device can be open while another device removes it and makes a new phrase.
    #[test]
    fn removing_a_device_already_removed_changes_nothing() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route).to_vec();
        let new = let_in(&c, &mut all[0], "new", T0 + HOUR);
        all.push(new);
        sync_all(&c, &mut route, &mut all, T0 + HOUR);
        all[0].remove("new", T0 + 2 * HOUR);
        sync_all(&c, &mut route, &mut all[..3], T0 + 2 * HOUR);
        let phrase = DeviceKey::generate(&c);
        all[0].set_recovery(&phrase, &hash("r"), T0 + 3 * HOUR);
        sync_all(&c, &mut route, &mut all[..3], T0 + 3 * HOUR);
        let epoch = epoch_of(&all[1]);
        assert_eq!(all[1].remove("new", T0 + 4 * HOUR), None);
        sync_all(&c, &mut route, &mut all[..3], T0 + 4 * HOUR);
        for e in &all[..3] {
            assert!(e.has_recovery(), "{}", e.device());
            assert_eq!(epoch_of(e), epoch, "{}", e.device());
        }
    }

    // It may have made the phrase before it left, and removing it says that the phrase ends.
    #[test]
    fn removing_a_device_that_left_still_ends_the_phrase() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route);
        let phrase = DeviceKey::generate(&c);
        all[2].set_recovery(&phrase, &hash("r"), T0 + HOUR);
        route.sync(&c, &mut all[2], T0 + HOUR);
        all[2].leave(T0 + 2 * HOUR);
        route.sync(&c, &mut all[2], T0 + 2 * HOUR);
        sync_all(&c, &mut route, &mut all[..2], T0 + 2 * HOUR);
        assert!(all[1].has_recovery());
        assert!(all[1].remove("c", T0 + 3 * HOUR).is_some());
        sync_all(&c, &mut route, &mut all[..2], T0 + 3 * HOUR);
        assert!(!all[0].has_recovery() && !all[1].has_recovery());
    }

    #[test]
    fn an_old_notice_of_a_device_that_left_ends_no_newer_phrase() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route);
        all[2].leave(T0 + HOUR);
        route.sync(&c, &mut all[2], T0 + HOUR);
        let phrase = DeviceKey::generate(&c);
        all[0].set_recovery(&phrase, &hash("r"), T0 + 2 * HOUR);
        sync_all(&c, &mut route, &mut all[..2], T0 + 2 * HOUR);
        assert_eq!(all[1].remove_told_of("c", T0 + 3 * HOUR), None);
        assert_eq!(all[1].remove_told_of("nobody", T0 + 3 * HOUR), None);
        sync_all(&c, &mut route, &mut all[..2], T0 + 3 * HOUR);
        assert!(all[0].has_recovery() && all[1].has_recovery());
        // One still there goes, and the phrase with it.
        assert!(all[1].remove_told_of("a", T0 + 4 * HOUR).is_some());
        assert!(!all[1].has_recovery());
    }

    // Two let in while the first device is still uploading: one reads the other's record first.
    #[test]
    fn a_device_let_in_beside_another_waits_for_the_one_that_let_it_in() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0);
        let mut new = let_in(&c, &mut a, "new", T0 + MIN);
        let mut other = let_in(&c, &mut a, "other", T0 + MIN);
        route.sync(&c, &mut other, T0 + 2 * MIN);
        route.sync(&c, &mut new, T0 + 2 * MIN);
        assert_eq!(new.other_devices(), BTreeSet::from(["other".to_string()]));
        assert_eq!(new.told, None);
        // Its record never comes: a day after the group knew of it, what is there is known.
        let mut alone = new.clone();
        alone.known_since = Some(T0 + 2 * MIN);
        alone.settle_told(T0 + 2 * MIN + DAY - 1);
        assert_eq!(alone.told, None);
        alone.settle_told(T0 + 2 * MIN + DAY);
        assert_eq!(alone.told, Some(alone.all_there_is()));
        let all = &mut [&mut a, &mut new, &mut other];
        settle(&c, &mut route, all, T0 + 3 * MIN, 3);
        assert_eq!(new.other_devices().len(), 2);
        assert_eq!(news_of(&new, T0 + HOUR), NO_NEWS);
        assert_eq!(news_of(&other, T0 + HOUR), NO_NEWS);
    }

    // The first device's own records are still on their way up when the second one reads.
    #[test]
    fn the_device_that_let_this_one_in_is_no_news_however_late_its_records_come() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0);
        let mut new = let_in(&c, &mut a, "new", T0 + MIN);
        route.sync(&c, &mut new, T0 + 2 * MIN);
        assert_eq!(news_of(&new, T0 + 2 * MIN), NO_NEWS);
        settle(&c, &mut route, &mut [&mut a, &mut new], T0 + 3 * MIN, 3);
        assert_eq!(new.devices(T0 + HOUR).len(), 2);
        assert_eq!(news_of(&new, T0 + HOUR), NO_NEWS);
        // One let in after that is news.
        let mut later = let_in(&c, &mut a, "later", T0 + HOUR);
        let all = &mut [&mut a, &mut new, &mut later];
        settle(&c, &mut route, all, T0 + HOUR, 3);
        assert_eq!(news_of(&new, T0 + 2 * HOUR), (false, vec!["later".into()]));
    }

    // The answer to a notice isn't the making of what it is about, whatever a record says.
    #[test]
    fn only_what_was_made_here_is_said_to_be() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route).to_vec();
        let phrase = DeviceKey::generate(&c);
        all[0].set_recovery(&phrase, &hash("r"), T0 + HOUR);
        let new = let_in(&c, &mut all[0], "new", T0 + HOUR);
        all.push(new);
        sync_all(&c, &mut route, &mut all, T0 + HOUR);
        let now = T0 + 2 * HOUR;
        // Both are said to be b's work, whose user knows of them and was told by a welcome too.
        let b = &mut all[1];
        assert!(b.tell_phrase(&b64(&phrase.public)));
        assert!(b.tell_devices(&["new".to_string()]));
        b.vouched.insert("new".into());
        let at = Stamp::new(now, 0, "b");
        let key = json!(b64(&phrase.public));
        let (id, kind) = (RECOVERY_RECORD, Kind::Recovery);
        b.records
            .set(id, kind, RECOVERY_PUBLIC_KEY, key, at.clone());
        b.records
            .set("new", Kind::Device, DEVICE_LET_IN_BY, json!("b"), at);
        let added = |e: &Engine| {
            let mut devices = e.devices(now + HOUR).into_iter();
            devices.find(|d| d.id == "new").unwrap().added.by
        };
        assert_eq!(b.phrase_info(now + HOUR).unwrap().came.by, Maker::Unknown);
        assert_eq!(added(b), Maker::Unknown);
        // The one that made and let them in still knows after a restart.
        let a = reloaded(&all[0]);
        assert_eq!(a.phrase_info(now).unwrap().came.by, Maker::ThisDevice);
        assert_eq!(added(&a), Maker::ThisDevice);
    }

    #[test]
    fn a_device_that_does_not_say_when_it_came_is_last() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route);
        let b = &mut all[1];
        for (id, at) in [
            ("1", None),
            ("2", Some(T0 + 2 * HOUR)),
            ("3", Some(T0 + HOUR)),
        ] {
            let key = json!(b64(&DeviceKey::generate(&c).public));
            let stamp = Stamp::new(T0 + HOUR, 0, "a");
            b.records
                .set(id, Kind::Device, DEVICE_PUBLIC_KEY, key, stamp);
            if let Some(at) = at {
                let stamp = Stamp::new(at, 0, "a");
                b.records
                    .set(id, Kind::Device, DEVICE_LET_IN_BY, json!("a"), stamp);
            }
        }
        let expected = ["3", "2", "1"].map(str::to_string).to_vec();
        assert_eq!(news_of(b, T0 + 3 * HOUR), (false, expected));
    }

    // Who let a device in: its name as a typed one is cleaned, gone once it was removed, and never
    // the name of a record of another kind.
    #[test]
    fn a_makers_name_is_cleaned_and_says_whether_it_is_still_there() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route).to_vec();
        let new = let_in(&c, &mut all[2], "new", T0 + HOUR);
        all.push(new);
        sync_all(&c, &mut route, &mut all, T0 + HOUR);
        let now = T0 + 2 * HOUR;
        let by = |e: &Engine| e.news(now).devices[0].added.by.clone();
        let b = &mut all[1];
        let name = |name: &str, here| Maker::Device {
            name: name.to_string(),
            here,
        };
        assert_eq!(by(b), name("c's device", true));
        b.edit("c", Kind::Device, DEVICE_NAME, json!("  Pixel\n9 "), now);
        assert_eq!(by(b), name("Pixel 9", true));
        b.edit("c", Kind::Device, DEVICE_NAME, json!("\n"), now);
        assert_eq!(by(b), Maker::Unknown);
        b.edit("c", Kind::Device, DEVICE_NAME, json!("Pixel"), now);
        b.delete("c", Kind::Device, now);
        assert_eq!(by(b), name("Pixel", false));
        let folder = json!("folder");
        b.edit("folder", Kind::Setting, DEVICE_NAME, folder.clone(), now);
        b.edit("new", Kind::Device, DEVICE_LET_IN_BY, folder, now);
        assert_eq!(by(b), Maker::Unknown);
        // Nor is a record that isn't a device's a new device.
        assert_eq!(news_of(b, now).1, ["new"]);
        // A clock a little ahead still says when.
        let at = now + clock::MAX_AHEAD_MILLIS;
        let stamp = Stamp::new(at, 0, "c");
        b.records
            .set("new", Kind::Device, DEVICE_LET_IN_BY, json!("c"), stamp);
        assert_eq!(b.news(now).devices[0].added.at, Some(at));
    }

    #[test]
    fn a_device_out_of_the_group_has_no_news() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut all = three_told(&c, &mut route).to_vec();
        let new = let_in(&c, &mut all[0], "new", T0 + HOUR);
        all.push(new);
        sync_all(&c, &mut route, &mut all, T0 + HOUR);
        let (now, of_new) = (T0 + 2 * HOUR, (false, vec!["new".to_string()]));
        assert_eq!(news_of(&all[1], now), of_new);
        all[1].leave(now);
        assert_eq!(news_of(&all[1], now), NO_NEWS);
        assert_eq!(news_of(&all[2], now), of_new);
        all[2].delete("c", Kind::Device, now);
        assert!(all[2].is_removed());
        assert_eq!(news_of(&all[2], now), NO_NEWS);
    }

    /// A key file of epoch `keys.epoch` by `lost`, sealed to it alone, that calls its key by the
    /// id of `named`.
    fn named_after(
        c: &FakeCrypto,
        before: &EpochKeys,
        keys: EpochKeys,
        named: &EpochKeys,
        lost: &Engine,
    ) -> Vec<u8> {
        let keys = EpochKeys {
            id: named.id,
            ..keys
        };
        let by = lost.device_key();
        keys::key_file_v4(c, before, &keys, by, &[by.public], 0)
    }

    // Each device would go on with a key that is over, and refuse what the others write with it.
    #[test]
    fn an_epoch_named_after_an_older_key_doesnt_stop_the_group_unseen() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let one = group(&c);
        let theirs = named_after(&c, &one, EpochKeys::generate(&c, 2), &one, &lost);
        route.put("theirs", theirs);
        for e in [&mut a, &mut b] {
            let read = route.read(&c, e, T0 + HOUR);
            assert!(read.contains(&Received::Removed), "{read:?}");
            assert!(e.is_left_out(T0 + HOUR));
        }
    }

    // The refused key file has the id of a key the group goes by, which a device that lets
    // another in gave it already.
    #[test]
    fn a_refused_key_file_named_after_a_newer_key_starts_no_uploads_without_end() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        for (hour, name) in [(1, "x"), (2, "y")] {
            let at = T0 + hour * HOUR;
            let mut gone = let_in(&c, &mut a, name, at);
            settle(&c, &mut route, &mut [&mut a, &mut gone, &mut b], at, 2);
            a.remove(name, at + 10 * MIN);
            settle(
                &c,
                &mut route,
                &mut [&mut a, &mut b, &mut lost],
                at + 10 * MIN,
                2,
            );
        }
        let three = a.current_keys().clone();
        assert_eq!(three.epoch, 3);
        let two = EpochKeys::generate(&c, 2);
        route.put("theirs", named_after(&c, &group(&c), two, &three, &lost));
        let at = T0 + 3 * HOUR;
        settle(&c, &mut route, &mut [&mut a, &mut b], at, 2);
        a.remove("lost", at + MIN);
        settle(&c, &mut route, &mut [&mut a, &mut b], at + MIN, 2);
        let mut new = let_in(&c, &mut a, "new", at + 20 * MIN);
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut new, &mut b],
            at + 20 * MIN,
            2,
        );
        assert_eq!(new.current_keys(), a.current_keys());
        assert_eq!(b.current_keys(), a.current_keys());
    }

    /// The public keys of `of`.
    fn keys_of(of: &[&Engine]) -> Vec<Key> {
        of.iter().map(|e| e.device_key().public).collect()
    }

    // The device that let one in seals it keys of its own, which no key file started for the
    // others, and starts an epoch on them that goes to everybody.
    #[test]
    fn a_device_let_in_by_a_stolen_one_comes_back_to_the_group_after_the_removal() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut lost] = synced(&c, &mut route, ["a", "b", "lost"]);
        let mut n = let_in(&c, &mut lost, "n", T0 + HOUR);
        let all = &mut [&mut n, &mut lost, &mut a, &mut b];
        settle(&c, &mut route, all, T0 + HOUR, 3);
        let [two, three, four] = [2, 3, 4].map(|epoch| EpochKeys::generate(&c, epoch));
        let (by, to_n) = (lost.device_key(), keys_of(&[&n]));
        let everybody = keys_of(&[&a, &b, &n, &lost]);
        let on = [group(&c), two.clone(), three.clone()];
        let theirs = [(&two, &to_n), (&three, &to_n), (&four, &everybody)];
        for (before, (keys, to)) in on.iter().zip(theirs) {
            let name = format!("theirs-{}", keys.epoch);
            route.put(
                &name,
                keys::key_file_v4(&c, before, keys, by, to, route.cursor),
            );
        }
        // The removal is on the route before the device reads any of it.
        a.remove("lost", T0 + DAY);
        route.sync(&c, &mut a, T0 + DAY);
        let all = &mut [&mut n, &mut b, &mut a];
        settle(&c, &mut route, all, T0 + DAY, 5);
        assert_eq!(b.current_keys(), a.current_keys());
        assert_eq!(n.current_keys(), a.current_keys());
        assert!(!n.devices(T0 + DAY + HOUR).iter().any(|d| d.id == "lost"));
    }

    // One device has a key that all refuse, so only it can tell what the first of two key files
    // for the next epoch rests on.
    #[test]
    fn a_key_sent_first_on_a_refused_key_still_counts_on_the_groups_own() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut lost, _x] = synced(&c, &mut route, ["a", "b", "lost", "x"]);
        a.remove("x", T0 + HOUR);
        let all = &mut [&mut a, &mut b, &mut lost];
        settle(&c, &mut route, all, T0 + HOUR, 3);
        let two = a.current_keys().clone();
        assert_eq!(two.epoch, 2);
        let (refused, three) = (EpochKeys::generate(&c, 2), EpochKeys::generate(&c, 3));
        let by = lost.device_key();
        let mut made_up = keys_of(&[&lost, &b]);
        made_up.push([77; 32]);
        let everybody = keys_of(&[&a, &b, &lost]);
        let at = route.cursor;
        for (name, before, keys, to) in [
            ("refused", &group(&c), &refused, &made_up),
            ("on-refused", &refused, &three, &everybody),
            ("on-ours", &two, &three, &everybody),
        ] {
            route.put(name, keys::key_file_v4(&c, before, keys, by, to, at));
        }
        for e in [&mut a, &mut b] {
            route.sync(&c, e, T0 + DAY);
            assert_eq!(e.current_keys(), &three);
        }
        a.remove("lost", T0 + DAY + MIN);
        let all = &mut [&mut a, &mut b];
        settle(&c, &mut route, all, T0 + DAY + MIN, 5);
        assert_eq!(b.current_keys(), a.current_keys());
        assert!(!b.devices(T0 + DAY + HOUR).iter().any(|d| d.id == "lost"));
    }

    // The device that starts an epoch stops right after its key file, and never tells that it
    // began.
    #[test]
    fn a_device_let_in_as_an_epoch_began_gets_its_key_though_nobody_tells_of_it() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut d, _x] = synced(&c, &mut route, ["a", "b", "d", "x"]);
        let mut new = let_in(&c, &mut a, "new", T0 + HOUR);
        // b hasn't read of the new device.
        b.remove("x", T0 + HOUR);
        route.read(&c, &mut b, T0 + HOUR);
        let key_file = b.next_upload(&c, T0 + HOUR).unwrap();
        assert_eq!(key_file.kind, UploadKind::Keys);
        route.put(&key_file.name, key_file.bytes);
        drop(b);
        // Not at once: the new device may just have been removed, and the record still to come.
        for e in [&mut a, &mut d, &mut new] {
            route.sync(&c, e, T0 + HOUR + MIN);
        }
        assert!(new.keys.lacking().is_some());
        let all = &mut [&mut a, &mut d, &mut new];
        settle(&c, &mut route, all, T0 + 2 * HOUR, 4);
        assert!(new.keys.lacking().is_none());
        assert_eq!(new.current_keys(), a.current_keys());
        assert_eq!(d.current_keys(), a.current_keys());
    }

    // The one that let them in is still to send its first files, and what they know of the group
    // is each other at most.
    #[test]
    fn a_device_let_in_starts_no_epoch_before_it_knows_who_let_it_in() {
        let c = FakeCrypto::default();
        for others in [&["n1"][..], &["n1", "n2"]] {
            let mut route = Route::default();
            let mut a = registered(&c, "a", T0);
            let mut new: Vec<Engine> = others
                .iter()
                .map(|name| let_in(&c, &mut a, name, T0))
                .collect();
            let mut each: Vec<&mut Engine> = new.iter_mut().collect();
            settle(&c, &mut route, &mut each, T0 + MIN, 4);
            assert!(each.iter().all(|e| e.current_keys().epoch == 1));
            let read = route.read(&c, &mut a, T0 + 2 * HOUR);
            assert!(!read.contains(&Received::Removed), "{read:?}");
            settle(&c, &mut route, &mut [&mut a], T0 + 2 * HOUR, 1);
            settle(&c, &mut route, &mut each, T0 + 3 * HOUR, 2);
            settle(&c, &mut route, &mut [&mut a], T0 + 4 * HOUR, 1);
            for e in each {
                assert_eq!(e.current_keys(), a.current_keys());
                assert_eq!(a.remaining_devices().len(), others.len() + 1);
            }
        }
    }

    // The key in use is from a device whose record is still to come.
    #[test]
    fn a_device_that_knows_only_itself_leaves_the_others_in_the_group() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, _x] = synced(&c, &mut route, ["a", "b", "x"]);
        a.remove("x", T0 + HOUR);
        route.read(&c, &mut a, T0 + HOUR);
        let key_file = a.next_upload(&c, T0 + HOUR).unwrap();
        a.uploaded(route.put(&key_file.name, key_file.bytes));
        // The new device's welcome is from b, which hasn't told the group of it.
        route.read(&c, &mut b, T0 + HOUR);
        let mut new = let_in(&c, &mut b, "new", T0 + HOUR);
        route.files.retain(|(_, bytes)| keys::is_key_file(bytes));
        settle(&c, &mut route, &mut [&mut new], T0 + HOUR, 6);
        assert_eq!(new.current_keys().epoch, 2);
        settle(&c, &mut route, &mut [&mut b, &mut a, &mut new], T0 + DAY, 5);
        assert_eq!(new.remaining_devices().len(), 3);
        for e in [&a, &b] {
            assert!(!e.is_removed() && e.keys.lacking().is_none());
            assert_eq!(e.current_keys(), new.current_keys());
        }
    }

    // b and d both start an epoch. b's snapshot is under the key that d's replaces, which the
    // device that a let in meanwhile never gets.
    #[test]
    fn a_device_let_in_as_two_start_an_epoch_gets_what_the_group_has() {
        let c = FakeCrypto::default();
        for d_reads_first in [false, true] {
            let mut route = Route::default();
            let [mut a, mut b, mut d, _x] = synced(&c, &mut route, ["a", "b", "d", "x"]);
            a.edit("e0", Kind::Setting, "value", json!(1), T0 + HOUR);
            let all = &mut [&mut a, &mut b, &mut d];
            settle(&c, &mut route, all, T0 + HOUR, 1);
            let mut new = let_in(&c, &mut a, "new", T0 + 2 * HOUR);
            for e in [&mut b, &mut d] {
                e.remove("x", T0 + 2 * HOUR);
                route.read(&c, e, T0 + 2 * HOUR);
            }
            if d_reads_first {
                // Its own epoch's snapshot says no more than b's.
                d.edit("e1", Kind::Setting, "value", json!(1), T0 + 2 * HOUR);
            }
            route.write(&c, &mut b, T0 + 2 * HOUR);
            route.write(&c, &mut d, T0 + 2 * HOUR);
            for i in 0..80 {
                for e in [&mut a, &mut b, &mut d, &mut new] {
                    route.sync(&c, e, T0 + 3 * HOUR + i * HOUR);
                }
            }
            assert_eq!(new.current_keys(), a.current_keys());
            assert_eq!(
                new.records().records().count(),
                a.records().records().count()
            );
            assert!(new.records().get("e0").is_some(), "{d_reads_first}");
        }
    }

    // Another key of the stolen device's passes for b's where b's own wasn't read first. That it
    // went to that key says nothing once the epoch it first did is the removed device's.
    #[test]
    fn no_epoch_after_a_removal_goes_to_a_key_that_only_the_removed_device_vouched_for() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut lost, _x] = synced(&c, &mut route, ["a", "lost", "x"]);
        let mut b = let_in(&c, &mut lost, "b", T0 + HOUR);
        let theirs = DeviceKey::generate(&c);
        let one = group(&c);
        let swapped = fields_at(
            T0 + HOUR,
            &[(
                "b",
                Kind::Device,
                DEVICE_PUBLIC_KEY,
                json!(b64(&theirs.public)),
            )],
        );
        route.put("swapped", change_from_lost(&c, &one, T0 + HOUR, swapped));
        route.read(&c, &mut a, T0 + HOUR);
        assert_eq!(a.device_keys["b"], b64(&theirs.public));
        settle(&c, &mut route, &mut [&mut lost, &mut b], T0 + HOUR, 2);
        // The stolen device starts an epoch for it.
        let two = EpochKeys::generate(&c, 2);
        let mut to = keys_of(&[&a, &b, &lost]);
        to.push(theirs.public);
        let by = lost.device_key();
        let file = keys::key_file_v4(&c, &one, &two, by, &to, route.cursor);
        route.put("two", file);
        settle(&c, &mut route, &mut [&mut a], T0 + 2 * HOUR, 3);
        assert_eq!(a.current_keys(), &two);
        // An epoch of its own goes on from there.
        a.remove("x", T0 + 3 * HOUR);
        settle(&c, &mut route, &mut [&mut a], T0 + 3 * HOUR, 2);
        assert_eq!(epoch_of(&a), 3);
        a.remove("lost", T0 + 4 * HOUR);
        settle(&c, &mut route, &mut [&mut a], T0 + 4 * HOUR, 2);
        assert_eq!(epoch_of(&a), 4);
        assert!(!opens_current(&c, &route, &theirs, &a));
    }

    #[test]
    fn a_device_whose_key_was_written_over_keeps_getting_the_phrases_epochs() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut lost, _x, _y] = synced(&c, &mut route, ["a", "b", "lost", "x", "y"]);
        // Epoch 2 is from the phrase that a makes.
        let phrase = DeviceKey::generate(&c);
        a.set_recovery(&phrase, &hash("r"), T0 + HOUR);
        let all = &mut [&mut a, &mut b, &mut lost];
        settle(&c, &mut route, all, T0 + HOUR, 3);
        assert_eq!(a.keys.current().writer, Some(phrase.public));
        // With the last stamp there is, so that b can't put it right.
        let mut swapped = RecordSet::new();
        let last = Stamp::new(u64::MAX, u32::MAX, "lost");
        let theirs = json!(b64(&DeviceKey::generate(&c).public));
        swapped.set("b", Kind::Device, DEVICE_PUBLIC_KEY, theirs, last);
        let now = T0 + 2 * HOUR;
        route.put(
            "swapped",
            change_from_lost(&c, a.current_keys(), now, swapped),
        );
        settle(&c, &mut route, &mut [&mut a, &mut b], now, 2);
        // It has left: the epoch that follows goes to those who stay.
        lost.leave(T0 + 3 * HOUR);
        route.sync(&c, &mut lost, T0 + 3 * HOUR);
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 3 * HOUR, 3);
        assert_eq!(epoch_of(&a), 3);
        assert!(!b.is_removed() && b.keys.lacking().is_none());
        assert_eq!(b.current_keys(), a.current_keys());
    }

    /// The hash of the token that [`let_in`] gives a device.
    fn let_in_hash(c: &FakeCrypto) -> String {
        super::super::store::token_hash(c, &[7; 32])
    }

    /// `a` first reads of "b" what the stolen device wrote into its record, `at` being the stamp.
    fn read_with_theirs_as_bs_token(c: &FakeCrypto, route: &mut Route, at: Stamp) -> [Engine; 3] {
        let [a, mut lost, _x] = synced(c, route, ["a", "lost", "x"]);
        let mut b = let_in(c, &mut lost, "b", T0 + HOUR);
        b.keep_token_hash(&let_in_hash(c), T0 + HOUR);
        let mut records = RecordSet::new();
        let theirs = json!(hash("theirs"));
        records.set("b", Kind::Device, DEVICE_TOKEN_HASH, theirs, at);
        route.put("theirs", change_from_lost(c, &group(c), T0 + HOUR, records));
        [a, b, lost]
    }

    #[test]
    fn a_device_whose_token_hash_was_written_over_keeps_its_token() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let at = Stamp::new(T0 + HOUR, 0, "lost");
        let [mut a, mut b, mut lost] = read_with_theirs_as_bs_token(&c, &mut route, at);
        route.read(&c, &mut a, T0 + HOUR);
        settle(&c, &mut route, &mut [&mut lost], T0 + HOUR, 1);
        // b puts its own hash back.
        route.read(&c, &mut b, T0 + HOUR);
        let own = let_in_hash(&c);
        b.keep_token_hash(&own, T0 + HOUR);
        settle(&c, &mut route, &mut [&mut b, &mut a], T0 + HOUR, 3);
        a.remove("lost", T0 + 2 * HOUR);
        settle(&c, &mut route, &mut [&mut a], T0 + 2 * HOUR, 1);
        let kept = a.tokens_to_keep(T0 + 2 * HOUR).unwrap();
        assert!(kept.contains(&own), "{kept:?}");
        // Either may be b's: which one is, may be known in a day.
        a.tokens_kept(None, T0 + 2 * HOUR);
        assert_eq!(a.tokens_to_keep(T0 + DAY), None);
        assert!(a.tokens_to_keep(T0 + 2 * HOUR + DAY).is_some());
        // Not one that is known from before, or from the device that let it in.
        let mut known = a.clone();
        known.vouched.insert("b".into());
        let kept = known.tokens_to_keep(T0 + 2 * HOUR + DAY).unwrap();
        assert!(!kept.contains(&own), "{kept:?}");
    }

    #[test]
    fn a_device_that_knows_only_a_made_up_token_hash_takes_no_tokens_off() {
        let c = FakeCrypto::default();
        let last = Stamp::new(u64::MAX, u32::MAX, "lost");
        for known_before in [false, true] {
            let mut route = Route::default();
            let [mut a, mut b, mut lost] =
                read_with_theirs_as_bs_token(&c, &mut route, last.clone());
            if known_before {
                route.files.retain(|(e, _)| e.name != "theirs");
                let all = &mut [&mut lost, &mut b, &mut a];
                settle(&c, &mut route, all, T0 + HOUR, 1);
                let mut records = RecordSet::new();
                let theirs = json!(hash("theirs"));
                records.set("b", Kind::Device, DEVICE_TOKEN_HASH, theirs, last.clone());
                let bytes = change_from_lost(&c, &group(&c), T0 + 90 * MIN, records);
                route.put("later", bytes);
            }
            let all = &mut [&mut a, &mut lost, &mut b];
            settle(&c, &mut route, all, T0 + 100 * MIN, 2);
            a.remove("lost", T0 + 2 * HOUR);
            settle(&c, &mut route, &mut [&mut a], T0 + 2 * HOUR, 1);
            let kept = a.tokens_to_keep(T0 + 2 * HOUR);
            let group = [hash("a"), let_in_hash(&c), hash("x")];
            let group = known_before.then(|| BTreeSet::from(group));
            assert_eq!(kept.map(BTreeSet::from_iter), group);
            // b knows its own.
            settle(&c, &mut route, &mut [&mut b], T0 + 2 * HOUR, 1);
            let kept = b.tokens_to_keep(T0 + 2 * HOUR).unwrap();
            assert!(kept.contains(&let_in_hash(&c)) && !kept.contains(&hash("theirs")));
        }
    }

    // It is in the group with the welcome, whether or not the other ever hears that it read it.
    #[test]
    fn a_device_let_in_as_the_other_quits_is_in_the_group() {
        let c = FakeCrypto::default();
        for epoch_first in [false, true] {
            let mut route = Route::default();
            let [mut a, mut b, _x] = synced(&c, &mut route, ["a", "b", "x"]);
            let key = DeviceKey::generate(&c);
            let by = Some(a.device_key().public);
            let given = a.give_keys(&key.public);
            let mut new = Engine::welcomed("new", key.clone(), given, by).unwrap();
            new.take_known_devices(&a.known_devices(8, T0 + HOUR));
            new.register("Phone", "android", &hash("new"), T0 + HOUR);
            a.welcoming(&c, &hello("new", &key));
            assert!(a.is_letting_in());
            // Not before it is known to be in, or this device is back.
            settle(&c, &mut route, &mut [&mut a], T0 + HOUR, 1);
            assert_eq!(a.other_devices().len(), 2);
            let mut a = restarted(&a);
            if epoch_first {
                // b starts an epoch before it knows of the new device.
                b.remove("x", T0 + HOUR);
                settle(&c, &mut route, &mut [&mut b], T0 + HOUR, 1);
            }
            let all = &mut [&mut new, &mut a, &mut b];
            settle(&c, &mut route, all, T0 + 2 * HOUR, 4);
            for e in [&a, &b] {
                assert_eq!(e.current_keys(), new.current_keys(), "{epoch_first}");
                assert!(e.is_member("new"));
            }
            let there = a.devices(T0 + 3 * HOUR);
            let came = there.iter().find(|d| d.id == "new").unwrap();
            assert_eq!(came.added.by, Maker::ThisDevice);
            let news = news_of(&a, T0 + 3 * HOUR).1;
            assert!(!news.contains(&"new".to_string()), "{news:?}");
            assert_eq!(restarted(&a).quit_letting_in, []);
        }
    }

    #[test]
    fn who_was_being_let_in_is_saved_and_state_from_before_loads() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        a.welcoming(&c, &hello("new", &DeviceKey::generate(&c)));
        let new: Vec<Admitted> = a.letting_in.iter().cloned().collect();
        assert_eq!(new.len(), 1);
        assert_eq!(restarted(&a).quit_letting_in, new);
        assert_eq!(restarted(&restarted(&a)).quit_letting_in, new);
        let saved: Value = serde_json::from_str(&a.save()).unwrap();
        let load =
            |saved: &Value| Engine::load(&saved.to_string(), a.device_key().clone(), a.all_keys());
        for field in [
            "device",
            "name",
            "platform",
            "public_key",
            "token_hash",
            "reads",
        ] {
            let mut bad = saved.clone();
            bad["letting_in"][0][field] = json!([1]);
            assert!(load(&bad).is_err(), "{field}");
        }
        let mut old = saved.clone();
        old["letting_in"] = old["letting_in"][0].take();
        assert_eq!(load(&old).unwrap().quit_letting_in, new);
        old["letting_in"]["reads"] = Value::Null;
        assert_eq!(load(&old).unwrap().quit_letting_in[0].reads, None);
        old.as_object_mut().unwrap().remove("letting_in");
        assert_eq!(load(&old).unwrap().quit_letting_in, []);
        // One before it has read the group again after quitting as it let another one in.
        let mut back = restarted(&a);
        back.welcoming(&c, &hello("other", &DeviceKey::generate(&c)));
        let both = restarted(&back).quit_letting_in;
        let names: Vec<&str> = both.iter().map(|new| new.device.as_str()).collect();
        assert_eq!(names, ["new", "other"]);
        a.welcomed_nobody();
        assert!(!a.is_letting_in());
        assert_eq!(restarted(&a).quit_letting_in, []);
    }

    #[test]
    fn a_device_that_may_be_in_keeps_what_its_own_record_says() {
        let c = FakeCrypto::default();
        for gone in ["", "left", "removed"] {
            let mut route = Route::default();
            let [mut a, mut b] = synced(&c, &mut route, ["a", "b"]);
            a.welcoming(&c, &hello("new", &DeviceKey::generate(&c)));
            let new = a.letting_in.take().unwrap();
            a.admitted(new.clone(), T0 + HOUR);
            a.edit("new", Kind::Device, DEVICE_NAME, json!("Mine"), T0 + HOUR);
            a.edit("new", Kind::Device, DEVICE_READS, json!(9), T0 + HOUR);
            match gone {
                "left" => {
                    a.edit("new", Kind::Device, DEVICE_LEFT, json!(true), T0 + HOUR);
                }
                "removed" => {
                    settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 2);
                    b.remove("new", T0 + HOUR);
                    settle(&c, &mut route, &mut [&mut b, &mut a], T0 + HOUR, 1);
                }
                _ => {}
            }
            let before = a.records().get("new").cloned();
            a.may_be_in(new, T0 + 2 * HOUR);
            let after = a.records().get("new").cloned();
            if !gone.is_empty() {
                assert_eq!(before, after, "{gone}");
            }
            let r = after.unwrap();
            assert_eq!(r.text(DEVICE_NAME).unwrap_or("Mine"), "Mine");
            assert_eq!(r.value(DEVICE_READS).unwrap_or(&json!(9)), &json!(9));
            let there = a.other_devices().contains("new");
            assert_eq!(there, gone.is_empty(), "{gone}");
        }
    }

    /// `a` removes "lost", which gets rid of the key file before `b` reads it and hands `b` one of
    /// its own in its place; then puts a's back after it if `reordered`.
    fn split_by_deleting(c: &FakeCrypto, route: &mut Route, reordered: bool) -> [Engine; 2] {
        let [mut a, mut b, lost] = synced(c, route, ["a", "b", "lost"]);
        a.remove("lost", T0 + HOUR);
        route.sync(c, &mut a, T0 + HOUR);
        let is_new = |(_, bytes): &&(FileEntry, Vec<u8>)| keys::is_key_file(bytes);
        let (entry, theirs) = route.files.iter().find(is_new).cloned().unwrap();
        let after: Vec<_> = route.files.clone();
        route.files.retain(|(e, _)| e.cursor < entry.cursor);
        let to = [&b, &lost].map(|e| e.device_key().public);
        let next = EpochKeys::derive(c, 2, [0; 32]);
        let by = lost.device_key();
        let bytes = keys::key_file_v4(c, &group(c), &next, by, &to, entry.cursor);
        route.put("their-own", bytes);
        if reordered {
            route.put("put-back", theirs);
        }
        for (e, bytes) in after.into_iter().filter(|(e, _)| e.cursor > entry.cursor) {
            route.put(&e.name, bytes);
        }
        route.sync(c, &mut b, T0 + HOUR);
        assert_ne!(a.current_keys(), b.current_keys());
        [a, b]
    }

    #[test]
    fn a_device_that_others_files_never_open_for_is_told() {
        let c = FakeCrypto::default();
        for reordered in [false, true] {
            let mut route = Route::default();
            let [mut a, mut b] = split_by_deleting(&c, &mut route, reordered);
            let mut told = None;
            for day in 1..14 {
                let now = T0 + HOUR + day * DAY;
                for e in [&mut a, &mut b] {
                    e.edit("x", Kind::Setting, "value", json!(day), now);
                    route.sync(&c, e, now);
                }
                b = restarted(&b);
                if a.is_left_out(now) || b.is_left_out(now) {
                    told = Some(day);
                    break;
                }
            }
            assert!(told.is_some_and(|day| (8..=11).contains(&day)), "{told:?}");
        }
    }

    #[test]
    fn a_file_that_doesnt_open_now_and_then_leaves_nobody_out() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b] = synced(&c, &mut route, ["a", "b"]);
        let other = EpochKeys::derive(&c, 1, [9; 32]);
        for day in 0..30 {
            let now = T0 + HOUR + day * DAY;
            if day % 5 == 0 {
                let records = RecordSet::new();
                let bytes = change_from_lost(&c, &other, now, records);
                route.put(&format!("damaged {day}"), bytes);
            }
            for tries in 0..4 {
                settle(&c, &mut route, &mut [&mut a, &mut b], now + tries * MIN, 1);
            }
            assert!(!a.is_left_out(now) && !b.is_left_out(now), "{day}");
            assert!(day < 5 || a.strange.is_some());
        }
        // Nor is one that is read again and again.
        let line = a.strange;
        a.reread();
        for tries in 0..4 {
            settle(
                &c,
                &mut route,
                &mut [&mut a],
                T0 + 31 * DAY + tries * MIN,
                1,
            );
        }
        assert_eq!(a.strange, line);
    }

    #[test]
    fn files_that_dont_open_are_forgotten_with_a_new_key_or_route() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, _x] = synced(&c, &mut route, ["a", "b", "x"]);
        a.strange_file(1000, T0);
        a.strange_file(1001, T0 + 4 * DAY);
        a.strange_file(1002, T0 + 8 * DAY);
        assert!(a.is_left_out(T0 + 8 * DAY));
        let mut lost_route = a.clone();
        lost_route.route_lost();
        assert!(!lost_route.is_left_out(T0 + 8 * DAY));
        b.remove("x", T0 + 8 * DAY);
        settle(&c, &mut route, &mut [&mut b, &mut a], T0 + 8 * DAY, 1);
        assert_eq!(a.current_keys(), b.current_keys());
        assert!(!a.is_left_out(T0 + 8 * DAY));
        // State from before it was kept, and broken state.
        let mut saved: Value = serde_json::from_str(&a.save()).unwrap();
        let load =
            |saved: &Value| Engine::load(&saved.to_string(), a.device_key().clone(), a.all_keys());
        saved.as_object_mut().unwrap().remove("strange");
        assert_eq!(load(&saved).unwrap().strange, None);
        saved["strange"] = json!([1, "2", 3]);
        assert!(load(&saved).is_err());
    }

    /// Devices of a group whose key files are of version 5 from the first, each knowing the others.
    fn firm<const N: usize>(c: &FakeCrypto, route: &mut Route, names: [&str; N]) -> [Engine; N] {
        let mut all = names.map(|name| {
            let mut e = Engine::new(name, DeviceKey::generate(c), group(c));
            e.register(&format!("{name}'s device"), "macos", &hash(name), T0);
            e
        });
        let mut each: Vec<&mut Engine> = all.iter_mut().collect();
        settle(c, route, &mut each, T0, 2);
        all
    }

    /// "lost" starts the epoch after `before` for `to`, with a key file that gives `cheated`
    /// another key, and tells of it as an honest device would.
    fn cheat(
        c: &FakeCrypto,
        route: &mut Route,
        (before, lost): (&EpochKeys, &Engine),
        to: &[Key],
        cheated: &[Key],
        at: u64,
    ) -> EpochKeys {
        let keys = EpochKeys::generate(c, before.epoch + 1);
        let other = EpochKeys::generate(c, keys.epoch);
        let by = lost.device_key();
        let bytes = keys::key_file_with(c, before, &keys, by, to, route.cursor, |header, to| {
            let keys = if cheated.contains(to) { &other } else { &keys };
            keys::entry_for(c, keys, header, to)
        });
        route.put(&format!("keys-{}", keys.epoch), bytes);
        let id = epoch_record_id(keys.epoch);
        let members = ["a", "b", "c", "lost"].map(member_field);
        let phrase = lost.recovery_key();
        let mut fields = epoch_fields(&id, &members, None);
        fields[4].3 = json!(phrase.map(|p| b64(&p)));
        let began = began_field(&keys.id);
        fields.push((&id, Kind::Epoch, &began, json!(true)));
        let change = change_from_lost(c, &keys, at, fields_at(at, &fields));
        route.put(&format!("records-{}", keys.epoch), change);
        keys
    }

    fn public_keys(devices: &[&Engine]) -> Vec<Key> {
        devices.iter().map(|e| e.device_key().public).collect()
    }

    /// Each of `devices` writes something that all of them then have, under one key.
    fn all_share(c: &FakeCrypto, route: &mut Route, devices: &mut [&mut Engine], now: u64) {
        let ids: Vec<String> = devices
            .iter()
            .map(|e| format!("{}-{now}", e.device()))
            .collect();
        for (e, id) in devices.iter_mut().zip(&ids) {
            e.edit(id, Kind::Bookmark, "title", json!("t"), now);
        }
        settle(c, route, devices, now, 2);
        let current = devices[0].current_keys().clone();
        for e in devices.iter() {
            assert_eq!(e.current_keys(), &current, "{}", e.device());
            assert!(!e.is_left_out(now) && !e.is_removed(), "{}", e.device());
            assert!(
                ids.iter().all(|id| title(e, id).is_some()),
                "{}",
                e.device()
            );
        }
    }

    #[test]
    fn a_key_file_that_cheats_a_device_doesnt_split_the_group() {
        let c = FakeCrypto::default();
        for victims in [vec!["b"], vec!["a", "b"]] {
            let mut route = Route::default();
            let [mut a, mut b, mut d, lost] = firm(&c, &mut route, ["a", "b", "c", "lost"]);
            let to = public_keys(&[&a, &b, &d, &lost]);
            let of = |name: &&str| to[if *name == "a" { 0 } else { 1 }];
            let cheated: Vec<Key> = victims.iter().map(of).collect();
            let at = T0 + HOUR;
            let two = cheat(&c, &mut route, (&group(&c), &lost), &to, &cheated, at);
            // It isn't taken for removed, and writes nothing until it has the key.
            assert!(!route.read(&c, &mut b, at).contains(&Received::Removed));
            b.edit("waits", Kind::Bookmark, "title", json!("t"), at);
            assert_eq!(route.write(&c, &mut b, at), []);
            assert_eq!(epoch_of(&b), 1);
            b = restarted(&b);
            assert!(b.lacks_a_key() && !b.is_left_out(at + KEY_WAIT_MILLIS));
            route.sync(&c, &mut d, at + MIN);
            assert_eq!(d.current_keys(), &two);
            all_share(&c, &mut route, &mut [&mut a, &mut b, &mut d], at + 2 * MIN);
            assert!(title(&a, "waits").is_some());
            // Given once, not at every check.
            let files = route.files.len();
            settle(
                &c,
                &mut route,
                &mut [&mut a, &mut b, &mut d],
                at + 30 * MIN,
                1,
            );
            let new = route.files[files.min(route.files.len())..].iter();
            assert_eq!(new.filter(|(_, bytes)| keys::is_key_file(bytes)).count(), 0);
            // Removed, the stolen device has nothing newer.
            a.remove("lost", at + HOUR);
            all_share(&c, &mut route, &mut [&mut a, &mut b, &mut d], at + HOUR);
            assert_eq!(epoch_of(&b), 3);
            assert!(!opens_current(&c, &route, lost.device_key(), &a));
        }
    }

    #[test]
    fn a_device_cheated_in_two_epochs_in_a_row_gets_both_keys() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut d, lost] = firm(&c, &mut route, ["a", "b", "c", "lost"]);
        let to = public_keys(&[&a, &b, &d, &lost]);
        let at = T0 + HOUR;
        let two = cheat(&c, &mut route, (&group(&c), &lost), &to, &to[1..2], at);
        cheat(&c, &mut route, (&two, &lost), &to, &to[1..2], at);
        route.sync(&c, &mut b, at);
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut d], at + MIN, 2);
        assert_eq!(epoch_of(&b), 3);
        all_share(&c, &mut route, &mut [&mut a, &mut b, &mut d], at + HOUR);
    }

    #[test]
    fn a_key_that_every_other_device_was_cheated_of_is_replaced() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, lost] = firm(&c, &mut route, ["a", "b", "lost"]);
        let to = public_keys(&[&a, &b, &lost]);
        let at = T0 + HOUR;
        let theirs = cheat(&c, &mut route, (&group(&c), &lost), &to, &to[..2], at);
        for e in [&mut a, &mut b] {
            assert!(!route.sync(&c, e, at).contains(&UploadKind::Keys));
            // Not while another device may still give it the key.
            assert!(!route.sync(&c, e, at + 9 * MIN).contains(&UploadKind::Keys));
        }
        // The user removes the stolen device meanwhile, on one that waits.
        a.remove("lost", at + 9 * MIN);
        a = restarted(&a);
        // One of them replaces it, once, and the group goes on without the stolen device.
        let kinds = route.sync(&c, &mut a, at + 11 * MIN);
        let keys = kinds.iter().filter(|k| **k == UploadKind::Keys);
        assert_eq!(keys.count(), 1, "{kinds:?}");
        assert!(!route
            .sync(&c, &mut b, at + 11 * MIN)
            .contains(&UploadKind::Keys));
        all_share(&c, &mut route, &mut [&mut a, &mut b], at + 12 * MIN);
        assert_ne!(a.current_keys(), &theirs);
        assert!(!opens_current(&c, &route, lost.device_key(), &a));
        assert!(!b.remaining_devices().iter().any(|(id, _)| id == "lost"));
    }

    #[test]
    fn a_device_with_a_key_goes_by_its_replacement_once_it_is_back() {
        // "c" got the key and wrote under it, then was off while the cheated ones replaced it.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut d, lost] = firm(&c, &mut route, ["a", "b", "c", "lost"]);
        let to = public_keys(&[&a, &b, &d, &lost]);
        let at = T0 + HOUR;
        let theirs = cheat(&c, &mut route, (&group(&c), &lost), &to, &to[..2], at);
        route.read(&c, &mut d, at);
        assert_eq!(d.current_keys(), &theirs);
        d.edit("offline", Kind::Bookmark, "title", json!("t"), at);
        for minutes in [0, 11] {
            route.sync(&c, &mut a, at + minutes * MIN);
            route.sync(&c, &mut b, at + minutes * MIN);
        }
        assert_ne!(a.current_keys(), &theirs);
        all_share(&c, &mut route, &mut [&mut d, &mut a, &mut b], at + 2 * HOUR);
        assert!(title(&a, "offline").is_some());
        assert_ne!(d.current_keys(), &theirs);
    }

    #[test]
    fn a_replacement_from_a_device_that_wasnt_cheated_counts_for_nobody_with_the_key() {
        // The stolen device cheats "b", then replaces its own key: "b" can't tell until it has the
        // key that it was cheated of.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut d, lost] = firm(&c, &mut route, ["a", "b", "c", "lost"]);
        let to = public_keys(&[&a, &b, &d, &lost]);
        let at = T0 + HOUR;
        let one = group(&c);
        let two = cheat(&c, &mut route, (&one, &lost), &to, &to[1..2], at);
        let other = EpochKeys::generate(&c, 2);
        let own = lost.device_key();
        let file = keys::key_file(&c, &one, &other, own, &to, route.cursor);
        route.put("other", file);
        route.read(&c, &mut b, at);
        assert_eq!(b.current_keys(), &other);
        b = restarted(&b);
        route.sync(&c, &mut a, at + MIN);
        assert_eq!(a.current_keys(), &two);
        all_share(&c, &mut route, &mut [&mut a, &mut b, &mut d], at + 2 * MIN);
        assert_eq!(b.current_keys(), &two);
    }

    #[test]
    fn a_cheated_device_leaves_without_writing_key_files() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, lost] = firm(&c, &mut route, ["a", "b", "lost"]);
        let to = public_keys(&[&a, &b, &lost]);
        cheat(
            &c,
            &mut route,
            (&group(&c), &lost),
            &to,
            &to[1..2],
            T0 + HOUR,
        );
        route.read(&c, &mut b, T0 + HOUR);
        b.leave(T0 + HOUR);
        // Route::write fails the test when one check uploads without end.
        assert!(!route
            .sync(&c, &mut b, T0 + HOUR)
            .contains(&UploadKind::Keys));
        // Nor once it would replace the key.
        assert!(!route
            .sync(&c, &mut b, T0 + HOUR + 20 * MIN)
            .contains(&UploadKind::Keys));
        // Given the key meanwhile, it tells the others.
        route.sync(&c, &mut a, T0 + HOUR + 21 * MIN);
        route.sync(&c, &mut b, T0 + HOUR + 22 * MIN);
        route.read(&c, &mut a, T0 + HOUR + 23 * MIN);
        assert!(a.records().get("b").is_some_and(|r| a.has_left(r)));
    }

    #[test]
    fn a_cheated_phrase_gets_the_key_from_the_others() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut d, mut lost] = firm(&c, &mut route, ["a", "b", "c", "lost"]);
        let phrase = DeviceKey::generate(&c);
        a.set_recovery(&phrase, &hash("phrase"), T0 + MIN);
        let all = &mut [&mut a, &mut b, &mut d, &mut lost];
        settle(&c, &mut route, all, T0 + MIN, 2);
        let before = a.current_keys().clone();
        assert!(opens_current(&c, &route, &phrase, &a));
        let mut to = public_keys(&[&a, &b, &d, &lost]);
        to.push(phrase.public);
        let at = T0 + HOUR;
        let three = cheat(&c, &mut route, (&before, &lost), &to, &to[4..], at);
        assert!(!keys_for(&c, &route, &phrase).contains(&three));
        route.sync(&c, &mut b, at);
        assert_eq!(b.current_keys(), &three);
        assert!(keys_for(&c, &route, &phrase).contains(&three));
    }

    #[test]
    fn the_first_key_file_of_version_5_in_an_epoch_stays() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut d, lost] = firm(&c, &mut route, ["a", "b", "c", "lost"]);
        a.remove("lost", T0 + HOUR);
        route.sync(&c, &mut a, T0 + HOUR);
        let two = a.current_keys().clone();
        // The stolen device tries every kind of file for the same epoch after it, the key itself
        // sent again among them, and the older version that a removed device could use before.
        let own = lost.device_key();
        let to = public_keys(&[&a, &b, &lost]);
        let theirs = EpochKeys::generate(&c, 2);
        let one = group(&c);
        route.put(
            "t5",
            keys::key_file(&c, &one, &theirs, own, &to, route.cursor),
        );
        route.put(
            "t4",
            keys::key_file_v4(&c, &one, &theirs, own, &to, route.cursor),
        );
        route.put("t3", keys::key_file_v3(&c, &one, &theirs, own, &to));
        route.put("t2", keys::legacy_key_file(&c, &one, &theirs, &to));
        settle(
            &c,
            &mut route,
            &mut [&mut b, &mut d, &mut a],
            T0 + HOUR + MIN,
            2,
        );
        assert_eq!(a.current_keys(), &two);
        all_share(&c, &mut route, &mut [&mut a, &mut b, &mut d], T0 + 2 * HOUR);
        assert_eq!(b.current_keys(), &two);
    }

    #[test]
    fn after_a_firm_key_no_older_key_file_starts_an_epoch() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, lost] = firm(&c, &mut route, ["a", "b", "lost"]);
        let to = public_keys(&[&a, &b, &lost]);
        let (one, two) = (group(&c), EpochKeys::generate(&c, 2));
        let by = lost.device_key();
        route.put(
            "v4",
            keys::key_file_v4(&c, &one, &two, by, &to, route.cursor),
        );
        route.put("v2", keys::legacy_key_file(&c, &one, &two, &to));
        all_share(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR);
        assert_eq!(epoch_of(&a), 1);
    }

    #[test]
    fn a_key_file_in_another_devices_name_is_followed_by_one_that_isnt() {
        // The stolen device names a device of the group as the writer, and leaves itself out: from
        // the file alone, nobody who was removed has the key.
        let c = FakeCrypto::default();
        for named in [0, 1] {
            let mut route = Route::default();
            let [mut a, mut b, _lost] = firm(&c, &mut route, ["a", "b", "lost"]);
            let to = public_keys(&[&a, &b]);
            let made_up = DeviceKey {
                public: to[named],
                private: DeviceKey::generate(&c).private,
            };
            let two = EpochKeys::generate(&c, 2);
            let bytes = keys::key_file(&c, &group(&c), &two, &made_up, &to, route.cursor);
            route.put("made-up", bytes);
            let at = T0 + HOUR;
            settle(&c, &mut route, &mut [&mut a, &mut b], at, 3);
            assert!(epoch_of(&a) > 2, "{named}");
            all_share(&c, &mut route, &mut [&mut a, &mut b], at + DAY);
            assert!(!a.keys.current().doubted);
        }
    }

    #[test]
    fn a_group_goes_over_once_every_device_reads_version_5() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut d] = synced(&c, &mut route, ["a", "b", "c"]);
        let phrase = DeviceKey::generate(&c);
        a.set_recovery(&phrase, &hash("phrase"), T0 + MIN);
        settle(&c, &mut route, &mut [&mut a, &mut b, &mut d], T0 + MIN, 2);
        assert_eq!((epoch_of(&a), a.keys.current().firm), (2, false));
        // Updated one after another, each going on from what the older version saved.
        let update = |e: &mut Engine| {
            let mut saved: Value = serde_json::from_str(&e.save()).unwrap();
            saved.as_object_mut().unwrap().remove("reads");
            let entries = saved["keys"]["known"].as_array_mut().unwrap();
            for entry in entries {
                for field in [
                    "firm",
                    "doubted",
                    "by",
                    "cheated",
                    "unchecked",
                    "names_us",
                    "given_to_us",
                ] {
                    entry.as_object_mut().unwrap().remove(field);
                }
            }
            let keys = e.all_keys();
            *e = Engine::load(&saved.to_string(), e.device_key().clone(), keys).unwrap();
        };
        let mut at = T0 + HOUR;
        for i in 0..3 {
            update([&mut a, &mut b, &mut d][i]);
            if i < 2 {
                all_share(&c, &mut route, &mut [&mut a, &mut b, &mut d], at);
                assert_eq!((epoch_of(&a), a.keys.current().firm), (2, false), "{i}");
            }
            at += HOUR;
        }
        settle(&c, &mut route, &mut [&mut d, &mut a, &mut b], at, 3);
        all_share(&c, &mut route, &mut [&mut a, &mut b, &mut d], at + HOUR);
        assert_eq!((epoch_of(&a), a.keys.current().firm), (3, true));
        assert_eq!(key_version_on(&route, 3), Some(keys::KEY_FILE_VERSION));
        assert!(opens_current(&c, &route, &phrase, &a));
    }

    #[test]
    fn what_an_older_version_couldnt_read_is_read_after_the_update() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b] = firm(&c, &mut route, ["a", "b"]);
        b.reads = keys::KEY_FILE_V4;
        a.remove("x", T0 + HOUR);
        let two = EpochKeys::generate(&c, 2);
        let to = public_keys(&[&a, &b]);
        let bytes = keys::key_file(&c, &group(&c), &two, a.device_key(), &to, route.cursor);
        route.put("two", bytes);
        route.read(&c, &mut b, T0 + HOUR);
        assert_eq!(epoch_of(&b), 1);
        let mut saved: Value = serde_json::from_str(&b.save()).unwrap();
        saved.as_object_mut().unwrap().remove("reads");
        let mut b = Engine::load(&saved.to_string(), b.device_key().clone(), b.all_keys()).unwrap();
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR, 2);
        assert_eq!(b.current_keys(), a.current_keys());
        assert!(epoch_of(&b) >= 2);
    }

    #[test]
    fn a_group_doesnt_go_over_while_it_would_shut_a_device_out() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b] = synced(&c, &mut route, ["a", "b"]);
        for e in [&mut a, &mut b] {
            e.reads = READS_FILE_VERSION;
        }
        a.unsure.insert("b".into());
        a.vouched.clear();
        a.records.set(
            "b",
            Kind::Device,
            DEVICE_READS,
            json!(5),
            Stamp::new(T0 + MIN, 0, "b"),
        );
        a.keep_own_record(T0 + MIN);
        a.keys = KeyRing::welcomed(vec![GroupKey {
            to: Some(vec![a.device_key().public]),
            ..GroupKey::new(group(&c))
        }])
        .unwrap();
        assert!(a.group_reads(keys::KEY_FILE_VERSION) && !a.goes_over());
        a.unsure.clear();
        assert!(a.goes_over());
        // A device that isn't in its own records yet would leave itself out.
        a.records
            .delete("a", Kind::Device, Stamp::new(T0 + HOUR, 0, "b"));
        assert!(!a.goes_over());
    }

    #[test]
    fn what_no_device_says_of_itself_doesnt_hold_the_group_on_an_older_version() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, _lost] = firm(&c, &mut route, ["a", "b", "lost"]);
        let mut records = RecordSet::new();
        let last = Stamp::new(u64::MAX, u32::MAX, "lost");
        records.set("b", Kind::Device, DEVICE_READS, json!(1), last);
        route.put("last", change_from_lost(&c, &group(&c), T0 + HOUR, records));
        settle(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR, 2);
        assert_eq!(
            a.records.get("b").unwrap().value(DEVICE_READS),
            Some(&json!(1))
        );
        assert!(a.group_reads(keys::KEY_FILE_VERSION));
    }

    #[test]
    fn a_device_let_in_as_an_epoch_of_version_5_begins_gets_its_key() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, _x] = firm(&c, &mut route, ["a", "b", "x"]);
        let mut new = let_in(&c, &mut a, "new", T0 + HOUR);
        assert!(new.keys.current().firm);
        b.remove("x", T0 + HOUR);
        route.sync(&c, &mut b, T0 + HOUR);
        route.sync(&c, &mut new, T0 + HOUR);
        assert!(new.lacks_a_key() && !new.is_left_out(T0 + HOUR));
        // Only from the device that let it in.
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut new, &mut b],
            T0 + HOUR + MIN,
            2,
        );
        all_share(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut new],
            T0 + 2 * HOUR,
        );
    }

    #[test]
    fn two_devices_that_go_on_after_the_route_lost_its_data_meet_again() {
        // Each had started the next epoch as the route lost everything, unseen by the other.
        let c = FakeCrypto::default();
        for first in [0, 1] {
            let mut route = Route::default();
            let [mut a, mut b, _x] = firm(&c, &mut route, ["a", "b", "x"]);
            for e in [&mut a, &mut b] {
                e.remove("x", T0 + HOUR);
                let mut alone = Route {
                    files: route.files.clone(),
                    cursor: route.cursor,
                };
                alone.sync(&c, e, T0 + HOUR);
                assert_eq!(epoch_of(e), 2);
            }
            assert_ne!(a.current_keys(), b.current_keys());
            let mut route = Route::default();
            a.route_lost();
            b.route_lost();
            let mut order = [&mut a, &mut b];
            order.rotate_left(first);
            settle(&c, &mut route, &mut order, T0 + 2 * HOUR, 3);
            all_share(&c, &mut route, &mut [&mut a, &mut b], T0 + 3 * HOUR);
        }
    }

    #[test]
    fn a_removed_device_reads_nothing_on_a_route_made_again() {
        // The store lost the group's files. The removed device knows the id of the key that shut it
        // out, though not the key: it names it in a key file that gives it to nobody, first on the
        // new route, and then one of its own, in its own name or another device's.
        let c = FakeCrypto::default();
        for named_first in [true, false] {
            for as_itself in [true, false] {
                let mut route = Route::default();
                let [mut a, mut b, lost] = firm(&c, &mut route, ["a", "b", "lost"]);
                a.remove("lost", T0 + HOUR);
                all_share(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR);
                let two = a.current_keys().clone();
                let mut route = Route::default();
                a.route_lost();
                b.route_lost();

                let one = group(&c);
                let own = lost.device_key();
                let to = public_keys(&[&a, &b, &lost]);
                let writer = DeviceKey {
                    public: if as_itself { own.public } else { to[0] },
                    ..own.clone()
                };
                let theirs = EpochKeys::generate(&c, 2);
                if named_first {
                    let named = EpochKeys {
                        id: two.id,
                        ..EpochKeys::generate(&c, 2)
                    };
                    route.put("first", keys::key_file(&c, &one, &named, &writer, &to, 0));
                }
                let then = if as_itself { &to[..] } else { &to[..2] };
                route.put("then", keys::key_file(&c, &one, &theirs, &writer, then, 1));
                a.edit("secret", Kind::Setting, "value", json!("s"), T0 + DAY);
                // At once: files that are refused go soon after.
                let kinds = route.sync(&c, &mut a, T0 + DAY);
                assert!(kinds.contains(&UploadKind::Change), "{kinds:?}");
                for (entry, bytes) in &route.files {
                    let read = !keys::is_key_file(bytes) && open_file(&c, &theirs, bytes).is_ok();
                    assert!(!read, "{}: {named_first} {as_itself}", entry.name);
                }
                all_share(&c, &mut route, &mut [&mut a, &mut b], T0 + DAY);
                assert!(!opens_current(&c, &route, own, &a));
            }
        }
    }

    #[test]
    fn a_key_put_back_without_a_device_still_counts_as_that_devices() {
        // Removed as the store lost the group's files: another device puts the key back, sealed to
        // those that are left.
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut lost] = firm(&c, &mut route, ["a", "b", "lost"]);
        a.set_recovery(&DeviceKey::generate(&c), &hash("phrase"), T0 + MIN);
        let all = &mut [&mut a, &mut b, &mut lost];
        settle(&c, &mut route, all, T0 + MIN, 2);
        let two = a.current_keys().clone();
        assert_eq!(two.epoch, 2);
        a.route_lost();
        let to = public_keys(&[&a, &b]);
        let file = keys::key_file(&c, &group(&c), &two, b.device_key(), &to, 0);
        let mut route = Route::default();
        route.put("back", file);
        route.read(&c, &mut a, T0 + HOUR);
        assert!(a.keys.current().went_to(&lost.device_key().public));
    }

    #[test]
    fn a_device_let_in_with_a_key_that_loses_goes_by_the_first_one() {
        // "a" and "b" start an epoch at once, "a"'s key file lands second, and "a" lets a device in
        // before it reads on. Nobody was cheated: the first key stays, for the new device too.
        for admitter_stays in [true, false] {
            let c = FakeCrypto::default();
            let mut route = Route::default();
            let [mut a, mut b, _x] = firm(&c, &mut route, ["a", "b", "x"]);
            a.remove("x", T0 + HOUR);
            b.remove("x", T0 + HOUR);
            let up = a.next_upload(&c, T0 + HOUR).unwrap();
            route.sync(&c, &mut b, T0 + HOUR);
            a.uploaded(route.put(&up.name, up.bytes));
            let theirs = a.current_keys().clone();
            let mut new = let_in(&c, &mut a, "new", T0 + HOUR);
            assert_eq!(new.current_keys(), &theirs);
            route.read(&c, &mut new, T0 + HOUR + MIN);
            assert!(new.lacks_a_key() && new.waits_for(2));
            if admitter_stays {
                // One check to be given the key.
                let all = &mut [&mut a, &mut b, &mut new];
                settle(&c, &mut route, all, T0 + 2 * HOUR, 1);
                all_share(&c, &mut route, all, T0 + 3 * HOUR);
                continue;
            }
            // Its records come, then it goes: nobody else would give the new device the key.
            route.sync(&c, &mut a, T0 + HOUR + MIN);
            b.remove("a", T0 + 2 * HOUR);
            settle(&c, &mut route, &mut [&mut b, &mut new], T0 + 2 * HOUR, 3);
            assert!(!new.lacks_a_key() || new.is_left_out(T0 + 2 * HOUR));
        }
    }

    #[test]
    fn a_device_let_in_while_a_key_is_replaced_gets_the_replacement() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, lost] = firm(&c, &mut route, ["a", "b", "lost"]);
        let mut new = let_in(&c, &mut a, "new", T0 + HOUR);
        let to = public_keys(&[&a, &b, &lost]);
        cheat(
            &c,
            &mut route,
            (&group(&c), &lost),
            &to,
            &to[..2],
            T0 + HOUR,
        );
        for minutes in [0, 11, 12, 13] {
            for e in [&mut a, &mut b, &mut new] {
                route.sync(&c, e, T0 + HOUR + minutes * MIN);
            }
        }
        assert_eq!(epoch_of(&b), 2);
        all_share(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut new],
            T0 + 2 * HOUR,
        );
    }

    /// Files under the current epoch's number that no key opens, twice a week.
    #[test]
    fn whoever_puts_up_files_that_open_for_nobody_ends_no_group() {
        let c = FakeCrypto::default();
        for cut in [true, false] {
            let mut route = Route::default();
            let [mut a, mut b, _lost] = firm(&c, &mut route, ["a", "b", "lost"]);
            a.remove("lost", T0 + HOUR);
            all_share(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR);
            for day in 1..24 {
                let now = T0 + HOUR + day * DAY;
                if day % 3 == 0 {
                    let nobodys = EpochKeys::generate(&c, 2);
                    let mut bytes = change_from_lost(&c, &nobodys, now, RecordSet::new());
                    if cut {
                        bytes.truncate(file::MIN_FILE_LEN - 1);
                    }
                    route.put(&format!("garbage{day}"), bytes);
                }
                all_share(&c, &mut route, &mut [&mut a, &mut b], now);
                assert!(!a.is_left_out(now) && !b.is_left_out(now), "{cut} {day}");
            }
            assert!(a.strange.is_some());
        }
    }

    /// A file that is refused or doesn't open counts by its place, not by its epoch: a device that
    /// went on alone is ahead of the group, and would never hear that it is out.
    #[test]
    fn a_device_that_is_an_epoch_ahead_of_the_group_hears_that_it_is_out() {
        let c = FakeCrypto::default();
        for holds_theirs in [false, true] {
            let mut route = Route::default();
            let [mut a, mut b] = firm(&c, &mut route, ["a", "b"]);
            // a goes on to two epochs that never reached the route for the others.
            let mut alone = a.clone();
            for epoch in 2..4 {
                let keys = EpochKeys::generate(&c, epoch);
                start_epoch(&mut alone, keys, route.cursor + 1);
            }
            assert_eq!(epoch_of(&alone), 3);
            if !holds_theirs {
                b.set_recovery(&DeviceKey::generate(&c), &hash("phrase"), T0 + HOUR);
                settle(&c, &mut route, &mut [&mut b, &mut a], T0 + HOUR, 3);
            }
            // A stolen device takes the key file off the route: what comes doesn't open.
            route.files.retain(|(_, bytes)| !keys::is_key_file(bytes));
            // The group's epoch is over, for the device that is ahead.
            assert_eq!(epoch_of(&b), if holds_theirs { 1 } else { 2 });
            assert_eq!(alone.all_keys().contains(b.current_keys()), holds_theirs);
            let mut out = None;
            for day in 1..20 {
                let now = T0 + 2 * HOUR + day * DAY;
                all_share(&c, &mut route, &mut [&mut a, &mut b], now);
                route.read(&c, &mut alone, now);
                if out.is_none() && alone.is_left_out(now) {
                    out = Some(day);
                }
                assert!(!a.is_left_out(now) && !b.is_left_out(now));
            }
            // A file that doesn't open is tried again at the next checks first.
            assert!(out.is_some_and(|day| day < 13), "{holds_theirs} {out:?}");
        }
    }

    /// Two that let each other in, away from the group, hear each other alone.
    #[test]
    fn devices_that_only_hear_the_ones_they_let_in_dont_take_themselves_for_the_group() {
        let c = FakeCrypto::default();
        let mut a = registered(&c, "a", T0);
        let mut new = let_in(&c, &mut a, "new", T0);
        let mut second = let_in(&c, &mut new, "second", T0);
        second.records.merge_all(new.records());
        new.records.merge_all(second.records());
        for e in [&mut new, &mut second] {
            let others: Vec<String> = e.other_devices().into_iter().collect();
            assert_eq!(others.len(), 1);
            e.heard = others.into_iter().map(|id| (id, T0 + DAY)).collect();
        }
        // It never heard of a, and so may be alone with the one it let in.
        assert_eq!(
            new.strange_wait(T0 + DAY, T0 + DAY),
            Some(2 * KEY_WAIT_MILLIS)
        );
        assert_eq!(second.strange_wait(T0 + DAY, T0 + DAY), None);
        new.records.merge_all(a.records());
        new.heard.insert("a".into(), T0 + DAY);
        assert_eq!(new.strange_wait(T0 + DAY, T0 + DAY), None);
    }

    #[test]
    fn a_device_that_hears_some_of_the_others_waits_longer_than_one_that_hears_none() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let names = ["a", "b", "off", "away"];
        let [mut a, ..] = synced(&c, &mut route, names);
        let at = T0 + DAY;
        let heard = |ids: &[&str]| ids.iter().map(|id| (id.to_string(), at)).collect();
        for (ids, wait) in [
            (&[][..], Some(KEY_WAIT_MILLIS)),
            (&["b"], Some(2 * KEY_WAIT_MILLIS)),
            (&["b", "off"], None),
        ] {
            a.heard = heard(ids);
            assert_eq!(a.strange_wait(at, at), wait, "{ids:?}");
            for (kept_coming, out) in [(KEY_WAIT_MILLIS, false), (30 * DAY, wait.is_some())] {
                a.strange = Some(Strange {
                    since: at,
                    last: at + kept_coming,
                    cursor: 99,
                });
                a.heard = ids
                    .iter()
                    .map(|id| (id.to_string(), at + kept_coming))
                    .collect();
                assert_eq!(
                    a.is_left_out(at + kept_coming),
                    out,
                    "{ids:?} {kept_coming}"
                );
            }
        }
        // Not one that it heard longer ago than that.
        a.heard = heard(&["b", "off"]);
        let later = at + KEY_WAIT_MILLIS + 1;
        assert_eq!(a.strange_wait(later, later), Some(KEY_WAIT_MILLIS));
    }

    #[test]
    fn waiting_for_the_device_that_let_it_in_goes_by_time_not_by_place() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let mut a = registered(&c, "a", T0);
        let mut new = let_in(&c, &mut a, "new", T0 + MIN);
        let mut other = let_in(&c, &mut a, "other", T0 + MIN);
        settle(&c, &mut route, &mut [&mut other, &mut new], T0 + 2 * MIN, 1);
        assert_eq!((new.known(), new.known_since), (None, None));
        assert!(new.awaits_group_for(KEY_WAIT_MILLIS, T0 + 99 * DAY));
        // A file of the group carries its record, and the one of a isn't up yet.
        new.known_at = Some(5);
        new.read_through(T0 + 3 * MIN);
        assert!(new.admitter_records().next().is_none());
        let since = new.known_since.unwrap();
        assert!((T0..T0 + HOUR).contains(&since));
        let mut new = restarted(&new);
        assert_eq!(new.known_since, Some(since));
        assert!(new.awaits_group_for(KEY_WAIT_MILLIS, since + DAY));
        assert!(!new.awaits_group_for(KEY_WAIT_MILLIS, since + KEY_WAIT_MILLIS));
        // Its own clock may be behind.
        let mut slow = new.clone();
        slow.store_says(since + DAY);
        assert!(slow.awaits_group_for(KEY_WAIT_MILLIS, since - 400 * DAY));
        slow.store_says(since + KEY_WAIT_MILLIS);
        assert!(!slow.awaits_group_for(KEY_WAIT_MILLIS, since - 400 * DAY));
        // State saved before the engine kept it: for long.
        let mut saved: Value = serde_json::from_str(&new.save()).unwrap();
        saved.as_object_mut().unwrap().remove("known_since");
        new = Engine::load(&saved.to_string(), new.device_key().clone(), new.all_keys()).unwrap();
        assert_eq!(new.known_since, Some(0));
    }

    /// "lost" cheats every device, one of them replaces the key, and then one lets a new device in.
    #[test]
    fn a_device_let_in_after_a_replaced_key_goes_by_the_same_key() {
        let c = FakeCrypto::default();
        for removed in [false, true] {
            let mut route = Route::default();
            let [mut a, mut b, lost] = firm(&c, &mut route, ["a", "b", "lost"]);
            let to = public_keys(&[&a, &b, &lost]);
            let at = T0 + HOUR;
            cheat(&c, &mut route, (&group(&c), &lost), &to, &to[..2], at);
            settle(&c, &mut route, &mut [&mut a, &mut b], at, 1);
            if removed {
                a.remove("lost", at + 9 * MIN);
            }
            all_share(&c, &mut route, &mut [&mut a, &mut b], at + 11 * MIN);
            all_share(&c, &mut route, &mut [&mut a, &mut b], at + HOUR);
            assert!(epoch_of(&a) >= 2);
            let mut new = let_in(&c, &mut a, "new", at + 2 * HOUR);
            assert_eq!(new.current_keys(), a.current_keys());
            settle(
                &c,
                &mut route,
                &mut [&mut new, &mut a, &mut b],
                at + 3 * HOUR,
                4,
            );
            all_share(
                &c,
                &mut route,
                &mut [&mut a, &mut b, &mut new],
                at + 5 * HOUR,
            );
            assert_eq!(new.current_keys(), a.current_keys(), "{removed}");
            let mut again = restarted(&new);
            assert_eq!(again.keys, new.keys);
            route.read(&c, &mut again, at + 9 * DAY);
            assert!(!again.is_left_out(at + 9 * DAY));
        }
    }

    #[test]
    fn a_planted_key_file_of_an_older_version_keeps_no_new_device_out() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, lost] = firm(&c, &mut route, ["a", "b", "lost"]);
        let to = public_keys(&[&a, &b, &lost]);
        let at = T0 + HOUR;
        let two = EpochKeys::generate(&c, 2);
        let planted = keys::key_file_v4(&c, &group(&c), &two, lost.device_key(), &to, 0);
        a.remove("lost", at);
        route.put("planted", planted);
        all_share(&c, &mut route, &mut [&mut a, &mut b], at);
        let mut new = let_in(&c, &mut a, "new", at + HOUR);
        all_share(&c, &mut route, &mut [&mut a, &mut b, &mut new], at + HOUR);
        all_share(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut new],
            at + 8 * DAY,
        );
        assert_eq!(new.current_keys(), a.current_keys());
        assert!(!opens_current(&c, &route, lost.device_key(), &new));
    }

    /// The second replacement is good only for a device that lacks the first key, the third only
    /// for one that has it.
    #[test]
    fn two_replacements_of_a_key_dont_split_the_group() {
        let c = FakeCrypto::default();
        for removed in [false, true] {
            let mut route = Route::default();
            let names = ["a", "b", "c", "lost"];
            let [mut a, mut b, mut d, lost] = firm(&c, &mut route, names);
            let z = DeviceKey::generate(&c);
            let mut to = public_keys(&[&a, &b, &d, &lost]);
            to.push(z.public);
            let (at, one) = (T0 + HOUR, group(&c));
            cheat(&c, &mut route, (&one, &lost), &to, &[to[0], z.public], at);
            for (name, writer) in [("second", lost.device_key()), ("third", &z)] {
                let keys = EpochKeys::generate(&c, 2);
                let bytes = keys::key_file(&c, &one, &keys, writer, &to, route.cursor);
                route.put(name, bytes);
            }
            if removed {
                route.read(&c, &mut b, at);
                b.remove("lost", at);
            }
            settle(&c, &mut route, &mut [&mut a, &mut b, &mut d], at + MIN, 6);
            all_share(&c, &mut route, &mut [&mut a, &mut b, &mut d], at + 3 * HOUR);
            assert_eq!(opens_current(&c, &route, lost.device_key(), &a), !removed);
        }
    }

    /// An honest epoch begins while a new device is off, and "lost" cheats the next one, whose key
    /// is replaced. The device that let it in gives it both.
    #[test]
    fn a_device_given_a_replaced_epochs_keys_goes_by_the_replacement() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, _x, lost] = firm(&c, &mut route, ["a", "b", "x", "lost"]);
        let at = T0 + HOUR;
        let mut new = let_in(&c, &mut a, "new", at);
        // b hasn't heard of it.
        b.remove("x", at);
        settle(&c, &mut route, &mut [&mut b], at, 1);
        let two = b.current_keys().clone();
        assert_eq!(two.epoch, 2);
        let to = public_keys(&[&a, &b, &lost]);
        cheat(&c, &mut route, (&two, &lost), &to, &to[..2], at);
        settle(&c, &mut route, &mut [&mut b, &mut a], at + MIN, 4);
        assert_eq!((epoch_of(&a), a.current_keys()), (3, b.current_keys()));
        settle(
            &c,
            &mut route,
            &mut [&mut new, &mut a, &mut b],
            at + HOUR,
            6,
        );
        assert_eq!(new.current_keys(), a.current_keys());
    }

    #[test]
    fn a_key_file_of_more_devices_than_a_group_has_isnt_worked_through() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, b] = firm(&c, &mut route, ["a", "b"]);
        let two = EpochKeys::generate(&c, 2);
        let mut to = public_keys(&[&a, &b]);
        let mut size = 0;
        while size < file::MIN_FILE_LEN {
            to.push(DeviceKey::generate(&c).public);
            let bytes = keys::key_file(&c, &group(&c), &two, b.device_key(), &to, route.cursor);
            size = bytes.len();
        }
        let bytes = keys::key_file(&c, &group(&c), &two, b.device_key(), &to, route.cursor);
        // The largest group's stays well below, with one for the phrase.
        assert!(to.len() > crate::sync::store::GROUP_TOKENS_MAX * 3 / 2);
        route.put("large", bytes);
        route.read(&c, &mut a, T0 + HOUR);
        assert_eq!((epoch_of(&a), a.lacks_a_key()), (1, false));
    }

    /// The device that starts an epoch stops between its key file and its record.
    #[test]
    fn a_phrase_stays_when_the_epochs_record_never_comes() {
        let c = FakeCrypto::default();
        for back in [false, true] {
            let mut route = Route::default();
            let [mut a, mut b, mut left] = firm(&c, &mut route, ["a", "b", "left"]);
            let phrase = DeviceKey::generate(&c);
            a.set_recovery(&phrase, &hash("phrase"), T0 + HOUR);
            let all = &mut [&mut a, &mut b, &mut left];
            all_share(&c, &mut route, all, T0 + HOUR);
            all_share(&c, &mut route, all, T0 + 3 * HOUR);
            assert_eq!(epoch_of(&b), 2);
            left.leave(T0 + 4 * HOUR);
            route.sync(&c, &mut left, T0 + 4 * HOUR);
            route.read(&c, &mut b, T0 + 4 * HOUR);
            let before = b.clone();
            upload_epoch(&c, &mut route, &mut b, T0 + 4 * HOUR);
            assert_eq!(epoch_of(&b), 3);
            // It quit before it saved what it wrote.
            if back {
                let mut b = restarted(&before);
                settle(&c, &mut route, &mut [&mut b, &mut a], T0 + 5 * HOUR, 4);
                assert!(b.has_recovery());
            } else {
                settle(&c, &mut route, &mut [&mut a], T0 + 5 * HOUR, 4);
            }
            assert!(a.has_recovery(), "{back}");
            assert!(opens_current(&c, &route, &phrase, &a), "{back}");
            // The key file of a device that isn't in the group any more says nothing.
            assert!(a.phrase_got_key(&phrase.public));
            if !back {
                b.leave(T0 + 6 * HOUR);
                a.records.merge(b.records().get("b").unwrap());
                assert!(!a.phrase_got_key(&phrase.public));
            }
        }
    }

    /// Both start the same epoch at once; the one whose key file landed second hadn't heard of the
    /// phrase, and says so in the epoch's record.
    #[test]
    fn the_loser_of_a_race_for_an_epoch_takes_no_phrase_off() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut left] = firm(&c, &mut route, ["a", "b", "left"]);
        left.leave(T0 + HOUR);
        route.sync(&c, &mut left, T0 + HOUR);
        let phrase = DeviceKey::generate(&c);
        for e in [&mut a, &mut b] {
            route.read(&c, e, T0 + HOUR + MIN);
        }
        a.set_recovery(&phrase, &hash("phrase"), T0 + HOUR + MIN);
        upload_epoch(&c, &mut route, &mut a, T0 + HOUR + MIN);
        upload_epoch(&c, &mut route, &mut b, T0 + HOUR + 2 * MIN);
        route.sync(&c, &mut a, T0 + HOUR + 2 * MIN);
        settle(&c, &mut route, &mut [&mut b], T0 + 2 * HOUR, 3);
        // a is off.
        assert_eq!(b.epoch_phrase(), None);
        assert_eq!(b.phrase_key(), Some(phrase.public));
        assert!(opens_current(&c, &route, &phrase, &b));
        let kept = b.tokens_to_keep(T0 + 3 * DAY).unwrap();
        assert!(kept.contains(&hash("phrase")));
    }

    #[test]
    fn a_device_keeps_no_tokens_before_it_read_what_landed_before_its_own_files() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, mut left] = firm(&c, &mut route, ["a", "b", "left"]);
        left.leave(T0 + HOUR);
        route.sync(&c, &mut left, T0 + HOUR);
        all_share(&c, &mut route, &mut [&mut a, &mut b], T0 + 2 * HOUR);
        b.edit("late", Kind::Bookmark, "title", json!("t"), T0 + 3 * HOUR);
        let mut other = a.clone();
        assert!(other.tokens_to_keep(T0 + 3 * HOUR).is_some());
        // b's lands between a's last read and a's own.
        a.edit("mine", Kind::Bookmark, "title", json!("t"), T0 + 3 * HOUR);
        route.write(&c, &mut b, T0 + 3 * HOUR);
        route.write(&c, &mut a, T0 + 3 * HOUR);
        assert_eq!(a.tokens_to_keep(T0 + 3 * HOUR), None);
        route.read(&c, &mut a, T0 + 3 * HOUR + MIN);
        assert!(a.tokens_to_keep(T0 + 3 * HOUR + MIN).is_some());
    }

    #[test]
    fn a_wait_goes_by_the_stores_time() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let (mut a, _b, new, _) = welcomed_during_an_epoch(&c, &mut route);
        for behind in [0, 400 * DAY] {
            let mut new = new.clone();
            new.waiting_since = None;
            new.store_says(T0 + HOUR);
            new.read_through(T0 + HOUR - behind);
            assert_eq!(new.waiting_since, Some(T0 + HOUR), "{behind}");
            // Its clock is right again.
            assert!(!new.is_left_out(T0 + HOUR + MIN));
        }
        // A clock that stays behind ends the wait no later.
        for behind in [0, 400 * DAY] {
            let mut new = new.clone();
            new.waiting_since = None;
            for (after, out) in [(0, false), (7 * DAY, false), (7 * DAY + MIN, true)] {
                let at = T0 + HOUR + after;
                new.store_says(at);
                new.read_through(at - behind);
                assert_eq!(new.is_left_out(at - behind), out, "{behind} {after}");
            }
        }
        route.sync(&c, &mut a, T0 + HOUR + 2 * MIN);
    }

    /// Restored from the phrase, or let in: the devices that the key went to may only be off.
    #[test]
    fn a_device_that_knows_none_of_the_others_starts_no_epoch_without_them() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, b] = firm(&c, &mut route, ["a", "b"]);
        let phrase = DeviceKey::generate(&c);
        a.set_recovery(&phrase, &hash("phrase"), T0 + HOUR);
        upload_epoch(&c, &mut route, &mut a, T0 + HOUR);
        // It quits before the epoch's record and its copy of the group.
        let _ = (a, b);
        let own = DeviceKey::generate(&c);
        let mut back = Engine::new("back", own.clone(), group(&c));
        back.known_at = Some(0);
        back.register("Back", "macos", &hash("back"), T0 + 2 * HOUR);
        let files: Vec<_> = route
            .files
            .iter()
            .filter(|(_, b)| keys::is_key_file(b))
            .collect();
        let (entry, bytes) = files.last().unwrap();
        let file = keys::read_key_file(&c, &phrase, None, bytes).unwrap();
        back.keys = KeyRing::from_files(vec![(file, entry.cursor)]).unwrap();
        assert_eq!(epoch_of(&back), 2);
        for (after, starts) in [
            (0, false),
            (20 * MIN, false),
            (6 * DAY, false),
            (8 * DAY, true),
        ] {
            back.read_through(T0 + 2 * HOUR + after);
            assert!(!back.knows_the_group());
            back.phrase = Some(phrase.clone());
            assert_eq!(back.rotation_due(T0 + 2 * HOUR + after), starts, "{after}");
        }
        // One removed here doesn't wait.
        back.removal = Some(Removal::default());
        assert!(back.rotation_due(T0 + 2 * HOUR));
    }

    /// An older version let in just as the group went over can't read the key file that names it.
    #[test]
    fn a_device_of_an_older_version_gets_the_keys_of_a_group_that_went_over() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b] = firm(&c, &mut route, ["a", "b"]);
        let mut old = let_in(&c, &mut b, "old", T0 + HOUR);
        old.reads = keys::KEY_FILE_V4;
        // It doesn't know of firm keys.
        let mut saved = old.keys.save();
        saved["known"][0]["firm"] = json!(false);
        old.keys = KeyRing::load(&saved, old.all_keys()).unwrap();
        old.register("Phone", "android", &hash("old"), T0 + HOUR);
        let all = &mut [&mut b, &mut a, &mut old];
        settle(&c, &mut route, all, T0 + HOUR, 3);
        let reads = |e: &Engine| e.records().get("old").unwrap().value(DEVICE_READS).cloned();
        assert_eq!(reads(&b), Some(json!(keys::KEY_FILE_V4)));
        // The next epoch, whose key file names it.
        a.set_recovery(&DeviceKey::generate(&c), &hash("phrase"), T0 + 2 * HOUR);
        settle(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut old],
            T0 + 2 * HOUR,
            5,
        );
        assert!(epoch_of(&a) >= 2 && a.keys.current().firm);
        assert_eq!(old.current_keys(), a.current_keys());
        all_share(
            &c,
            &mut route,
            &mut [&mut a, &mut b, &mut old],
            T0 + 5 * HOUR,
        );
    }

    /// A key file that goes to its writer starts an epoch.
    #[test]
    fn a_device_that_got_its_key_from_another_gives_it_to_itself_no_more() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b, lost] = firm(&c, &mut route, ["a", "b", "lost"]);
        let to = public_keys(&[&a, &b, &lost]);
        cheat(
            &c,
            &mut route,
            (&group(&c), &lost),
            &to,
            &to[..1],
            T0 + HOUR,
        );
        for hour in 1..5 {
            all_share(
                &c,
                &mut route,
                &mut [&mut b, &mut a],
                T0 + hour * HOUR + MIN,
            );
        }
        let given: Vec<_> = route
            .files
            .iter()
            .map(|(_, b)| b)
            .filter(|b| keys::is_key_file(b))
            .collect();
        // The one that cheats, and the one that gives a the key.
        assert_eq!(given.len(), 2);
        assert!(a.give_again(&c, T0 + 5 * HOUR).is_none());
    }

    #[test]
    fn a_device_whose_epochs_never_count_starts_none() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, _b, _x] = firm(&c, &mut route, ["a", "b", "x"]);
        a.remove("x", T0 + HOUR);
        assert!(a.rotation_due(T0 + HOUR));
        // Its welcome said that the group was at epoch 4, by a key that it refuses.
        let mut saved = a.keys.save();
        let mut later = saved["known"][0].clone();
        later["epoch"] = json!(4);
        later["id"] = json!(b64(&[4; 32]));
        later["firm"] = json!(false);
        later["parent"] = json!(b64(&[3; 32]));
        saved["known"].as_array_mut().unwrap().push(later);
        a.keys = KeyRing::load(&saved, a.all_keys()).unwrap();
        assert_eq!(epoch_of(&a), 1);
        assert!(!a.rotation_due(T0 + HOUR));
    }

    #[test]
    fn a_cheated_device_whose_clock_is_behind_replaces_the_key_as_soon() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, b, lost] = firm(&c, &mut route, ["a", "b", "lost"]);
        let to = public_keys(&[&a, &b, &lost]);
        cheat(
            &c,
            &mut route,
            (&group(&c), &lost),
            &to,
            &to[..2],
            T0 + HOUR,
        );
        route.read(&c, &mut a, T0 + HOUR - 30 * DAY);
        assert!(a.lacks_a_key());
        a.waiting_since = None;
        for (after, replaces) in [(0, false), (9 * MIN, false), (11 * MIN, true)] {
            let at = T0 + HOUR + after;
            a.store_says(at);
            a.read_through(at - 30 * DAY);
            let replaced = a.replace_key(&c, at - 30 * DAY);
            assert_eq!(replaced.is_some(), replaces, "{after}");
        }
    }

    /// Whoever wrote under the key before may not have the new one.
    #[test]
    fn a_device_heard_under_the_key_before_isnt_heard_under_the_new_one() {
        let c = FakeCrypto::default();
        let mut route = Route::default();
        let [mut a, mut b] = firm(&c, &mut route, ["a", "b"]);
        all_share(&c, &mut route, &mut [&mut a, &mut b], T0 + HOUR);
        assert!(a.heard.contains_key("b") && b.heard.contains_key("a"));
        assert_eq!(restarted(&a).heard, a.heard);
        a.set_recovery(&DeviceKey::generate(&c), &hash("phrase"), T0 + 2 * HOUR);
        upload_epoch(&c, &mut route, &mut a, T0 + 2 * HOUR);
        assert_eq!(epoch_of(&a), 2);
        assert!(a.heard.is_empty());
        all_share(&c, &mut route, &mut [&mut a, &mut b], T0 + 3 * HOUR);
        assert!(a.heard.contains_key("b"));
        a.route_lost();
        assert!(a.heard.is_empty());
    }
}

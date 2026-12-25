// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The keys of its group a device has or knows of (docs/design.md §8.5): of each epoch the one the
//! group goes by, and up to where on the route files under each one count. Two devices may start
//! an epoch at once, so an epoch can have several keys. The order of their key files on the route
//! decides between them, which is the same for every device, whatever order it learned of them in:
//!
//! - An epoch's first key file counts. A later one counts only when the key in use before it
//!   allows it: its writer was a recipient of that key, and it goes to no one that key left out
//!   ([`Entry::allows`]). So a device that was left out can't bring the group to a key of its own.
//! - A key that counts replaces its epoch's key from its key file on, and every older epoch's.
//!   A key file of an epoch that is over never counts.
//! - A key the group refuses stays, marked so: a file under it is then known for what it is, and
//!   an epoch started on it is refused with it. The same key sent again on a key the group goes by
//!   is told apart from it, by the key each key file rests on: only a device that has the refused
//!   one can tell what the other rests on, and the devices would go by different files.
//! - A device let in while an epoch began isn't among the epoch's devices. It sees which key the
//!   group goes by, and waits for it: it comes in a file sealed to it alone, by the device that
//!   let it in ([`seals_again`]). A key that came only so, whose key file isn't on the route, gives
//!   way to one of its epoch that is: the others know nothing of the first.
//!
//! A key is firm when its key file is of version 5, or its group began with that version. Every
//! device of the epoch before finds alike whether such a file counts and whom it goes to, so its
//! place on the route alone decides:
//!
//! - After a firm key, only a key file of version 5 starts an epoch, and the first one of the epoch
//!   counts. One of version 5 never replaces an older version's.
//! - On a route that was made again, a key whose file isn't on it gives way to one that is, if this
//!   device has that one's key: the devices that never saw the first go by the other.
//! - A device that such a file names and doesn't give the key was cheated by its writer. It isn't
//!   removed: the others, who can tell ([`super::keys::cheated_in`]), give it the key
//!   ([`KeyRing::lacked_by`]), and it takes that from any of them, since it knows the key's id. If
//!   none does, since all were cheated, one of them replaces the key ([`KeyRing::replaceable`]):
//!   only a device that a key file cheated may, and every device that has the key can tell. One
//!   that lacks it, though the key file names it, takes the replacement as it is, and checks once
//!   it has the key. One let in meanwhile takes it from the device that let it in.
//! - A device that no key file of an epoch names can't tell which of them counts. It takes the word
//!   of the device that let it in, which says in the welcome, and with each key it seals again, how
//!   far it had read: up to there, the key it gives is the one that counts ([`Word`]). A newer word
//!   corrects the epochs before, too ([`KeyRing::follow`]). It decides only between firm keys.
//!
//! What this device knows of each key is kept as it learned it, and [`KeyRing::settle`] works out
//! the rest from all of it again whenever something is added.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use super::crypto::Key;
use super::keys::{EpochKeys, KeyFile};
use super::pairing::GroupKey;
use super::store::{b64, key_from, unb64};

/// Whether a key file only seals its epoch's key again, to devices let in while the epoch began:
/// a key file that starts an epoch goes to its writer too, and this one doesn't.
pub(super) fn seals_again(file: &KeyFile) -> bool {
    match (&file.writer, &file.recipients) {
        (Some(writer), Some(recipients)) => !recipients.contains(writer),
        _ => false,
    }
}

/// What this device knows of one key of an epoch.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(super) struct Entry {
    epoch: u32,
    /// Names the key ([`EpochKeys::id`]), which this device may not have. `None` from a key file
    /// from before version 4 that isn't sealed to this device.
    pub id: Option<Key>,
    /// The route's cursor of its key file, once this device read or wrote it.
    pub cursor: Option<u64>,
    /// From its key file: the device that wrote it, the public keys it went to, and how far its
    /// writer had read, each when the file says.
    pub writer: Option<Key>,
    pub recipients: Option<Vec<Key>>,
    pub read_to: Option<u64>,
    /// Its key file is of version 5, or its group began with that version.
    pub firm: bool,
    /// Its key file says it is from a device that didn't write it, as far as this one can tell, so
    /// nobody knows who has the key.
    pub doubted: bool,
    /// The device that its key file names as its writer, whether or not it is.
    by: Option<Key>,
    /// The public keys that its key file names and doesn't give the key.
    cheated: BTreeSet<Key>,
    /// Its key file, of version 5, while this device lacks its key: whom it cheated shows only
    /// with the key.
    unchecked: Option<Vec<u8>>,
    /// Its key file, of version 5, names this device.
    names_us: bool,
    /// The id of the key of the epoch before that its key file is authentic under.
    parent: Option<Key>,
    /// The public keys of the devices this one gave it to: in a welcome, or in a key file that
    /// seals it again.
    pub given: BTreeSet<Key>,
    /// Known from before what this device reads: from a welcome, or from an older route.
    earlier: bool,
    /// For an earlier one, where it was replaced then (0 on an older route).
    ended: Option<u64>,
    /// Its key file is on the route. Not on one that was made again, until a device puts it back.
    on_route: bool,

    // What follows from all that ([`KeyRing::settle`]).
    /// The group went by it at some time.
    counts: bool,
    /// The group never goes by it.
    refused: bool,
    /// Files under it from this cursor on are refused: a key file there replaced it.
    pub retired: Option<u64>,
}

impl Entry {
    /// An earlier key: `ended` says where it was replaced.
    fn earlier(epoch: u32, id: Key, ended: Option<u64>) -> Self {
        Entry {
            epoch,
            id: Some(id),
            earlier: true,
            ended,
            on_route: true,
            ..Entry::default()
        }
    }

    fn retire(&mut self, at: u64) {
        self.retired = Some(self.retired.map_or(at, |r| r.min(at)));
    }

    fn refuse(&mut self) {
        self.refused = true;
        self.retired = Some(0);
    }

    /// Whether the device with public key `to` has it, as far as this one knows.
    pub fn went_to(&self, to: &Key) -> bool {
        self.given.contains(to) || self.recipients.as_ref().is_some_and(|r| r.contains(to))
    }

    /// Whether the device with public key `to` got the key it was told of.
    fn reached(&self, to: &Key) -> bool {
        self.given.contains(to) || (self.went_to(to) && !self.cheated.contains(to))
    }

    /// Whether this device, with public key `own`, which lacks it, is owed it: its key file says
    /// that it went to it.
    pub fn owed_to(&self, own: &Key) -> bool {
        self.firm && self.recipients.as_ref().is_some_and(|r| r.contains(own))
    }

    /// Whether `file`, which carries the same key under the same one of the epoch before, tells
    /// more of it. Not when only one of the two is firm, as they follow other rules, but for a key
    /// known from before of which that isn't known, or isn't yet settled on a new route.
    fn may_be_of(&self, file: &KeyFile) -> bool {
        let open = self.earlier && self.cursor.is_none();
        self.firm == file.firm || (file.firm && open && (self.ended.is_some() || !self.on_route))
    }

    /// Whether its key file is on the route.
    pub fn on_route(&self) -> bool {
        self.on_route && self.cursor.is_some()
    }

    /// Whether a later key file of its epoch may replace it: written by a device it went to, and
    /// going to no one it left out. Nothing is known against one that follows a key file that
    /// doesn't say whom it went to; after one that does, only another that does counts.
    fn allows(&self, later: &Entry) -> bool {
        let Some(recipients) = &self.recipients else {
            return true;
        };
        let (Some(writer), Some(to)) = (&later.writer, &later.recipients) else {
            return false;
        };
        recipients.contains(writer) && to.iter().all(|r| recipients.contains(r))
    }

    /// Whether a later key file of its epoch replaces it, both firm: from a device that its own
    /// names and cheated, and to no one it left out. `held` is whether this device has its key, by
    /// which it knows whom it cheated. The writer is the one the file names, since only some may
    /// be able to tell that it isn't.
    fn gives_way(&self, later: &Entry, held: bool) -> bool {
        let (Some(recipients), Some(by), Some(to)) =
            (&self.recipients, &later.by, &later.recipients)
        else {
            return false;
        };
        let may = if held {
            self.cheated.contains(by)
        } else {
            self.names_us
        };
        // Its writer is one of those it goes to ([`seals_again`]).
        may && to.iter().all(|r| recipients.contains(r))
    }
}

/// A key some of the group's devices lack ([`KeyRing::lacked_by`]).
pub(super) struct Lacked<'a> {
    /// The key of the epoch before, which they have.
    pub before: &'a EpochKeys,
    pub keys: &'a EpochKeys,
    /// The devices, by public key.
    pub by: Vec<Key>,
}

/// Which key of an epoch the device that let this one in goes by, in its welcome or in a key file
/// that seals the key again: of the key files up to where it had read, this one can't tell why.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Word {
    id: Key,
    /// How far that device had read the route.
    read: u64,
    /// Where on the route it says so: 0 in the welcome.
    at: u64,
}

impl Word {
    /// Whether `later` replaces `before` or doesn't, where this says.
    fn replaces(&self, before: &Entry, later: &Entry) -> Option<bool> {
        if before.id == later.id {
            return None;
        }
        let judged = |e: &Entry| e.cursor.is_some_and(|c| c <= self.read);
        if later.id == Some(self.id) {
            return judged(before).then_some(true);
        }
        (before.id == Some(self.id) && judged(later)).then_some(false)
    }
}

/// The keys one device has, and what it knows of the group's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct KeyRing {
    keys: BTreeMap<Key, EpochKeys>,
    known: BTreeMap<u32, Vec<Entry>>,
    /// By epoch.
    words: BTreeMap<u32, Word>,
}

impl KeyRing {
    fn empty() -> Self {
        KeyRing {
            keys: BTreeMap::new(),
            known: BTreeMap::new(),
            words: BTreeMap::new(),
        }
    }

    /// The ring of a group's founder: its key files are of version 5 from the first.
    pub fn new(keys: EpochKeys) -> Self {
        let first = GroupKey {
            firm: true,
            ..GroupKey::new(keys)
        };
        KeyRing::welcomed(vec![first]).expect("one key")
    }

    /// The keys a welcome gave. `None` without any.
    pub fn welcomed(keys: Vec<GroupKey>) -> Option<Self> {
        let mut ring = KeyRing::empty();
        for key in keys {
            let GroupKey { keys, retired, .. } = key;
            let entry = Entry {
                recipients: key.to,
                firm: key.firm,
                ..Entry::earlier(keys.epoch, keys.id, retired)
            };
            if let Some(read) = key.read {
                let id = keys.id;
                ring.words.insert(keys.epoch, Word { id, read, at: 0 });
            }
            ring.known.entry(keys.epoch).or_default().push(entry);
            ring.keys.insert(keys.id, keys);
        }
        ring.settle();
        (!ring.keys.is_empty()).then_some(ring)
    }

    /// The keys of a device that starts from key files it trusts as they are, each with its place
    /// on the route (restoring). `None` when none is sealed to it.
    pub fn from_files(files: Vec<(KeyFile, u64)>) -> Option<Self> {
        let mut ring = KeyRing::empty();
        for (file, at) in files {
            ring.take(file, None, at, None);
        }
        (!ring.keys.is_empty()).then_some(ring)
    }

    /// Every key this device has, oldest epoch first.
    pub fn all(&self) -> Vec<&EpochKeys> {
        let mut out: Vec<&EpochKeys> = self.keys.values().collect();
        out.sort_by_key(|k| (k.epoch, k.sync_key));
        out
    }

    fn entries(&self, epoch: u32) -> &[Entry] {
        self.known.get(&epoch).map_or(&[], Vec::as_slice)
    }

    /// The key of `entry`, if this device has it. What a key file calls its key is only what its
    /// writer says, so it may be the id of another epoch's: that is then not the key.
    fn key_of(&self, entry: &Entry) -> Option<&EpochKeys> {
        let keys = self.keys.get(entry.id.as_ref()?)?;
        (keys.epoch == entry.epoch).then_some(keys)
    }

    /// What is known of the key `id` of `epoch`: from the key file the group goes by, if it came in
    /// more than one ([`KeyRing::take`]).
    fn entry(&self, epoch: u32, id: &Key) -> Option<&Entry> {
        let with_id = self.entries(epoch).iter().filter(|e| e.id == Some(*id));
        with_id.min_by_key(|e| e.refused)
    }

    /// What is known of the key `id`, which this device has.
    fn held(&self, id: &Key) -> Option<&Entry> {
        self.entry(self.keys.get(id)?.epoch, id)
    }

    /// Who started the first of the epochs that `to` got the key of, one after another up to the
    /// current one: the later ones may only have gone by it. `None` when it didn't get the current
    /// key, or who started that epoch isn't known.
    pub fn first_sealed_by(&self, to: &Key) -> Option<Key> {
        let epochs = (0..=self.current_keys().epoch).rev();
        let in_use = epochs.map_while(|epoch| self.in_use(epoch));
        in_use.take_while(|e| e.went_to(to)).last()?.writer
    }

    /// The keys this device has of `epoch`, each with where files under it are refused from.
    pub fn of(&self, epoch: u32) -> Vec<(&EpochKeys, Option<u64>)> {
        let ids: BTreeSet<Key> = self.entries(epoch).iter().filter_map(|e| e.id).collect();
        let known = ids.iter().filter_map(|id| self.entry(epoch, id));
        let held = |e| Some((self.key_of(e)?, e.retired));
        known.filter_map(held).collect()
    }

    /// The order in which an epoch's keys came into use: the earlier ones first, whose place on
    /// the route isn't known, then by key file. Of two earlier ones nothing else is known of (an
    /// older version's welcome), the one with the smaller key comes last.
    fn order(&self, entry: &Entry) -> impl Ord + use<> {
        let key = self.key_of(entry).map(|k| k.sync_key);
        (
            entry.cursor,
            entry.ended.is_none(),
            entry.ended,
            Reverse(key),
        )
    }

    /// The key the group goes by in `epoch`. Of an epoch before the newest, the one the next epoch
    /// rests on: its key file is authentic under that one alone, whatever came after it, so every
    /// device needs it to go on. This device may not have it.
    fn in_use(&self, epoch: u32) -> Option<&Entry> {
        let next = epoch
            .checked_add(1)
            .filter(|next| self.known.contains_key(next));
        let next = next.and_then(|next| self.in_use(next));
        let good = |e: &&Entry| e.counts && !e.refused;
        let rests_on = next.and_then(|e| self.entry(epoch, &e.parent?));
        let rests_on = rests_on.filter(good);
        rests_on.or_else(|| {
            let counts = self.entries(epoch).iter().filter(good);
            counts.max_by_key(|e| (e.ended.is_none(), self.order(e)))
        })
    }

    /// The key in use in `epoch`, if this device has it.
    fn has_in_use(&self, epoch: u32) -> Option<(&Entry, &EpochKeys)> {
        let entry = self.in_use(epoch)?;
        Some((entry, self.key_of(entry)?))
    }

    /// The key this device writes with: the one in use in the newest epoch it has a key of, or the
    /// last it has of that one while it waits for that ([`KeyRing::lacking`]).
    fn newest(&self) -> (&Entry, &EpochKeys) {
        let held = |e| Some((e, self.key_of(e)?));
        let good = |(e, _): &(&Entry, &EpochKeys)| !e.refused;
        self.known
            .iter()
            .rev()
            .find_map(|(&epoch, entries)| {
                self.has_in_use(epoch).or_else(|| {
                    let held = entries.iter().filter_map(held).filter(good);
                    held.max_by_key(|(e, _)| (e.retired, self.order(e)))
                })
            })
            .or_else(|| self.known.values().flatten().rev().find_map(held))
            .expect("a device has a key")
    }

    /// What is known of the key this device writes with.
    pub fn current(&self) -> &Entry {
        self.newest().0
    }

    pub fn current_keys(&self) -> &EpochKeys {
        self.newest().1
    }

    /// The first key the group goes by that this device lacks, of its current epoch or a later
    /// one, with its epoch.
    pub fn lacking(&self) -> Option<(u32, &Entry)> {
        let from = self.current_keys().epoch;
        self.known.range(from..).find_map(|(&epoch, _)| {
            let entry = self.in_use(epoch)?;
            self.key_of(entry).is_none().then_some((epoch, entry))
        })
    }

    /// Whether an epoch that this device starts could count. Not when its welcome names keys of
    /// later epochs than that, which it refuses: the device that let it in goes by a line of older
    /// versions' keys that the group doesn't take.
    pub fn next_may_count(&self) -> bool {
        let next = self.current_keys().epoch.saturating_add(1);
        let later = self.known.range(next.saturating_add(1)..);
        !later.flat_map(|(_, entries)| entries).any(|e| e.earlier)
    }

    /// Where files under the key `id`, which this device has, are refused from.
    pub fn retired(&self, id: &Key) -> Option<u64> {
        self.held(id)?.retired
    }

    /// Whether the group goes by the key `id`, which this device has, in its epoch.
    pub fn goes_by(&self, id: &Key) -> bool {
        let in_use = self.held(id).and_then(|e| self.in_use(e.epoch));
        in_use.is_some_and(|e| e.id == Some(*id))
    }

    /// Where on the route the key file of the key `id`, which this device has, is.
    pub fn place(&self, id: &Key) -> Option<u64> {
        self.held(id)?.cursor
    }

    /// The epochs whose key in use came in a key file whose writer `by` says yes to, each with the
    /// key's id and the public keys it went to.
    pub fn started_by(&self, by: impl Fn(Key) -> bool) -> Vec<(u32, Key, Vec<Key>)> {
        let in_use = self
            .known
            .keys()
            .filter_map(|&e| Some((e, self.in_use(e)?)));
        let ours = in_use.filter(|(_, e)| e.writer.is_some_and(&by));
        ours.filter_map(|(epoch, e)| Some((epoch, e.id?, e.recipients.clone()?)))
            .collect()
    }

    /// Whether the phrase whose public key is `phrase` opens the group: a key in use came in a
    /// key file it wrote, and every one since went to it.
    pub fn opens_since_its_own(&self, phrase: &Key) -> bool {
        let in_use: Vec<&Entry> = self.known.keys().filter_map(|&e| self.in_use(e)).collect();
        let from = in_use.iter().rposition(|e| e.writer == Some(*phrase));
        from.is_some_and(|from| {
            let since = &in_use[from..];
            since
                .iter()
                .all(|e| e.recipients.as_ref().is_some_and(|r| r.contains(phrase)))
        })
    }

    /// The cursor of the first key file that names whom it went to; 0 when it isn't known where
    /// it is.
    pub fn first_named(&self) -> Option<u64> {
        let named = self.known.values().flatten();
        let named = named.filter(|e| e.recipients.is_some());
        named.map(|e| e.cursor.unwrap_or(0)).min()
    }

    /// Takes a key file this device read or wrote, at `at` on the route, authentic under the key
    /// `parent` of the epoch before, whoever it is sealed to. One that seals a key again counts
    /// only from `admitter`, the device that let this one in, if it says. Returns whether the
    /// group goes by the file, or did.
    pub fn take(
        &mut self,
        file: KeyFile,
        parent: Option<Key>,
        at: u64,
        admitter: Option<Key>,
    ) -> bool {
        if seals_again(&file) {
            return self.take_again(file, parent, at, admitter);
        }
        let entries = self.known.entry(file.epoch).or_default();
        let rests_on = |e: &Entry| e.parent.is_none() || parent.is_none() || e.parent == parent;
        let same = |e: &Entry| match file.id {
            Some(id) if e.id == Some(id) => rests_on(e) && e.may_be_of(&file),
            Some(_) => e.id.is_none() && e.cursor == Some(at),
            None => e.cursor == Some(at),
        };
        let index = match entries.iter().position(same) {
            Some(index) => index,
            None => {
                entries.push(Entry {
                    epoch: file.epoch,
                    ..Entry::default()
                });
                entries.len() - 1
            }
        };
        let entry = &mut entries[index];
        entry.on_route = true;
        entry.id = entry.id.or(file.id);
        // The first key file of a key says whom it went to: on a route made again, two devices may
        // put it back.
        if entry.cursor.is_none_or(|cursor| at <= cursor) {
            entry.cursor = Some(at);
            entry.by = file.writer;
            entry.writer = file.writer.filter(|_| file.proven);
            entry.doubted = !file.proven;
            entry.recipients = file.recipients;
            entry.read_to = file.read_to;
            entry.firm = file.firm;
            entry.cheated.clear();
            entry.unchecked = None;
            entry.parent = parent;
        }
        if let Some(keys) = file.keys {
            self.keys.insert(keys.id, keys);
        }
        self.settle();
        !self.entries(file.epoch)[index].refused
    }

    /// Works out whom the key files of version 5 cheated whose key this device, with public key
    /// `own`, has by now, and what follows. `taken` is the one it just took, with its place on the
    /// route; `cheated_in` is [`super::keys::cheated_in`].
    pub fn check(
        &mut self,
        own: &Key,
        (at, taken): (u64, &[u8]),
        cheated_in: impl Fn(&EpochKeys, &[u8]) -> Vec<Key>,
    ) {
        for entry in self.known.values_mut().flatten().filter(|e| e.firm) {
            entry.names_us = entry.owed_to(own);
            let new = (entry.cursor == Some(at)).then(|| taken.to_vec());
            let Some(file) = new.or(entry.unchecked.take()) else {
                continue;
            };
            // As `key_of`: another epoch's key may go by the same id.
            let keys = entry.id.and_then(|id| self.keys.get(&id));
            match keys.filter(|keys| keys.epoch == entry.epoch) {
                Some(keys) => {
                    entry.cheated = cheated_in(keys, &file).into_iter().collect();
                }
                None => entry.unchecked = Some(file),
            }
        }
        self.settle();
    }

    /// What a device with public key `own`, which a key file named and didn't give its key, needs
    /// to replace that key: the key of the epoch before, and whom the file named.
    pub fn replaceable(&self, own: &Key) -> Option<(&EpochKeys, &[Key])> {
        let (_, entry) = self.lacking().filter(|(_, e)| e.owed_to(own))?;
        let before = self.keys.get(&entry.parent?)?;
        Some((before, entry.recipients.as_deref()?))
    }

    /// Whether the device with public key `own` is owed the key `id` of `epoch`, which the group
    /// goes by, and doesn't have it.
    pub fn owes(&self, epoch: u32, id: &Key, own: &Key) -> bool {
        let entry = self.entry(epoch, id);
        entry.is_some_and(|e| !e.refused && self.key_of(e).is_none() && e.owed_to(own))
    }

    /// Whether the key `id`, which this device has, is firm.
    pub fn is_firm(&self, id: &Key) -> bool {
        self.held(id).is_some_and(|e| e.firm)
    }

    /// Takes a key sealed again ([`seals_again`]).
    fn take_again(
        &mut self,
        file: KeyFile,
        parent: Option<Key>,
        at: u64,
        admitter: Option<Key>,
    ) -> bool {
        // Another device's.
        let Some(keys) = file.keys else {
            return true;
        };
        if admitter.is_none() || file.writer != admitter {
            return false;
        }
        let entries = self.known.entry(file.epoch).or_default();
        if !entries.iter().any(|e| e.id == Some(keys.id)) {
            // The one whose key file doesn't name its key, or whose key file isn't on the route.
            let unnamed = entries.iter_mut().filter(|e| e.id.is_none() && e.counts);
            match unnamed.max_by_key(|e| e.cursor) {
                Some(entry) => entry.id = Some(keys.id),
                None => entries.push(Entry {
                    epoch: file.epoch,
                    id: Some(keys.id),
                    parent,
                    ..Entry::default()
                }),
            }
        }
        // One that a key file cheated of it gets it from anyone, replaced or not, and can tell.
        let owed = entries.iter().any(|e| e.id == Some(keys.id) && e.names_us);
        let (id, read) = (keys.id, file.read_to.filter(|_| !owed));
        self.keys.insert(id, keys);
        if let Some(read) = read {
            let read = read.min(at);
            self.follow(file.epoch, Word { id, read, at }, parent);
        }
        self.settle();
        true
    }

    /// Takes the word of the device that let this one in on a key of `epoch` that rests on
    /// `parent`, and so on the keys it rests on. It may go by others than before: what this device
    /// knows from its welcome of an epoch it now says otherwise of, and of those after, was wrong.
    fn follow(&mut self, epoch: u32, word: Word, parent: Option<Key>) {
        let mut line = Some((epoch, word.id, parent));
        while let Some((epoch, id, parent)) = line {
            // An older one may be put up again.
            let last = self.words.get(&epoch);
            if last.is_some_and(|last| (last.read, last.at) >= (word.read, word.at)) {
                break;
            }
            if self.in_use(epoch).is_some_and(|e| e.id != Some(id)) {
                for entry in self.known.range_mut(epoch..).flat_map(|(_, e)| e) {
                    entry.earlier = false;
                    entry.ended = None;
                }
            }
            self.words.insert(epoch, Word { id, ..word });
            line = epoch.checked_sub(1).zip(parent).map(|(before, id)| {
                let parent = self.entry(before, &id).and_then(|e| e.parent);
                (before, id, parent)
            });
        }
    }

    /// Works out from what is known of each key which ones the group goes by, and from where on
    /// each one is replaced: epoch by epoch, each epoch's key files in the order of the route.
    fn settle(&mut self) {
        for entry in self.known.values_mut().flatten() {
            entry.counts = false;
            entry.refused = false;
            entry.retired = entry.ended;
        }
        let epochs: Vec<u32> = self.known.keys().copied().collect();
        // Every epoch before the newest earlier one was over: only its earlier keys count.
        let over = |(epoch, entries): (&u32, &Vec<Entry>)| {
            entries.iter().any(|e| e.earlier).then_some(*epoch)
        };
        let over = self.known.iter().filter_map(over).max();
        for epoch in epochs {
            let mut order: Vec<usize> = (0..self.entries(epoch).len()).collect();
            order.sort_by(|&a, &b| {
                let entries = self.entries(epoch);
                self.order(&entries[a]).cmp(&self.order(&entries[b]))
            });
            let mut line: Option<usize> = None;
            // A key file of version 3 went to others: whom it went to only they know, but not to
            // this device, so they refuse a later one that does.
            let mut without_us = false;
            // A key that only came sealed again ([`KeyRing::take_again`]), until a key file counts.
            let mut only_given: Vec<usize> = Vec::new();
            // Not of a key whose key file names this device, which can tell by itself, nor of one
            // of an older version: whoever goes by that may not read the firm ones, and the first
            // of the two on the route counts, as any device can see.
            let says = |w: &Word| {
                let its = || self.entries(epoch).iter().filter(|e| e.id == Some(w.id));
                its().any(|e| e.firm) && !its().any(|e| e.names_us)
            };
            let word = self.words.get(&epoch).filter(|w| says(w)).copied();
            for i in order {
                let entry = self.entries(epoch)[i].clone();
                let on = |parent: Key| self.entry(epoch.saturating_sub(1), &parent);
                let rests_on_refused = entry.parent.and_then(on).is_some_and(|e| e.refused);
                let Some(at) = entry.cursor else {
                    if !entry.earlier && rests_on_refused {
                        self.at(epoch, i).refuse();
                        continue;
                    }
                    if !entry.earlier {
                        only_given.push(i);
                    }
                    line = Some(i);
                    self.at(epoch, i).counts = true;
                    continue;
                };
                // Nor may it rest on a key that another of its epoch replaced before: a device
                // which that one left out still has it.
                let rests_on_replaced = entry.parent.is_some_and(|parent| {
                    let before = self.entries(epoch.saturating_sub(1));
                    let on = self.entry(epoch.saturating_sub(1), &parent);
                    let good = before.iter().filter(|e| e.counts && !e.refused);
                    let mut by_then = good.filter(|e| e.cursor.is_none_or(|c| c < at));
                    on.is_some_and(|on| by_then.any(|e| self.order(e) > self.order(on)))
                });
                let late = !entry.earlier && over.is_some_and(|over| epoch < over);
                let rests_on_firm = entry.parent.and_then(on).is_some_and(|e| e.firm);
                let older = rests_on_firm && !entry.firm;
                if rests_on_refused || rests_on_replaced || late || older {
                    self.at(epoch, i).refuse();
                    continue;
                }
                let unnamed = entry.writer.is_some() && entry.recipients.is_none();
                if let Some(line) = line {
                    let before = &self.entries(epoch)[line];
                    if entry.id.is_none() {
                        // Of the epoch's first key file, or of one that can't be told from it.
                        without_us |= unnamed && before.cursor.is_none();
                        continue;
                    }
                    if entry.ended.is_some() && before.ended.is_none() {
                        // Replaced long before, by the one in use.
                        self.at(epoch, i).counts = true;
                        continue;
                    }
                    let held = self.key_of(&entry).is_some();
                    let ours = !entry.earlier && held;
                    let was_given = before.cursor.is_none() && !before.earlier;
                    let off_route = before.cursor.is_none() && !before.on_route;
                    let said = word.and_then(|word| word.replaces(before, &entry));
                    let stays = if let Some(replaces) = said {
                        !replaces
                    } else if entry.firm && was_given {
                        false
                    } else if entry.firm && off_route {
                        !held
                    } else if entry.firm && before.firm {
                        !before.gives_way(&entry, self.key_of(before).is_some())
                    } else if entry.firm || before.firm {
                        true
                    } else {
                        (without_us && ours) || !before.allows(&entry)
                    };
                    if stays {
                        self.at(epoch, i).refuse();
                        continue;
                    }
                    self.at(epoch, line).retire(at);
                    for given in only_given.drain(..) {
                        self.at(epoch, given).refuse();
                    }
                }
                without_us |= unnamed;
                line = Some(i);
                self.at(epoch, i).counts = true;
                self.began(epoch, at, entry.parent);
            }
        }
    }

    fn at(&mut self, epoch: u32, index: usize) -> &mut Entry {
        &mut self.known.get_mut(&epoch).expect("an epoch known")[index]
    }

    /// Epoch `epoch` had begun at `at` on the route, with a key file that is authentic under the
    /// key `parent`: every older epoch's key was replaced by then. One whose own key file comes
    /// after that never counted, unless the epoch rests on it (on a route made again, where key
    /// files are put back in any order).
    fn began(&mut self, epoch: u32, at: u64, parent: Option<Key>) {
        let mut line = parent;
        for entries in self.known.range_mut(..epoch).rev().map(|(_, e)| e) {
            let mut before = None;
            for entry in entries {
                entry.retire(at);
                if line.is_some() && entry.id == line {
                    before = entry.parent;
                } else if entry.cursor.is_some_and(|c| c >= at) {
                    entry.refuse();
                }
            }
            line = before;
        }
    }

    /// Notes that the key `id`, which this device has, was given to the devices with public keys
    /// `to`.
    pub fn gave(&mut self, id: &Key, to: impl IntoIterator<Item = Key>) {
        let to: Vec<Key> = to.into_iter().collect();
        let epoch = self.keys.get(id).map(|keys| keys.epoch);
        let entries = epoch.and_then(|epoch| self.known.get_mut(&epoch));
        for entry in entries.into_iter().flatten() {
            if entry.id == Some(*id) {
                entry.given.extend(&to);
            }
        }
    }

    /// The keys a welcome gives, but for the oldest past `max`: every one but the refused, from
    /// where files under each are refused, and whom the one in use went to.
    pub fn to_give(&self, max: usize, read: u64) -> Vec<GroupKey> {
        let current = self.current_keys().id;
        // A device let in a moment ago has it from the one that let it in.
        let words = self.words.values().filter(|w| w.id == current);
        let read = words.map(|w| w.read).fold(read, u64::max);
        let mut out: Vec<GroupKey> = Vec::new();
        for entry in self.known.values().flatten().filter(|e| !e.refused) {
            let Some(keys) = self.key_of(entry) else {
                continue;
            };
            out.push(GroupKey {
                keys: keys.clone(),
                retired: entry.retired,
                to: entry.recipients.clone().filter(|_| keys.id == current),
                read: (keys.id == current).then_some(read),
                firm: entry.firm,
            });
        }
        // The current epoch's key in use last, so it always goes.
        out.sort_by_key(|k| (k.keys.epoch, k.keys.id == current));
        out.split_off(out.len().saturating_sub(max))
    }

    /// The oldest key in use whose key file a route made again lacks, after the key of the epoch
    /// before, which it is written under.
    pub fn off_route(&self) -> Option<(&EpochKeys, &EpochKeys)> {
        self.known.keys().find_map(|&epoch| {
            let (_, keys) = self.has_in_use(epoch).filter(|(e, _)| !e.on_route)?;
            Some((self.has_in_use(epoch.checked_sub(1)?)?.1, keys))
        })
    }

    /// The oldest key in use that some of `devices` (public keys) don't have: those its key file
    /// cheated, and those that have the one in use before it and that `waits` says yes to, by the
    /// key's epoch and id and the device. One that `reads_firm` says no to reads no key file of
    /// version 5, so it has a firm key only once it was given it.
    pub fn lacked_by(
        &self,
        devices: &[Key],
        waits: impl Fn(u32, &Key, &Key) -> bool,
        reads_firm: impl Fn(&Key) -> bool,
    ) -> Option<Lacked<'_>> {
        let reached = |e: &Entry, to: &Key| {
            e.reached(to) && (!e.firm || reads_firm(to) || e.given.contains(to))
        };
        self.known.keys().find_map(|&epoch| {
            let (earlier, before) = self.has_in_use(epoch.checked_sub(1)?)?;
            // One replaced since, too: whom it cheated can't tell without it which of the later
            // key files may replace it.
            let replaced = self.entries(epoch).iter().find_map(|e| {
                let keys = self.key_of(e).filter(|_| e.counts && !e.refused)?;
                let before = self.keys.get(&e.parent?)?;
                let cheated = |to: &&Key| e.cheated.contains(*to) && !e.given.contains(*to);
                let by: Vec<Key> = devices.iter().filter(cheated).copied().collect();
                (!by.is_empty()).then_some(Lacked { before, keys, by })
            });
            if replaced.is_some() {
                return replaced;
            }
            let (entry, keys) = self.has_in_use(epoch)?;
            let due = |to: &Key| {
                entry.cheated.contains(to) || (reached(earlier, to) && waits(epoch, &keys.id, to))
            };
            let lacks = |to: &&Key| !reached(entry, to) && due(to);
            let by: Vec<Key> = devices.iter().filter(lacks).copied().collect();
            (!by.is_empty()).then_some(Lacked { before, keys, by })
        })
    }

    /// The route lost its data: what counts on the new one is written under the keys in use, and
    /// nothing under an older epoch's.
    pub fn route_lost(&mut self) {
        let newest = self.current_keys().epoch;
        let kept: BTreeMap<u32, Vec<Entry>> = self
            .known
            .iter()
            .filter_map(|(&epoch, entries)| {
                let last = entries
                    .iter()
                    .filter(|e| self.key_of(e).is_some() && !e.refused);
                let kept = self
                    .has_in_use(epoch)
                    .map(|(entry, _)| entry)
                    .or_else(|| last.max_by_key(|e| (e.retired, self.order(e))))?;
                let replaced = epoch < newest || kept.retired.is_some();
                // Whoever puts it back may name fewer than have it.
                let had = kept.recipients.iter().flatten();
                let had = had.filter(|to| !kept.cheated.contains(*to));
                let given = kept.given.iter().chain(had).copied().collect();
                let kept = Entry {
                    given,
                    cursor: None,
                    read_to: None,
                    earlier: true,
                    ended: replaced.then_some(0),
                    on_route: false,
                    // Each puts back what the group lacks, sealed to every device.
                    cheated: BTreeSet::new(),
                    unchecked: None,
                    ..kept.clone()
                };
                Some((epoch, vec![kept]))
            })
            .collect();
        if kept.is_empty() {
            return;
        }
        self.known = kept;
        // Their places on the route mean nothing on the new one.
        self.words.clear();
        let named: BTreeSet<Key> = self.known.values().flatten().filter_map(|e| e.id).collect();
        self.keys.retain(|id, _| named.contains(id));
        self.settle();
    }

    /// The ring for the device to save, without the keys: those go in the keychain, and each is
    /// named here by its id.
    pub fn save(&self) -> Value {
        let name = |k: &Option<Key>| k.map(|k| b64(&k));
        let list = |keys: &mut dyn Iterator<Item = &Key>| -> Vec<String> {
            keys.map(|k| b64(k)).collect()
        };
        let entries = self.known.iter().flat_map(|(epoch, entries)| {
            entries.iter().map(move |e| {
                json!({
                    "epoch": epoch,
                    "id": name(&e.id),
                    "cursor": e.cursor,
                    "writer": name(&e.writer),
                    "recipients": e.recipients.as_ref().map(|r| list(&mut r.iter())),
                    "read_to": e.read_to,
                    "parent": name(&e.parent),
                    "given": list(&mut e.given.iter()),
                    "earlier": e.earlier,
                    "ended": e.ended,
                    "on_route": e.on_route,
                    "firm": e.firm,
                    "doubted": e.doubted,
                    "by": name(&e.by),
                    "cheated": list(&mut e.cheated.iter()),
                    "unchecked": e.unchecked.as_ref().map(|bytes| b64(bytes)),
                    "names_us": e.names_us,
                })
            })
        });
        let words = self.words.iter();
        let words = words.map(|(epoch, w)| json!([epoch, b64(&w.id), w.read, w.at]));
        json!({
            "known": entries.collect::<Vec<Value>>(),
            "words": words.collect::<Vec<Value>>(),
        })
    }

    /// The ring [`KeyRing::save`] made, with the keys the keychain gives back. A key it doesn't
    /// name isn't held: the keychain may have one whose key file this device hadn't noted yet
    /// when it stopped, and reads again.
    pub fn load(saved: &Value, keys: Vec<EpochKeys>) -> Option<KeyRing> {
        let mut ring = KeyRing::empty();
        for o in saved["known"].as_array()? {
            let epoch = u32::try_from(o["epoch"].as_u64()?).ok()?;
            let entry = Entry {
                epoch,
                id: optional(&o["id"], key)?,
                cursor: o["cursor"].as_u64(),
                writer: optional(&o["writer"], key)?,
                recipients: optional(&o["recipients"], key_list)?,
                read_to: o["read_to"].as_u64(),
                parent: optional(&o["parent"], key)?,
                given: key_list(&o["given"])?.into_iter().collect(),
                earlier: o["earlier"].as_bool()?,
                ended: o["ended"].as_u64(),
                on_route: o["on_route"].as_bool()?,
                // State saved before the key files of version 5 has none of them.
                firm: o.get("firm").map_or(Some(false), Value::as_bool)?,
                doubted: o.get("doubted").map_or(Some(false), Value::as_bool)?,
                cheated: match o.get("cheated") {
                    None => BTreeSet::new(),
                    Some(cheated) => key_list(cheated)?.into_iter().collect(),
                },
                by: o.get("by").map_or(Some(None), |by| optional(by, key))?,
                unchecked: o.get("unchecked").and_then(Value::as_str).and_then(unb64),
                names_us: o.get("names_us").map_or(Some(false), Value::as_bool)?,
                ..Entry::default()
            };
            ring.known.entry(epoch).or_default().push(entry);
        }
        // Nor has it these.
        for word in saved.get("words").map_or(Some(&vec![]), Value::as_array)? {
            let epoch = u32::try_from(word[0].as_u64()?).ok()?;
            let word = Word {
                id: key(&word[1])?,
                read: word[2].as_u64()?,
                at: word[3].as_u64()?,
            };
            ring.words.insert(epoch, word);
        }
        let named = keys.into_iter();
        let named = named.filter(|k| ring.entry(k.epoch, &k.id).is_some());
        ring.keys = named.map(|k| (k.id, k)).collect();
        ring.settle();
        (!ring.keys.is_empty()).then_some(ring)
    }

    /// The ring of state saved before it was one: the keychain's `keys`, and where each came from
    /// (`origins`) by its epoch and its place among the epoch's keys in the order of their sync
    /// keys. Without origins, every older epoch's key was replaced before `cursor`, up to which
    /// the device had read.
    pub fn load_origins(
        origins: Option<&Vec<Value>>,
        keys: Vec<EpochKeys>,
        cursor: u64,
    ) -> Option<Self> {
        let mut ring = KeyRing::welcomed(keys.into_iter().map(GroupKey::new).collect())?;
        let Some(origins) = origins else {
            let newest = *ring.known.keys().next_back()?;
            for entry in ring.known.range_mut(..newest).flat_map(|(_, e)| e) {
                entry.ended = Some(cursor);
            }
            ring.settle();
            return Some(ring);
        };
        for o in origins {
            let epoch = u32::try_from(o["epoch"].as_u64()?).ok()?;
            let index = usize::try_from(o["index"].as_u64()?).ok()?;
            let writer = optional(&o["writer"], key)?;
            let recipients = optional(&o["recipients"], key_list)?;
            let mut ids: Vec<&EpochKeys> =
                ring.keys.values().filter(|k| k.epoch == epoch).collect();
            ids.sort_by_key(|k| k.sync_key);
            let Some(id) = ids.get(index).map(|k| k.id) else {
                continue;
            };
            let mut entries = ring.known.values_mut().flatten();
            let Some(entry) = entries.find(|e| e.id == Some(id)) else {
                continue;
            };
            entry.cursor = o["cursor"].as_u64();
            entry.writer = writer;
            entry.recipients = recipients;
            entry.ended = o["retired"].as_u64();
            // Replaced at its own key file or before: it never counted.
            if entry
                .cursor
                .is_some_and(|c| entry.ended.is_some_and(|r| r <= c))
            {
                entry.ended = Some(0);
            }
        }
        ring.settle();
        Some(ring)
    }
}

/// A key saved as base64url.
fn key(v: &Value) -> Option<Key> {
    key_from(v.as_str()?)
}

fn key_list(v: &Value) -> Option<Vec<Key>> {
    v.as_array()?.iter().map(key).collect()
}

/// `Some(None)` for null, `None` for a value `read` can't.
fn optional<T>(v: &Value, read: impl Fn(&Value) -> Option<T>) -> Option<Option<T>> {
    match v {
        Value::Null => Some(None),
        v => Some(Some(read(v)?)),
    }
}

#[cfg(test)]
mod tests {
    use super::super::crypto::fake::FakeCrypto;
    use super::*;

    /// This device's public key in these tests, and three others'.
    const ME: Key = [1; 32];
    const A: Key = [2; 32];
    const B: Key = [3; 32];
    const GONE: Key = [9; 32];

    /// One of the keys of `epoch`: `n` says which.
    fn epoch_key(epoch: u32, n: u8) -> EpochKeys {
        EpochKeys::derive(&FakeCrypto::default(), epoch, [n + 100; 32])
    }

    /// The key file (version 4) that gives `keys` to `to`, as this device reads it.
    fn file(keys: &EpochKeys, writer: Key, to: &[Key]) -> KeyFile {
        KeyFile {
            epoch: keys.epoch,
            keys: to.contains(&ME).then(|| keys.clone()),
            id: Some(keys.id),
            writer: Some(writer),
            recipients: Some(to.to_vec()),
            read_to: Some(0),
            firm: false,
            proven: true,
        }
    }

    /// The same as one of version 3, whose recipients only they can read.
    fn file_v3(keys: &EpochKeys, writer: Key, to: &[Key]) -> KeyFile {
        let ours = to.contains(&ME);
        KeyFile {
            id: ours.then_some(keys.id),
            recipients: ours.then(|| to.to_vec()),
            read_to: None,
            ..file(keys, writer, to)
        }
    }

    /// The ring of a group whose first key isn't firm.
    fn older(first: EpochKeys) -> KeyRing {
        KeyRing::welcomed(vec![GroupKey::new(first)]).unwrap()
    }

    /// A ring that starts with epoch 1's key, and that key.
    fn ring() -> (KeyRing, EpochKeys) {
        let first = epoch_key(1, 1);
        (older(first.clone()), first)
    }

    /// What of `ring` doesn't depend on the order it learned it in.
    fn facts(ring: &KeyRing) -> Vec<(u32, Option<Key>, bool, Option<u64>)> {
        let mut out: Vec<_> = ring
            .known
            .iter()
            .flat_map(|(&epoch, entries)| {
                entries
                    .iter()
                    .map(move |e| (epoch, e.id, e.refused, e.retired))
            })
            .collect();
        out.sort();
        out
    }

    #[test]
    fn a_later_key_file_counts_only_from_a_recipient_and_to_no_one_left_out() {
        let (start, first) = ring();
        let two = epoch_key(2, 1);
        let mut ring = start;
        assert!(ring.take(file(&two, A, &[ME, A, B]), Some(first.id), 5, None));
        assert_eq!(ring.current_keys(), &two);
        // From a device the first left out, or going to one: refused.
        for (n, writer, to) in [(2, GONE, vec![ME, GONE]), (3, A, vec![ME, A, GONE])] {
            let other = epoch_key(2, n);
            assert!(!ring.take(file(&other, writer, &to), Some(first.id), 6, None));
            assert_eq!(ring.retired(&other.id), Some(0));
            assert_eq!(ring.current_keys(), &two);
        }
        // From one of its devices to some of them: the group goes by it from there on.
        let narrower = epoch_key(2, 4);
        assert!(ring.take(file(&narrower, B, &[ME, B]), Some(first.id), 8, None));
        assert_eq!(ring.current_keys(), &narrower);
        assert_eq!(ring.retired(&two.id), Some(8));
        assert_eq!(ring.retired(&first.id), Some(5));
        // And it decides from now on: A, which it left out, adds none.
        let from_a = epoch_key(2, 5);
        assert!(!ring.take(file(&from_a, A, &[ME, A]), Some(first.id), 9, None));
        assert_eq!(ring.current_keys(), &narrower);
    }

    // N1: a device removed as epoch 3 began can still write a key file for epoch 2.
    #[test]
    fn a_key_file_of_an_epoch_that_is_over_never_counts() {
        let (mut ring, first) = ring();
        let (two, three) = (epoch_key(2, 1), epoch_key(3, 1));
        assert!(ring.take(file(&two, A, &[ME, A, GONE]), Some(first.id), 5, None));
        assert!(ring.take(file(&three, A, &[ME, A]), Some(two.id), 7, None));
        let late = epoch_key(2, 2);
        assert!(!ring.take(file(&late, GONE, &[ME, A, GONE]), Some(first.id), 8, None));
        assert_eq!(ring.retired(&late.id), Some(0));
        // Nor does an epoch started on it.
        let on_late = epoch_key(3, 2);
        assert!(!ring.take(file(&on_late, GONE, &[ME, A, GONE]), Some(late.id), 9, None));
        assert_eq!(ring.current_keys(), &three);
        assert_eq!(ring.retired(&two.id), Some(7));
        assert_eq!(ring.retired(&three.id), None);
    }

    // N6: the first key file of an epoch may be a removed device's, under a writer it made up.
    // The group's own doesn't follow it, so whoever it went to goes on together, and an epoch
    // started from it leaves the made-up device out for good.
    #[test]
    fn a_made_up_writer_gets_no_key_after_the_epoch_it_started() {
        let (mut ring, first) = ring();
        let theirs = epoch_key(2, 7);
        assert!(ring.take(file(&theirs, GONE, &[ME, A, GONE]), Some(first.id), 5, None));
        let three = epoch_key(3, 1);
        assert!(ring.take(file(&three, A, &[ME, A]), Some(theirs.id), 6, None));
        let again = epoch_key(3, 7);
        assert!(!ring.take(file(&again, GONE, &[ME, A, GONE]), Some(theirs.id), 7, None));
        assert_eq!(ring.current_keys(), &three);
    }

    #[test]
    fn the_route_decides_whatever_order_key_files_are_read_in() {
        let first = epoch_key(1, 1);
        let (two, narrower, three) = (epoch_key(2, 1), epoch_key(2, 2), epoch_key(3, 1));
        let late = epoch_key(2, 3);
        let files = [
            (file(&two, A, &[ME, A, B]), first.id, 5),
            (file(&narrower, B, &[ME, B]), first.id, 6),
            (file(&three, B, &[ME, B]), narrower.id, 7),
            (file(&late, B, &[ME, B]), first.id, 8),
        ];
        let read = |order: [usize; 4]| {
            let mut ring = older(first.clone());
            for i in order {
                let (file, parent, at) = files[i].clone();
                ring.take(file, Some(parent), at, None);
            }
            ring
        };
        let in_order = read([0, 1, 2, 3]);
        assert_eq!(in_order.current_keys(), &three);
        assert_eq!(in_order.retired(&late.id), Some(0));
        let goes_by = [&first, &two, &narrower, &late, &three].map(|k| in_order.goes_by(&k.id));
        assert_eq!(goes_by, [true, false, true, false, true]);
        for order in [[3, 2, 1, 0], [2, 0, 3, 1], [1, 3, 0, 2], [0, 3, 2, 1]] {
            let ring = read(order);
            assert_eq!(facts(&ring), facts(&in_order), "{order:?}");
            assert_eq!(ring.current_keys(), &three, "{order:?}");
        }
    }

    // A device about to be removed starts the next epoch with the sync key of the one before.
    #[test]
    fn an_epoch_with_an_older_epochs_sync_key_leaves_that_epochs_key_alone() {
        let (mut ring, first) = ring();
        let same = epoch_key(2, 1);
        assert_eq!(same.sync_key, first.sync_key);
        assert!(ring.take(file(&same, GONE, &[ME, A, GONE]), Some(first.id), 5, None));
        assert_eq!(ring.of(1), [(&first, Some(5))]);
        assert_eq!(ring.current_keys(), &same);
        assert_eq!(ring.retired(&same.id), None);
        let narrower = epoch_key(2, 2);
        assert!(ring.take(file(&narrower, A, &[ME, A]), Some(first.id), 6, None));
        assert_eq!(ring.current_keys(), &narrower);
    }

    // The id is only what the writer calls the key: every device of the epoch before can read it,
    // and has the older key it may name.
    #[test]
    fn a_key_file_that_calls_its_key_by_an_older_ones_id_brings_no_key() {
        let (mut ring, first) = ring();
        let named_wrong = KeyFile {
            id: Some(first.id),
            ..file(&epoch_key(2, 1), GONE, &[GONE])
        };
        assert!(ring.take(named_wrong, Some(first.id), 5, None));
        assert_eq!(ring.of(2), []);
        assert_eq!(ring.lacking().map(|(epoch, _)| epoch), Some(2));
        assert_eq!(ring.retired(&first.id), Some(5));
    }

    #[test]
    fn a_refused_key_file_that_calls_its_key_by_a_newer_ones_id_changes_nothing_of_that() {
        let (mut ring, first) = ring();
        let (two, three) = (epoch_key(2, 1), epoch_key(3, 1));
        assert!(ring.take(file(&two, A, &[ME, A, GONE]), Some(first.id), 5, None));
        assert!(ring.take(file(&three, A, &[ME, A]), Some(two.id), 6, None));
        let named_wrong = KeyFile {
            id: Some(three.id),
            ..file(&epoch_key(2, 2), GONE, &[GONE])
        };
        assert!(!ring.take(named_wrong, Some(first.id), 7, None));
        assert_eq!(ring.retired(&three.id), None);
        assert_eq!(ring.place(&three.id), Some(6));
        assert!(ring.goes_by(&three.id));
        ring.gave(&three.id, [B]);
        assert!(ring.current().went_to(&B));
        let keys = ring.all().into_iter().cloned().collect();
        assert_eq!(KeyRing::load(&ring.save(), keys), Some(ring));
    }

    // The admitter seals this device keys that no key file started, and an epoch rests on them.
    #[test]
    fn a_key_that_only_came_sealed_again_gives_way_to_a_key_file_of_its_epoch() {
        let first = epoch_key(1, 1);
        let (given, three, four) = (epoch_key(2, 7), epoch_key(3, 7), epoch_key(4, 7));
        let ours = epoch_key(2, 1);
        let files = [
            (file(&given, GONE, &[ME]), first.id, 5),
            (file(&three, GONE, &[ME]), given.id, 6),
            (file(&four, GONE, &[ME, A, GONE]), three.id, 7),
            (file(&ours, A, &[ME, A]), first.id, 8),
        ];
        let read = |order: &[usize]| {
            let mut ring = older(first.clone());
            for i in order {
                let (file, parent, at) = files[*i].clone();
                ring.take(file, Some(parent), at, Some(GONE));
            }
            ring
        };
        // Without one it goes by them: the key file may have been on an older route.
        assert_eq!(read(&[0, 1, 2]).current_keys(), &four);
        for order in [[0, 1, 2, 3], [0, 1, 3, 2], [3, 0, 1, 2]] {
            let ring = read(&order);
            assert_eq!(ring.current_keys(), &ours, "{order:?}");
            for key in [&given, &three, &four] {
                assert_eq!(ring.retired(&key.id), Some(0), "{order:?}");
            }
        }
    }

    #[test]
    fn a_key_sent_on_two_keys_counts_by_the_one_the_group_goes_by() {
        let (two, refused, three) = (epoch_key(2, 1), epoch_key(2, 2), epoch_key(3, 1));
        let first = epoch_key(1, 1);
        let files = [
            (file(&two, A, &[ME, A, GONE]), first.id, 5),
            (file(&refused, GONE, &[ME, B, GONE]), first.id, 6),
            (file(&three, GONE, &[ME, A, GONE]), refused.id, 7),
            (file(&three, GONE, &[ME, A, GONE]), two.id, 8),
        ];
        for order in [[0, 1, 2, 3], [3, 2, 1, 0], [2, 0, 3, 1]] {
            let mut ring = older(first.clone());
            for i in order {
                let (file, parent, at) = files[i].clone();
                ring.take(file, Some(parent), at, None);
            }
            assert_eq!(ring.current_keys(), &three, "{order:?}");
            assert_eq!(ring.place(&three.id), Some(8), "{order:?}");
            assert_eq!(ring.of(3), [(&three, None)], "{order:?}");
            assert_eq!(ring.retired(&two.id), Some(8), "{order:?}");
            assert_eq!(ring.retired(&refused.id), Some(0), "{order:?}");
            let keys = ring.all().into_iter().cloned().collect();
            assert_eq!(KeyRing::load(&ring.save(), keys), Some(ring));
        }
    }

    // N3, N5: only the device that let this one in seals it a key again.
    #[test]
    fn a_key_sealed_again_counts_only_from_the_device_that_let_this_one_in() {
        let (start, first) = ring();
        let two = epoch_key(2, 1);
        let mut waiting = start;
        assert!(waiting.take(file(&two, A, &[A, B]), Some(first.id), 5, Some(A)));
        assert_eq!(waiting.lacking().map(|(epoch, _)| epoch), Some(2));
        assert_eq!(waiting.current_keys(), &first);
        let again = |writer| file(&two, writer, &[ME]);
        assert!(seals_again(&again(A)));
        assert!(!waiting.take(again(B), Some(first.id), 6, Some(A)));
        assert!(!waiting.take(again(A), Some(first.id), 6, None));
        assert!(waiting.lacking().is_some());
        // One sealed to another waiting device says nothing to this one.
        assert!(waiting.take(file(&two, A, &[GONE]), Some(first.id), 7, Some(A)));
        assert!(waiting.lacking().is_some());
        assert!(waiting.take(again(A), Some(first.id), 8, Some(A)));
        assert!(waiting.lacking().is_none());
        assert_eq!(waiting.current_keys(), &two);
        // Where the epoch began stays its own key file's place.
        assert_eq!(waiting.current().cursor, Some(5));
        assert_eq!(waiting.retired(&first.id), Some(5));
    }

    #[test]
    fn a_key_sealed_again_goes_with_the_key_file_that_doesnt_name_its_key() {
        let (mut ring, first) = ring();
        let two = epoch_key(2, 1);
        assert!(ring.take(file_v3(&two, A, &[A, B]), Some(first.id), 5, Some(A)));
        assert!(ring.take(file(&two, A, &[ME]), Some(first.id), 6, Some(A)));
        assert_eq!(ring.current_keys(), &two);
        assert_eq!(ring.entries(2).len(), 1);
        assert_eq!(ring.current().cursor, Some(5));
    }

    // A key file of version 3 not sealed to this device may allow no later one that is.
    #[test]
    fn a_key_that_comes_after_one_that_went_to_others_alone_is_refused() {
        let (mut ring, first) = ring();
        let two = epoch_key(2, 1);
        assert!(ring.take(file_v3(&two, A, &[A, B]), Some(first.id), 5, None));
        let theirs = epoch_key(2, 2);
        assert!(!ring.take(file_v3(&theirs, GONE, &[ME, GONE]), Some(first.id), 6, None));
        assert_eq!(ring.current_keys(), &first);
        assert_eq!(ring.lacking().map(|(epoch, _)| epoch), Some(2));
    }

    // N2: a welcome gives no refused key, says where a replaced one stopped counting, and whom the
    // one in use went to.
    #[test]
    fn a_welcome_tells_a_new_device_what_the_group_goes_by() {
        let (mut ring, first) = ring();
        let (two, narrower) = (epoch_key(2, 1), epoch_key(2, 2));
        let refused = epoch_key(2, 3);
        ring.take(file(&two, A, &[ME, A, B]), Some(first.id), 5, None);
        ring.take(file(&refused, GONE, &[ME, GONE]), Some(first.id), 6, None);
        ring.take(file(&narrower, A, &[ME, A]), Some(first.id), 7, None);
        let given = ring.to_give(10, 0);
        let said: Vec<_> = given.iter().map(|k| (k.keys.id, k.retired)).collect();
        assert_eq!(
            said,
            [(first.id, Some(5)), (two.id, Some(7)), (narrower.id, None)]
        );
        assert_eq!(given[2].to, Some(vec![ME, A]));
        assert!(given[..2].iter().all(|k| k.to.is_none()));
        // Past the most that fit, the oldest go.
        let newest = ring.to_give(1, 0);
        assert_eq!(newest.len(), 1);
        assert_eq!(newest[0].keys, narrower);
        // The new device goes by the same key, and refuses what the group refuses.
        let mut new = KeyRing::welcomed(given).unwrap();
        assert_eq!(new.current_keys(), &narrower);
        assert_eq!(new.retired(&two.id), Some(7));
        let from_b = epoch_key(2, 4);
        assert!(!new.take(file(&from_b, B, &[ME, B]), Some(first.id), 9, Some(A)));
        assert!(!new.take(
            file(&refused, GONE, &[ME, GONE]),
            Some(first.id),
            6,
            Some(A)
        ));
        assert_eq!(new.current_keys(), &narrower);
        // An epoch before the one it was welcomed to is over.
        let old = epoch_key(1, 9);
        assert!(!new.take(file(&old, A, &[ME, A]), None, 10, Some(A)));
        assert!(KeyRing::welcomed(vec![]).is_none());
    }

    // N4: a key is given again only to devices that have the one before it.
    #[test]
    fn a_device_without_the_key_before_isnt_given_the_next() {
        let first = epoch_key(1, 1);
        let mut ring = KeyRing::welcomed(vec![GroupKey {
            to: Some(vec![ME, A]),
            ..GroupKey::new(first.clone())
        }])
        .unwrap();
        ring.gave(&first.id, [B]);
        let two = epoch_key(2, 1);
        assert!(ring.take(file(&two, A, &[ME, A]), Some(first.id), 5, None));
        let devices = [ME, A, B, GONE];
        let lacked = ring.lacked_by(&devices, |_, _, _| true, |_| true).unwrap();
        assert_eq!((lacked.before, lacked.keys), (&first, &two));
        assert_eq!(lacked.by, [B]);
        assert!(ring
            .lacked_by(&devices, |_, _, _| false, |_| true)
            .is_none());
        // Once given it, no more.
        ring.gave(&two.id, [B]);
        assert!(ring.current().went_to(&B));
        assert!(ring.lacked_by(&devices, |_, _, _| true, |_| true).is_none());
    }

    #[test]
    fn on_a_route_made_again_a_key_file_put_back_is_the_key_it_was() {
        let (mut ring, first) = ring();
        let (two, refused, three) = (epoch_key(2, 1), epoch_key(2, 2), epoch_key(3, 1));
        ring.take(file(&two, A, &[ME, A]), Some(first.id), 5, None);
        ring.take(file(&refused, GONE, &[ME, GONE]), Some(first.id), 6, None);
        ring.take(file(&three, A, &[ME, A]), Some(two.id), 7, None);
        assert!(ring.current().on_route());
        assert!(ring.off_route().is_none());
        ring.route_lost();
        assert_eq!(ring.current_keys(), &three);
        assert!(!ring.current().on_route());
        // What was replaced stays so, and a refused key is forgotten.
        assert_eq!(ring.retired(&two.id), Some(0));
        assert_eq!(ring.retired(&three.id), None);
        assert!(!ring.all().contains(&&refused));
        // The oldest goes back first, then the next.
        assert_eq!(ring.off_route(), Some((&first, &two)));
        assert!(ring.take(file(&two, A, &[ME, A]), Some(first.id), 2, None));
        assert_eq!(ring.off_route(), Some((&two, &three)));
        assert!(ring.take(file(&three, A, &[ME, A]), Some(two.id), 1, None));
        assert!(ring.off_route().is_none());
        assert!(ring.current().on_route());
        assert_eq!(ring.current_keys(), &three);
        // Though it came after the next epoch's, the one that rests on it still needs it.
        assert_eq!(ring.to_give(9, 0).len(), 3);
        // Another device put it back too: the first one says where it began, and with whom.
        assert!(ring.take(file(&three, B, &[ME, A, B]), Some(two.id), 4, None));
        assert_eq!(ring.current().cursor, Some(1));
        assert_eq!(ring.current().recipients, Some(vec![ME, A]));
    }

    #[test]
    fn an_epoch_started_on_a_refused_key_is_refused_with_it() {
        let (mut ring, first) = ring();
        let (two, refused) = (epoch_key(2, 1), epoch_key(2, 2));
        ring.take(file(&two, A, &[ME, A]), Some(first.id), 5, None);
        ring.take(file(&refused, GONE, &[ME, GONE]), Some(first.id), 6, None);
        let on_refused = epoch_key(3, 1);
        assert!(!ring.take(
            file(&on_refused, GONE, &[ME, GONE]),
            Some(refused.id),
            7,
            None
        ));
        assert_eq!(ring.current_keys(), &two);
        // Coming first, it doesn't stand in the way of the group's own.
        let three = epoch_key(3, 2);
        assert!(ring.take(file(&three, A, &[ME, A]), Some(two.id), 8, None));
        assert_eq!(ring.current_keys(), &three);
    }

    #[test]
    fn a_phrase_opens_the_group_while_every_key_since_its_own_went_to_it() {
        const PHRASE: Key = [7; 32];
        let (mut ring, first) = ring();
        assert!(!ring.opens_since_its_own(&PHRASE));
        assert_eq!(ring.first_named(), None);
        let (two, three, four) = (epoch_key(2, 1), epoch_key(3, 1), epoch_key(4, 1));
        ring.take(
            file(&two, PHRASE, &[ME, A, PHRASE]),
            Some(first.id),
            5,
            None,
        );
        assert!(ring.opens_since_its_own(&PHRASE));
        assert_eq!(ring.first_named(), Some(5));
        ring.take(file(&three, A, &[ME, A, PHRASE]), Some(two.id), 6, None);
        assert!(ring.opens_since_its_own(&PHRASE));
        ring.take(file(&four, A, &[ME, A]), Some(three.id), 7, None);
        assert!(!ring.opens_since_its_own(&PHRASE));
        // Restoring starts at the newest epoch the phrase started itself.
        let five = epoch_key(5, 1);
        ring.take(
            file(&five, PHRASE, &[ME, A, PHRASE]),
            Some(four.id),
            8,
            None,
        );
        assert!(ring.opens_since_its_own(&PHRASE));
    }

    #[test]
    fn a_saved_ring_loads_back_the_same() {
        let (mut ring, first) = ring();
        let (two, refused, three) = (epoch_key(2, 1), epoch_key(2, 2), epoch_key(3, 1));
        ring.take(file(&two, A, &[ME, A, B]), Some(first.id), 5, None);
        ring.take(file(&refused, GONE, &[ME, GONE]), Some(first.id), 6, None);
        ring.take(file(&three, A, &[A, B]), Some(two.id), 7, Some(A));
        ring.gave(&two.id, [GONE]);
        let keys: Vec<EpochKeys> = ring.all().into_iter().cloned().collect();
        let saved = ring.save();
        assert_eq!(KeyRing::load(&saved, keys.clone()), Some(ring.clone()));
        // No key is in it.
        let text = saved.to_string();
        assert!(keys.iter().all(|k| !text.contains(&b64(&k.sync_key))));
        // One the ring doesn't name isn't held, and a ring without a key isn't one.
        let mut more = keys.clone();
        more.push(epoch_key(8, 1));
        assert_eq!(KeyRing::load(&saved, more), Some(ring));
        assert_eq!(KeyRing::load(&saved, vec![]), None);
        assert_eq!(KeyRing::load(&json!({}), keys.clone()), None);
        let mut damaged = saved.clone();
        damaged["known"][0]["id"] = json!("not a key");
        assert_eq!(KeyRing::load(&damaged, keys), None);
    }

    #[test]
    fn a_ring_from_key_files_alone_goes_by_the_newest_sealed_to_it() {
        let (two, three) = (epoch_key(2, 1), epoch_key(3, 1));
        let files = vec![(file(&two, A, &[ME, A]), 5), (file(&three, A, &[ME, A]), 9)];
        let ring = KeyRing::from_files(files).unwrap();
        assert_eq!(ring.current_keys(), &three);
        assert_eq!(ring.retired(&two.id), Some(9));
        assert!(KeyRing::from_files(vec![(file(&two, A, &[A, B]), 5)]).is_none());
    }

    #[test]
    fn state_from_before_the_ring_keeps_where_each_key_was_replaced() {
        let (first, two) = (epoch_key(1, 1), epoch_key(2, 1));
        let keys = vec![first.clone(), two.clone()];
        // Without origins: replaced by where the device had read to.
        let ring = KeyRing::load_origins(None, keys.clone(), 30).unwrap();
        assert_eq!(ring.current_keys(), &two);
        assert_eq!(ring.retired(&first.id), Some(30));
        assert_eq!(ring.retired(&two.id), None);
        // With them: as they say, and whom the key in use went to.
        let origins = vec![
            json!({"epoch": 1, "index": 0, "cursor": null, "retired": 12,
                   "writer": null, "recipients": null}),
            json!({"epoch": 2, "index": 0, "cursor": 12, "retired": null,
                   "writer": b64(&A), "recipients": [b64(&ME), b64(&A)]}),
            // One of a key the keychain doesn't have.
            json!({"epoch": 2, "index": 4, "cursor": 13, "retired": null,
                   "writer": null, "recipients": null}),
        ];
        let mut ring = KeyRing::load_origins(Some(&origins), keys.clone(), 30).unwrap();
        assert_eq!(ring.retired(&first.id), Some(12));
        assert_eq!(ring.current().writer, Some(A));
        let from_b = epoch_key(2, 2);
        assert!(!ring.take(file(&from_b, B, &[ME, B]), Some(first.id), 20, None));
        assert_eq!(ring.current_keys(), &two);
        let damaged = vec![json!({"epoch": "2"})];
        assert_eq!(KeyRing::load_origins(Some(&damaged), keys, 30), None);
    }

    /// The ring after `files`, each at its cursor and resting on `first`, of which `held` says
    /// whose keys this device has, and `cheated` whom the file with the bytes at its place cheats.
    fn firm_ring(
        first: &EpochKeys,
        files: &[(u64, &EpochKeys, Key, &[Key])],
        held: impl Fn(&EpochKeys) -> bool,
        cheated: &[(u64, Key)],
    ) -> KeyRing {
        let mut ring = KeyRing::new(first.clone());
        for (at, keys, writer, to) in files {
            let file = KeyFile {
                keys: held(keys).then(|| (*keys).clone()),
                firm: true,
                ..file(keys, *writer, to)
            };
            ring.take(file, Some(first.id), *at, None);
            ring.check(&ME, (*at, &at.to_be_bytes()), by_place(cheated));
        }
        ring
    }

    /// Whom a key file cheats, when its bytes are its place on the route.
    fn by_place(cheated: &[(u64, Key)]) -> impl Fn(&EpochKeys, &[u8]) -> Vec<Key> + '_ {
        move |_, bytes| {
            let mine = cheated.iter().filter(|(at, _)| at.to_be_bytes() == bytes);
            mine.map(|(_, key)| *key).collect()
        }
    }

    #[test]
    fn a_firm_key_gives_way_only_to_a_device_that_it_cheated() {
        let first = epoch_key(1, 1);
        let (one, two) = (epoch_key(2, 1), epoch_key(2, 2));
        let all = [ME, A, B];
        for (writer, cheated, to, replaced) in [
            (B, vec![(5, B)], &all[..], true),
            // It wasn't cheated; or it isn't one the first went to.
            (B, vec![(5, A)], &all[..], false),
            (B, vec![], &all[..], false),
            (GONE, vec![(5, GONE)], &[ME, A, GONE][..], false),
            // It brings in one that the first left out.
            (B, vec![(5, B)], &[ME, A, B, GONE][..], false),
        ] {
            let files = [(5, &one, A, &all[..]), (6, &two, writer, to)];
            let mut backwards = files;
            backwards.reverse();
            for files in [files, backwards] {
                let ring = firm_ring(&first, &files, |_| true, &cheated);
                let (used, other) = if replaced { (&two, &one) } else { (&one, &two) };
                assert_eq!(ring.current_keys(), used, "{writer:?} {cheated:?}");
                assert_eq!(ring.retired(&used.id), None);
                let gone = Some(if replaced { 6 } else { 0 });
                assert_eq!(ring.retired(&other.id), gone);
            }
        }
    }

    #[test]
    fn a_device_without_the_key_checks_its_replacement_once_it_has_it() {
        let first = epoch_key(1, 1);
        let (one, two) = (epoch_key(2, 1), epoch_key(2, 2));
        let all = [ME, A, B];
        let files = [(5, &one, A, &all[..]), (6, &two, B, &all[..])];
        for (cheated, used) in [
            (vec![(5, ME), (5, B)], &two),
            // Only this device was cheated: the other had no reason to replace the key.
            (vec![(5, ME)], &one),
        ] {
            let ring = firm_ring(&first, &files, |k| k.id == two.id, &cheated);
            assert_eq!(ring.current_keys(), &two);
            // Saved meanwhile: the first file's bytes are kept.
            let keys = vec![first.clone(), two.clone()];
            let mut ring = KeyRing::load(&ring.save(), keys).unwrap();
            let again = KeyFile {
                recipients: Some(vec![ME]),
                firm: false,
                ..file(&one, A, &[ME])
            };
            ring.take(again, Some(first.id), 7, Some(A));
            ring.check(&ME, (7, &[]), by_place(&cheated));
            assert_eq!(ring.current_keys(), used, "{cheated:?}");
            let keys = vec![first.clone(), one.clone(), two.clone()];
            assert_eq!(KeyRing::load(&ring.save(), keys), Some(ring));
        }
    }

    #[test]
    fn a_firm_epoch_that_is_over_isnt_replaced() {
        let first = epoch_key(1, 1);
        let (one, two, three) = (epoch_key(2, 1), epoch_key(2, 2), epoch_key(3, 1));
        let all = [ME, A, B];
        for (at, used) in [(6, &one), (4, &one)] {
            let files = [(3, &one, A, &all[..])];
            let mut ring = firm_ring(&first, &files, |_| true, &[(3, B)]);
            let next = KeyFile {
                firm: true,
                ..file(&three, ME, &all)
            };
            ring.take(next, Some(used.id), 5, None);
            let late = KeyFile {
                firm: true,
                ..file(&two, B, &all)
            };
            ring.take(late, Some(first.id), at, None);
            // Before the next epoch's key file it counts, and that one goes with the key it is on.
            let current = if at < 5 { &two } else { &three };
            assert_eq!(ring.current_keys(), current, "{at}");
        }
    }

    #[test]
    fn a_firm_key_file_wins_over_a_key_only_given_and_not_over_an_older_versions() {
        let first = epoch_key(1, 1);
        let (one, two) = (epoch_key(2, 7), epoch_key(2, 1));
        let firm = KeyFile {
            firm: true,
            ..file(&two, A, &[ME, A])
        };
        // Only sealed again to this device: its key file isn't on the route.
        let mut ring = older(first.clone());
        ring.take(file(&one, B, &[ME]), Some(first.id), 5, Some(B));
        assert_eq!(ring.current_keys(), &one);
        ring.take(firm.clone(), Some(first.id), 6, Some(B));
        assert_eq!(ring.current_keys(), &two);
        assert_eq!(ring.retired(&one.id), Some(0));
        // Begun by a device that hasn't gone over: older versions stay on that key.
        let mut ring = older(first.clone());
        ring.take(file(&one, B, &[ME, A, B]), Some(first.id), 5, None);
        ring.take(firm, Some(first.id), 6, None);
        assert_eq!(ring.current_keys(), &one);
        assert_eq!(ring.retired(&two.id), Some(0));
    }

    #[test]
    fn after_a_lost_route_a_key_gives_way_only_to_one_that_this_device_has() {
        let first = epoch_key(1, 1);
        let (one, two) = (epoch_key(2, 1), epoch_key(2, 2));
        for held in [true, false] {
            let mut ring = firm_ring(&first, &[(5, &one, A, &[ME, A, B])], |_| true, &[]);
            ring.route_lost();
            assert_eq!(ring.current_keys(), &one);
            let put_back = KeyFile {
                keys: held.then(|| two.clone()),
                firm: true,
                ..file(&two, B, &[ME, A, B])
            };
            ring.take(put_back, Some(first.id), 3, None);
            assert_eq!(ring.current_keys(), if held { &two } else { &one });
            assert_eq!(ring.retired(&one.id), held.then_some(3));
        }
    }

    /// A key sealed again by the device that let this one in, which had read up to `read`.
    fn given(keys: &EpochKeys, read: u64) -> KeyFile {
        KeyFile {
            recipients: Some(vec![ME]),
            read_to: Some(read),
            firm: false,
            ..file(keys, A, &[ME])
        }
    }

    #[test]
    fn a_new_device_takes_the_word_of_the_one_that_let_it_in() {
        let first = epoch_key(1, 1);
        let (one, two) = (epoch_key(2, 1), epoch_key(2, 2));
        let all = [A, B];
        let files = [(5, &one, A, &all[..]), (6, &two, B, &all[..])];
        // Neither key file names this device, so it can't tell which of the two counts. What the
        // other device had read by then decides, for the files up to there.
        for (says, read, used) in [
            (&two, 6, &two),
            (&two, 9, &two),
            (&one, 9, &one),
            // It hadn't read the replacement, which this device then can't check.
            (&one, 5, &one),
        ] {
            let mut ring = firm_ring(&first, &files, |_| false, &[]);
            ring.take(given(says, read), Some(first.id), 8, Some(A));
            assert_eq!(ring.current_keys(), used, "{read}");
            let keys = vec![first.clone(), says.clone()];
            assert_eq!(KeyRing::load(&ring.save(), keys), Some(ring.clone()));
            // Its word doesn't outlive the route.
            ring.route_lost();
            assert!(ring.words.is_empty());
        }
    }

    #[test]
    fn an_older_word_put_up_again_changes_nothing() {
        let first = epoch_key(1, 1);
        let (one, two) = (epoch_key(2, 1), epoch_key(2, 2));
        let all = [A, B];
        let files = [(5, &one, A, &all[..]), (6, &two, B, &all[..])];
        for backwards in [false, true] {
            let mut ring = firm_ring(&first, &files, |_| false, &[]);
            let mut words = [(given(&one, 5), 7), (given(&two, 6), 8)];
            if backwards {
                words.reverse();
            }
            for (file, at) in words {
                ring.take(file, Some(first.id), at, Some(A));
            }
            assert_eq!(ring.current_keys(), &two, "{backwards}");
            ring.take(given(&one, 5), Some(first.id), 7, Some(A));
            assert_eq!(ring.current_keys(), &two);
        }
        // Nor does it say of a place that it can't have read.
        let mut ring = firm_ring(&first, &files, |_| false, &[]);
        ring.take(given(&two, u64::MAX), Some(first.id), 8, Some(A));
        assert_eq!(ring.words[&2].read, 8);
    }

    #[test]
    fn a_word_on_an_older_versions_key_says_nothing_of_a_firm_one() {
        let first = epoch_key(1, 1);
        let (one, two) = (epoch_key(2, 1), epoch_key(2, 2));
        // Both began on a key that isn't firm. The first of the two counts, as any device sees.
        let firm = KeyFile {
            firm: true,
            ..file(&one, A, &[A, B])
        };
        let mut ring = older(first.clone());
        ring.take(firm, Some(first.id), 5, None);
        ring.take(file(&two, B, &[A, B]), Some(first.id), 6, None);
        assert_eq!(ring.in_use(2).unwrap().id, Some(one.id));
        ring.take(given(&two, 7), Some(first.id), 8, Some(A));
        assert_eq!(ring.in_use(2).unwrap().id, Some(one.id));
        assert!(!ring.goes_by(&two.id));
    }

    #[test]
    fn a_word_says_nothing_of_a_key_whose_file_names_this_device() {
        let first = epoch_key(1, 1);
        let (one, two) = (epoch_key(2, 1), epoch_key(2, 2));
        let all = [ME, A, B];
        // The second replaces nothing: the first cheated nobody.
        let mut ring = firm_ring(&first, &[(5, &one, A, &all[..])], |_| true, &[]);
        ring.follow(
            2,
            Word {
                id: two.id,
                read: 9,
                at: 0,
            },
            Some(first.id),
        );
        let second = KeyFile {
            firm: true,
            ..file(&two, B, &all)
        };
        ring.take(second, Some(first.id), 6, None);
        ring.check(&ME, (6, &[6]), |_, _| Vec::new());
        assert_eq!(ring.current_keys(), &one);
    }

    #[test]
    fn a_later_word_corrects_the_epochs_that_its_key_rests_on() {
        let first = epoch_key(1, 1);
        let (one, two, three) = (epoch_key(2, 1), epoch_key(2, 2), epoch_key(3, 1));
        let all = [A, B];
        let files = [(5, &one, A, &all[..]), (6, &two, B, &all[..])];
        let mut ring = firm_ring(&first, &files, |_| false, &[]);
        ring.take(given(&one, 5), Some(first.id), 8, Some(A));
        assert_eq!(ring.current_keys(), &one);
        // The other device then found that the second one counts, and an epoch began on it.
        let next = KeyFile {
            keys: None,
            firm: true,
            ..file(&three, B, &all)
        };
        ring.take(next, Some(two.id), 9, None);
        ring.take(given(&three, 10), Some(two.id), 12, Some(A));
        assert_eq!(ring.current_keys(), &three);
        assert_eq!(ring.in_use(2).unwrap().id, Some(two.id));
    }

    #[test]
    fn who_reads_no_firm_key_files_is_given_the_keys_they_name_it_for() {
        let first = epoch_key(1, 1);
        let two = epoch_key(2, 1);
        let ring = || {
            let mut ring = firm_ring(&first, &[(5, &two, ME, &[ME, A, B])], |_| true, &[]);
            ring.gave(&first.id, [B]);
            ring
        };
        let (devices, reads) = ([ME, A, B], |to: &Key| *to != B);
        let lacked = ring();
        let lacked = lacked.lacked_by(&devices, |_, _, _| true, reads).unwrap();
        assert_eq!((lacked.keys, lacked.by), (&two, vec![B]));
        assert!(ring()
            .lacked_by(&devices, |_, _, _| true, |_| true)
            .is_none());
        let mut given = ring();
        given.gave(&two.id, [B]);
        assert!(given.lacked_by(&devices, |_, _, _| true, reads).is_none());
    }

    #[test]
    fn a_key_file_isnt_checked_with_another_epochs_key_of_the_same_id() {
        let first = epoch_key(1, 1);
        let two = epoch_key(2, 1);
        let mut file = file(&two, A, &[ME, A]);
        (file.keys, file.firm, file.id) = (None, true, Some(first.id));
        let mut ring = KeyRing::new(first.clone());
        ring.take(file, Some(first.id), 5, None);
        ring.check(&ME, (5, &[5]), |_, _| panic!("with the wrong key"));
        assert!(ring
            .entries(2)
            .iter()
            .all(|e| e.cheated.is_empty() && e.unchecked.is_some()));
    }

    /// An older version that a group left behind as it went over starts epochs of its own, and lets
    /// a device in.
    #[test]
    fn no_epoch_is_started_below_one_that_a_welcome_names() {
        let [one, two, three, four] = [1, 2, 3, 4].map(|epoch| epoch_key(epoch, 1));
        let welcome = |keys: &[&EpochKeys]| {
            let last = keys.len() - 1;
            let keys = keys.iter().enumerate().map(|(i, k)| GroupKey {
                retired: (i < last).then_some(5 + i as u64),
                to: Some(vec![A, B]),
                ..GroupKey::new((*k).clone())
            });
            KeyRing::welcomed(keys.collect()).unwrap()
        };
        let went_over = |mut ring: KeyRing| {
            let firm = KeyFile {
                firm: true,
                ..file(&two, B, &[A, B])
            };
            ring.take(firm, Some(one.id), 4, None);
            ring.take(file(&three, A, &[A, B]), Some(two.id), 6, None);
            ring.take(file(&four, A, &[A, B]), Some(three.id), 7, None);
            ring
        };
        let ring = welcome(&[&one, &two, &three, &four]);
        assert!(ring.next_may_count());
        let ring = went_over(ring);
        assert_eq!(ring.current_keys(), &two);
        assert!(!ring.next_may_count());
        // One that starts the same epoch may replace it, or not, as any does.
        let ring = went_over(welcome(&[&one, &two]));
        assert_eq!(ring.current_keys(), &two);
        assert!(ring.next_may_count());
    }
}

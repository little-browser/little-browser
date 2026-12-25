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
//! What this device knows of each key is kept as it learned it, and [`KeyRing::settle`] works out
//! the rest from all of it again whenever something is added.

use std::cmp::Reverse;
use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use super::crypto::Key;
use super::keys::{EpochKeys, KeyFile};
use super::pairing::GroupKey;
use super::store::{b64, key_from};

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
}

/// A key some of the group's devices lack ([`KeyRing::lacked_by`]).
pub(super) struct Lacked<'a> {
    /// The key of the epoch before, which they have.
    pub before: &'a EpochKeys,
    pub keys: &'a EpochKeys,
    /// The devices, by public key.
    pub by: Vec<Key>,
}

/// The keys one device has, and what it knows of the group's.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct KeyRing {
    keys: BTreeMap<Key, EpochKeys>,
    known: BTreeMap<u32, Vec<Entry>>,
}

impl KeyRing {
    fn empty() -> Self {
        KeyRing {
            keys: BTreeMap::new(),
            known: BTreeMap::new(),
        }
    }

    pub fn new(keys: EpochKeys) -> Self {
        KeyRing::welcomed(vec![GroupKey::new(keys)]).expect("one key")
    }

    /// The keys a welcome gave. `None` without any.
    pub fn welcomed(keys: Vec<GroupKey>) -> Option<Self> {
        let mut ring = KeyRing::empty();
        for GroupKey { keys, retired, to } in keys {
            let entry = Entry {
                recipients: to,
                ..Entry::earlier(keys.epoch, keys.id, retired)
            };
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
            return self.take_again(file, parent, admitter);
        }
        let entries = self.known.entry(file.epoch).or_default();
        let rests_on = |e: &Entry| e.parent.is_none() || parent.is_none() || e.parent == parent;
        let same = |e: &Entry| match file.id {
            Some(id) if e.id == Some(id) => rests_on(e),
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
            entry.writer = file.writer;
            entry.recipients = file.recipients;
            entry.read_to = file.read_to;
            entry.parent = parent;
        }
        if let Some(keys) = file.keys {
            self.keys.insert(keys.id, keys);
        }
        self.settle();
        !self.entries(file.epoch)[index].refused
    }

    /// Takes a key sealed again ([`seals_again`]).
    fn take_again(&mut self, file: KeyFile, parent: Option<Key>, admitter: Option<Key>) -> bool {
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
        self.keys.insert(keys.id, keys);
        self.settle();
        true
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
                if rests_on_refused || rests_on_replaced || late {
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
                    let ours = !entry.earlier && self.key_of(&entry).is_some();
                    if (without_us && ours) || !before.allows(&entry) {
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
    pub fn to_give(&self, max: usize) -> Vec<GroupKey> {
        let current = self.current_keys().id;
        let mut out: Vec<GroupKey> = Vec::new();
        for entry in self.known.values().flatten().filter(|e| !e.refused) {
            let Some(keys) = self.key_of(entry) else {
                continue;
            };
            out.push(GroupKey {
                keys: keys.clone(),
                retired: entry.retired,
                to: entry.recipients.clone().filter(|_| keys.id == current),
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

    /// The oldest key in use, of an epoch `begun` says yes to, that some of `devices` (public
    /// keys) don't have though they have the one in use before it.
    pub fn lacked_by(
        &self,
        devices: &[Key],
        begun: impl Fn(u32, &Key) -> bool,
    ) -> Option<Lacked<'_>> {
        self.known.keys().find_map(|&epoch| {
            let (earlier, before) = self.has_in_use(epoch.checked_sub(1)?)?;
            let (entry, keys) = self.has_in_use(epoch)?;
            let lacks = |to: &&Key| earlier.went_to(to) && !entry.went_to(to);
            let by: Vec<Key> = devices.iter().filter(lacks).copied().collect();
            (!by.is_empty() && begun(epoch, &keys.id)).then_some(Lacked { before, keys, by })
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
                let kept = Entry {
                    cursor: None,
                    read_to: None,
                    earlier: true,
                    ended: replaced.then_some(0),
                    on_route: false,
                    ..kept.clone()
                };
                Some((epoch, vec![kept]))
            })
            .collect();
        if kept.is_empty() {
            return;
        }
        self.known = kept;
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
                })
            })
        });
        json!({"known": entries.collect::<Vec<Value>>()})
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
                ..Entry::default()
            };
            ring.known.entry(epoch).or_default().push(entry);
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

    /// A ring that starts with epoch 1's key, and that key.
    fn ring() -> (KeyRing, EpochKeys) {
        let first = epoch_key(1, 1);
        (KeyRing::new(first.clone()), first)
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
            let mut ring = KeyRing::new(first.clone());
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
            let mut ring = KeyRing::new(first.clone());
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
            let mut ring = KeyRing::new(first.clone());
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
        let given = ring.to_give(10);
        let said: Vec<_> = given.iter().map(|k| (k.keys.id, k.retired)).collect();
        assert_eq!(
            said,
            [(first.id, Some(5)), (two.id, Some(7)), (narrower.id, None)]
        );
        assert_eq!(given[2].to, Some(vec![ME, A]));
        assert!(given[..2].iter().all(|k| k.to.is_none()));
        // Past the most that fit, the oldest go.
        let newest = ring.to_give(1);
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
        let lacked = ring.lacked_by(&devices, |_, _| true).unwrap();
        assert_eq!((lacked.before, lacked.keys), (&first, &two));
        assert_eq!(lacked.by, [B]);
        assert!(ring.lacked_by(&devices, |_, _| false).is_none());
        // Once given it, no more.
        ring.gave(&two.id, [B]);
        assert!(ring.current().went_to(&B));
        assert!(ring.lacked_by(&devices, |_, _| true).is_none());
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
        assert_eq!(ring.to_give(9).len(), 3);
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
}

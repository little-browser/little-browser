// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Synced records and their merge (docs/design.md §8.3). A record has a random id, a kind and
//! fields; every field carries the [`Stamp`] of its last write, and merging keeps per field the
//! value with the higher stamp. A delete is a tombstone stamp that beats every edit made without
//! seeing it; only a re-creation after it ([`RecordSet::revive`], a stamped field) brings the
//! record back. The merge is commutative, associative and idempotent, so a snapshot merges
//! exactly like a change file, in any order and with any duplicates.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::clock::Stamp;
use super::engine::{epoch_of, RECOVERY_RECORD};
use super::tree::PARENT;

/// How long a delete is remembered before every device drops it ([`RecordSet::prune`]).
pub const TOMBSTONE_MILLIS: u64 = 365 * 24 * 60 * 60 * 1000;
/// The field a re-creation writes (`true`, stamped when the record came back): a record is
/// deleted only while its delete's stamp is later than this field's. Not a device's: one that comes
/// back to the group has another id, and a removed one could write this into its own record.
pub const REVIVED: &str = "revived";
/// How long history visits are kept in sync.
pub const HISTORY_MILLIS: u64 = 30 * 24 * 60 * 60 * 1000;
/// The one field of an item its browser keeps by key (`super::keyed`): a setting, an address, a
/// visit, an archived tab, an extension.
pub const VALUE: &str = "value";

/// What a record is (docs/design.md §8.3, §8.9).
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Kind {
    Bookmark,
    BookmarkFolder,
    Profile,
    Space,
    PinnedTab,
    PinnedGroup,
    Setting,
    Address,
    HistoryVisit,
    /// A Chrome Web Store extension of a desktop profile (the extensions list).
    Extension,
    /// A today group of a space (its name and colour), and a tab in it.
    TodayGroup,
    TodayTab,
    /// A tab in a profile's archive (docs/ux.md §6), by the tab's id.
    ArchivedTab,
    Device,
    SentTab,
    /// An epoch of the group's keys and the devices it was given to (`member:<device id>`
    /// fields, so devices admitted at the same time on two devices both stay).
    Epoch,
    /// The recovery key's public half and its store token's hash (one record, `recovery`).
    Recovery,
    /// A tab of a space, pinned or not (its `pinned` field), and a group of them. They come
    /// after every other kind, so a pinned or today tab's record turned into one (`super::tabs`)
    /// merges into this kind on every device.
    Tab,
    TabGroup,
    /// A kind a newer version made. Kept, merged and written back like any other, so a snapshot
    /// written by this version doesn't lose it.
    Other(String),
}

impl Kind {
    pub const ALL: [Kind; 19] = [
        Kind::Bookmark,
        Kind::BookmarkFolder,
        Kind::Profile,
        Kind::Space,
        Kind::PinnedTab,
        Kind::PinnedGroup,
        Kind::Setting,
        Kind::Address,
        Kind::HistoryVisit,
        Kind::Extension,
        Kind::TodayGroup,
        Kind::TodayTab,
        Kind::ArchivedTab,
        Kind::Device,
        Kind::SentTab,
        Kind::Epoch,
        Kind::Recovery,
        Kind::Tab,
        Kind::TabGroup,
    ];

    /// The kind's name in sync files.
    pub fn name(&self) -> &str {
        match self {
            Kind::Bookmark => "bookmark",
            Kind::BookmarkFolder => "bookmark_folder",
            Kind::Profile => "profile",
            Kind::Space => "space",
            Kind::PinnedTab => "pinned_tab",
            Kind::PinnedGroup => "pinned_group",
            Kind::Setting => "setting",
            Kind::Address => "address",
            Kind::HistoryVisit => "history_visit",
            Kind::Extension => "extension",
            Kind::TodayGroup => "today_group",
            Kind::TodayTab => "today_tab",
            Kind::ArchivedTab => "archived_tab",
            Kind::Device => "device",
            Kind::SentTab => "sent_tab",
            Kind::Epoch => "epoch",
            Kind::Recovery => "recovery",
            Kind::Tab => "tab",
            Kind::TabGroup => "tab_group",
            Kind::Other(name) => name,
        }
    }

    /// A kind outside any tree, kept by key (`super::keyed`) or sent once: its records have no
    /// parent or order, and its tombstones need no fields.
    pub fn kept_by_key(&self) -> bool {
        matches!(
            self,
            Kind::Setting
                | Kind::Address
                | Kind::HistoryVisit
                | Kind::Extension
                | Kind::ArchivedTab
                | Kind::SentTab
        )
    }

    /// The kinds that say who has the group's keys: its devices, epochs and recovery phrase. No
    /// record of one is ever dropped, and none belongs to a profile or folder, whatever its fields
    /// say: a device could write that into its own record, and be gone from every device's list
    /// with its keys.
    pub fn keeps_keys(&self) -> bool {
        matches!(self, Kind::Device | Kind::Epoch | Kind::Recovery)
    }

    /// The kind of the one record with `id`, for an id that says it.
    fn of_id(id: &str) -> Option<Kind> {
        let epoch = epoch_of(id).map(|_| Kind::Epoch);
        epoch.or_else(|| (id == RECOVERY_RECORD).then_some(Kind::Recovery))
    }

    /// The kind with this name; [`Kind::Other`] for a kind this version doesn't know.
    pub fn from_name(name: &str) -> Kind {
        Kind::ALL
            .into_iter()
            .find(|k| k.name() == name)
            .unwrap_or_else(|| Kind::Other(name.to_string()))
    }
}

/// A field's value and when it was written.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Field {
    pub value: Value,
    pub stamp: Stamp,
}

impl Field {
    /// Whether this field wins over `other`: the higher stamp, and for equal stamps (which only
    /// a broken device makes) the value that prints later, so every device picks the same one.
    fn beats(&self, other: &Field) -> bool {
        match self.stamp.cmp(&other.stamp) {
            std::cmp::Ordering::Equal => {
                self.value.to_string().cmp(&other.value.to_string()).is_gt()
            }
            o => o.is_gt(),
        }
    }
}

/// One record: its fields by name, and the stamp of its delete if it was deleted.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Record {
    pub id: String,
    pub kind: Kind,
    pub fields: BTreeMap<String, Field>,
    pub deleted: Option<Stamp>,
}

impl Record {
    pub fn new(id: &str, kind: Kind) -> Self {
        Record {
            id: id.to_string(),
            kind,
            fields: BTreeMap::new(),
            deleted: None,
        }
    }

    pub fn is_deleted(&self) -> bool {
        self.delete_stamp().is_some()
    }

    /// The stamp of the delete in force: `None` for a record never deleted, for one re-created
    /// after its delete ([`RecordSet::revive`]), and for an epoch's, which no device deletes.
    pub fn delete_stamp(&self) -> Option<&Stamp> {
        let deleted = self.deleted.as_ref();
        let deleted = deleted.filter(|_| self.kind != Kind::Epoch)?;
        let revived = self.fields.get(REVIVED);
        let revived = revived.filter(|r| self.kind != Kind::Device && r.stamp > *deleted);
        revived.is_none().then_some(deleted)
    }

    pub fn value(&self, name: &str) -> Option<&Value> {
        self.fields.get(name).map(|f| &f.value)
    }

    /// A text field's value; `None` when it is missing or not text.
    pub fn text(&self, name: &str) -> Option<&str> {
        self.value(name).and_then(Value::as_str)
    }

    /// The newest stamp on the record: its delete or its latest field write.
    pub fn newest_stamp(&self) -> Option<&Stamp> {
        self.fields
            .values()
            .map(|f| &f.stamp)
            .chain(self.deleted.as_ref())
            .max()
    }

    /// Sets a field if `value` at `stamp` wins over what the record has. Returns whether it
    /// changed.
    pub fn set(&mut self, name: &str, value: Value, stamp: Stamp) -> bool {
        self.merge_field(name, Field { value, stamp })
    }

    fn merge_field(&mut self, name: &str, field: Field) -> bool {
        match self.fields.get(name) {
            Some(have) if !field.beats(have) => false,
            _ => {
                self.fields.insert(name.to_string(), field);
                true
            }
        }
    }

    /// Merges another copy of the same record into this one. Returns whether this one changed.
    /// Two records with one id but different kinds (only a broken device makes them) merge into
    /// the kind that sorts last, so every device agrees. But one whose id says its kind has that
    /// one, and any other stays a device's if it was ever one ([`Kind::keeps_keys`]).
    pub fn merge(&mut self, other: &Record) -> bool {
        let mut changed = false;
        let first = Kind::of_id(&self.id).unwrap_or(Kind::Device);
        let rank = |kind: &Kind| (*kind == first, kind.clone());
        if rank(&other.kind) > rank(&self.kind) {
            self.kind = other.kind.clone();
            changed = true;
        }
        if other.deleted > self.deleted {
            self.deleted = other.deleted.clone();
            changed = true;
        }
        for (name, field) in &other.fields {
            changed |= self.merge_field(name, field.clone());
        }
        changed
    }
}

/// When the item `value` of `kind` was made, for the kinds kept only [`HISTORY_MILLIS`]: a
/// visit's time, or when a tab was archived. `None` for any other kind, or a value without one.
fn made_at(kind: &Kind, value: Option<&Value>) -> Option<u64> {
    let made = value?.get(match kind {
        Kind::HistoryVisit => "time",
        Kind::ArchivedTab => "archived",
        _ => return None,
    })?;
    // Chromium's JSON writer writes a large number as a float.
    made.as_u64()
        .or_else(|| made.as_f64().map(|f| f.max(0.0) as u64))
}

/// Whether the item `value` of `kind` is past the time its kind is kept, at `now_millis`. Every
/// device drops one by itself then ([`RecordSet::prune`]), and none deletes its record for it: a
/// device whose clock runs ahead would take it from the others.
pub fn is_expired(kind: &Kind, value: Option<&Value>, now_millis: u64) -> bool {
    made_at(kind, value).is_some_and(|made| made.saturating_add(HISTORY_MILLIS) < now_millis)
}

/// Every record a device knows, by id: what it has merged from other devices and its own edits.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct RecordSet {
    records: BTreeMap<String, Record>,
}

impl RecordSet {
    pub fn new() -> Self {
        RecordSet::default()
    }

    pub fn len(&self) -> usize {
        self.records.len()
    }

    pub fn is_empty(&self) -> bool {
        self.records.is_empty()
    }

    pub fn get(&self, id: &str) -> Option<&Record> {
        self.records.get(id)
    }

    /// All records in id order, tombstones included.
    pub fn records(&self) -> impl Iterator<Item = &Record> {
        self.records.values()
    }

    /// Records that aren't deleted, in id order.
    pub fn live(&self) -> impl Iterator<Item = &Record> {
        self.records.values().filter(|r| !r.is_deleted())
    }

    /// A local edit: sets one field of record `id`, making the record if it is new. Returns
    /// whether anything changed (an edit with an older stamp than the field's changes nothing).
    pub fn set(&mut self, id: &str, kind: Kind, name: &str, value: Value, stamp: Stamp) -> bool {
        let mut record = Record::new(id, kind);
        record.set(name, value, stamp);
        self.merge(&record)
    }

    /// A local delete of record `id`. Its fields stay until the tombstone expires, so moves out
    /// of a deleted folder still find where the folder was (see `tree`).
    pub fn delete(&mut self, id: &str, kind: Kind, stamp: Stamp) -> bool {
        let mut record = Record::new(id, kind);
        record.deleted = Some(stamp);
        self.merge(&record)
    }

    /// A local re-creation of record `id` after its delete (a tab pinned again, an extension
    /// installed again): the record is live again, as long as no delete comes later than
    /// `stamp`. Changes nothing, and returns false, for a record that isn't deleted or a delete
    /// later than `stamp`.
    pub fn revive(&mut self, id: &str, kind: Kind, stamp: Stamp) -> bool {
        let deleted_before = self
            .records
            .get(id)
            .and_then(Record::delete_stamp)
            .is_some_and(|d| *d < stamp);
        deleted_before && self.set(id, kind, REVIVED, Value::Bool(true), stamp)
    }

    /// Merges a record from another device (or a file). Returns whether this set changed.
    pub fn merge(&mut self, record: &Record) -> bool {
        match self.records.get_mut(&record.id) {
            Some(have) => have.merge(record),
            None => {
                self.records.insert(record.id.clone(), record.clone());
                true
            }
        }
    }

    /// Forgets records `ids` entirely, leaving no tombstone (a deleted profile every device has
    /// confirmed, and what named it). Returns how many it dropped.
    pub fn drop_records(&mut self, ids: &BTreeSet<String>) -> usize {
        let before = self.records.len();
        self.records.retain(|id, _| !ids.contains(id));
        before - self.records.len()
    }

    /// Merges every record of `other`. Returns how many records changed.
    pub fn merge_all(&mut self, other: &RecordSet) -> usize {
        other.records().filter(|r| self.merge(r)).count()
    }

    /// Drops what sync no longer keeps at `now_millis`: tombstones older than a year (those of
    /// history visits and archived tabs older than 30 days, as those records are), with what a
    /// folder's delete hid (records added to it before the delete was seen, which have no
    /// tombstone of their own and would otherwise come back at the top level); and history
    /// visits and archived tabs older than 30 days (made, or last written, before then). Nothing
    /// that says who has the group's keys ([`Kind::keeps_keys`]). Tombstones of kinds kept by key
    /// keep no fields (a deleted visit keeps no link). Returns how many records it dropped.
    pub fn prune(&mut self, now_millis: u64) -> usize {
        let before = self.records.len();
        let older_than = |age: u64, stamp: &Stamp| stamp.millis.saturating_add(age) < now_millis;
        let short_lived = |kind: &Kind| matches!(kind, Kind::HistoryVisit | Kind::ArchivedTab);
        let gone: BTreeMap<&str, &Stamp> = self
            .records
            .values()
            // A deleted profile goes only once every device confirmed it (`profiles::droppable`),
            // with what names it: its delete waits for no clock.
            .filter(|r| r.kind != Kind::Profile && !r.kind.keeps_keys())
            .filter_map(|r| {
                let deleted = r.delete_stamp()?;
                let age = if short_lived(&r.kind) {
                    HISTORY_MILLIS
                } else {
                    TOMBSTONE_MILLIS
                };
                older_than(age, deleted).then_some((r.id.as_str(), deleted))
            })
            .collect();
        // Live records below a folder that goes, put there before its delete (as `tree` hides).
        let mut hidden: Vec<String> = Vec::new();
        let live = self.records.values().filter(|r| !r.is_deleted());
        for r in live.filter(|r| !r.kind.keeps_keys()) {
            let mut newest_move: Option<&Stamp> = None;
            let mut at = r;
            let mut seen = std::collections::BTreeSet::new();
            while let Some(link) = at.fields.get(PARENT) {
                let Some(parent) = link
                    .value
                    .as_str()
                    .and_then(|p| self.records.get(p))
                    .filter(|p| super::tree::holds(p))
                else {
                    break;
                };
                if !seen.insert(parent.id.as_str()) {
                    break;
                }
                newest_move = newest_move.max(Some(&link.stamp));
                if gone
                    .get(parent.id.as_str())
                    .is_some_and(|deleted| newest_move <= Some(*deleted))
                {
                    hidden.push(r.id.clone());
                    break;
                }
                at = parent;
            }
        }
        let drop: BTreeSet<String> = gone.keys().map(|id| id.to_string()).chain(hidden).collect();
        self.records.retain(|id, r| {
            if drop.contains(id) {
                return false;
            }
            if r.is_deleted() {
                if r.kind.kept_by_key() {
                    r.fields.clear();
                }
                return true;
            }
            if short_lived(&r.kind) {
                return !is_expired(&r.kind, r.value(VALUE), now_millis)
                    && !r
                        .newest_stamp()
                        .is_some_and(|s| older_than(HISTORY_MILLIS, s));
            }
            true
        });
        before - self.records.len()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn st(millis: u64, device: &str) -> Stamp {
        Stamp::new(millis, 0, device)
    }

    fn bookmark(id: &str, fields: &[(&str, Value, Stamp)]) -> Record {
        let mut r = Record::new(id, Kind::Bookmark);
        for (name, value, stamp) in fields {
            r.set(name, value.clone(), stamp.clone());
        }
        r
    }

    fn merged(records: &[&Record]) -> RecordSet {
        let mut set = RecordSet::new();
        for r in records {
            set.merge(r);
        }
        set
    }

    #[test]
    fn kind_names_round_trip() {
        for kind in Kind::ALL {
            assert_eq!(Kind::from_name(kind.name()), kind);
        }
        let newer = Kind::from_name("tab_stack");
        assert_eq!(newer, Kind::Other("tab_stack".into()));
        assert_eq!(newer.name(), "tab_stack");
        assert!(Kind::HistoryVisit.kept_by_key() && !Kind::PinnedTab.kept_by_key());
    }

    #[test]
    fn the_later_stamp_wins_a_field() {
        let a = bookmark("b", &[("title", json!("Old"), st(1, "a"))]);
        let b = bookmark("b", &[("title", json!("New"), st(2, "b"))]);
        for set in [merged(&[&a, &b]), merged(&[&b, &a])] {
            assert_eq!(set.get("b").unwrap().text("title"), Some("New"));
        }
    }

    #[test]
    fn different_fields_of_one_record_both_survive() {
        let phone = bookmark("b", &[("title", json!("Renamed"), st(5, "phone"))]);
        let laptop = bookmark("b", &[("parent", json!("f2"), st(6, "laptop"))]);
        let set = merged(&[&phone, &laptop]);
        let r = set.get("b").unwrap();
        assert_eq!(r.text("title"), Some("Renamed"));
        assert_eq!(r.text("parent"), Some("f2"));
    }

    #[test]
    fn the_device_id_breaks_a_tie() {
        let a = bookmark("b", &[("title", json!("A"), st(1, "a"))]);
        let z = bookmark("b", &[("title", json!("Z"), st(1, "z"))]);
        for set in [merged(&[&a, &z]), merged(&[&z, &a])] {
            assert_eq!(set.get("b").unwrap().text("title"), Some("Z"));
        }
    }

    #[test]
    fn equal_stamps_with_different_values_still_agree() {
        let x = bookmark("b", &[("title", json!("x"), st(1, "a"))]);
        let y = bookmark("b", &[("title", json!("y"), st(1, "a"))]);
        assert_eq!(merged(&[&x, &y]), merged(&[&y, &x]));
        assert_eq!(merged(&[&x, &y]).get("b").unwrap().text("title"), Some("y"));
    }

    #[test]
    fn merge_is_idempotent_and_reports_changes() {
        let a = bookmark("b", &[("title", json!("T"), st(1, "a"))]);
        let mut set = RecordSet::new();
        assert!(set.merge(&a));
        assert!(!set.merge(&a));
        let older = bookmark("b", &[("title", json!("Older"), st(0, "a"))]);
        assert!(!set.merge(&older));
        assert_eq!(set.get("b").unwrap().text("title"), Some("T"));
    }

    #[test]
    fn merge_is_commutative_and_associative() {
        let recs = [
            bookmark(
                "b",
                &[
                    ("title", json!("1"), st(1, "a")),
                    ("url", json!("u1"), st(4, "a")),
                ],
            ),
            bookmark(
                "b",
                &[
                    ("title", json!("2"), st(3, "b")),
                    ("url", json!("u2"), st(2, "b")),
                ],
            ),
            {
                let mut r = bookmark("b", &[("position", json!("V"), st(2, "c"))]);
                r.deleted = Some(st(2, "c"));
                r
            },
            bookmark("c", &[("title", json!("other"), st(1, "c"))]),
        ];
        let expected = merged(&[&recs[0], &recs[1], &recs[2], &recs[3]]);
        let orders = [[3, 2, 1, 0], [1, 3, 0, 2], [2, 0, 3, 1]];
        for order in orders {
            let set = merged(&order.map(|i| &recs[i]));
            assert_eq!(set, expected);
        }
        // (a ∪ b) ∪ (c ∪ d) == ((a ∪ b) ∪ c) ∪ d
        let mut left = merged(&[&recs[0], &recs[1]]);
        let right = merged(&[&recs[2], &recs[3]]);
        assert_eq!(left.merge_all(&right), 2);
        assert_eq!(left, expected);
    }

    #[test]
    fn a_delete_beats_every_edit_whatever_the_stamps() {
        let mut set = RecordSet::new();
        set.set("b", Kind::Bookmark, "title", json!("T"), st(1, "a"));
        assert!(set.delete("b", Kind::Bookmark, st(2, "a")));
        assert!(set.set("b", Kind::Bookmark, "title", json!("Later"), st(9, "b")));
        let r = set.get("b").unwrap();
        assert!(r.is_deleted());
        assert_eq!(set.live().count(), 0);
        assert_eq!(set.records().count(), 1);
    }

    #[test]
    fn a_re_creation_after_the_delete_brings_the_record_back() {
        let mut set = RecordSet::new();
        set.set("p", Kind::PinnedTab, "link", json!("a"), st(1, "a"));
        set.delete("p", Kind::PinnedTab, st(2, "b"));
        assert!(set.get("p").unwrap().is_deleted());
        // Pinned again, on a device that saw the delete.
        assert!(set.revive("p", Kind::PinnedTab, st(3, "a")));
        assert!(!set.revive("p", Kind::PinnedTab, st(3, "a")));
        let r = set.get("p").unwrap();
        assert!(!r.is_deleted());
        assert_eq!(r.text("link"), Some("a"));
        assert_eq!(set.live().count(), 1);
        // Deleted again later: gone again.
        set.delete("p", Kind::PinnedTab, st(4, "b"));
        assert!(set.get("p").unwrap().is_deleted());
        // Reviving a record that was never deleted, or with an older stamp, changes nothing.
        let mut live = RecordSet::new();
        live.set("q", Kind::PinnedTab, "link", json!("q"), st(1, "a"));
        assert!(!live.revive("q", Kind::PinnedTab, st(2, "a")));
        assert!(!set.revive("p", Kind::PinnedTab, st(3, "z")));
        assert!(set.get("p").unwrap().is_deleted());
    }

    #[test]
    fn a_delete_beats_a_re_creation_that_did_not_see_it() {
        // Device a re-creates after the first delete; b deletes again without seeing that.
        let mut first = RecordSet::new();
        first.delete("p", Kind::PinnedTab, st(1, "b"));
        let mut a = first.clone();
        a.revive("p", Kind::PinnedTab, st(2, "a"));
        let mut b = first.clone();
        b.delete("p", Kind::PinnedTab, st(3, "b"));
        for set in [merged(&[a.get("p").unwrap(), b.get("p").unwrap()]), {
            let mut x = b.clone();
            x.merge_all(&a);
            x
        }] {
            assert!(set.get("p").unwrap().is_deleted());
        }
        // A re-creation after both wins on every device.
        let mut c = a.clone();
        c.merge_all(&b);
        c.revive("p", Kind::PinnedTab, st(4, "c"));
        let mut d = b.clone();
        d.merge_all(&c);
        assert!(!d.get("p").unwrap().is_deleted());
        assert_eq!(d, {
            let mut e = c.clone();
            e.merge_all(&b);
            e
        });
    }

    #[test]
    fn merge_with_re_creations_is_commutative_associative_and_idempotent() {
        let revived = |id: &str, deleted: Stamp, revived: Stamp| {
            let mut set = RecordSet::new();
            set.set(id, Kind::TodayTab, "title", json!("T"), st(0, "x"));
            set.delete(id, Kind::TodayTab, deleted);
            set.revive(id, Kind::TodayTab, revived);
            set.get(id).unwrap().clone()
        };
        let recs = [
            revived("t", st(2, "a"), st(3, "a")),
            revived("t", st(4, "b"), st(1, "b")),
            revived("t", st(1, "c"), st(5, "c")),
            bookmark("u", &[("title", json!("other"), st(1, "c"))]),
        ];
        let expected = merged(&[&recs[0], &recs[1], &recs[2], &recs[3]]);
        // Revived at 5, after the last delete at 4.
        assert!(!expected.get("t").unwrap().is_deleted());
        for order in [[3, 2, 1, 0], [1, 3, 0, 2], [2, 0, 3, 1], [0, 0, 2, 2]] {
            let mut set = merged(&order.map(|i| &recs[i]));
            for r in &recs {
                set.merge(r);
            }
            assert_eq!(set, expected);
        }
        let mut left = merged(&[&recs[0], &recs[1]]);
        left.merge_all(&merged(&[&recs[2], &recs[3]]));
        assert_eq!(left, expected);
        assert_eq!(left.merge_all(&expected), 0);
        // Without the last re-creation, the delete at 4 wins.
        assert!(merged(&[&recs[0], &recs[1]]).get("t").unwrap().is_deleted());
    }

    #[test]
    fn the_later_of_two_deletes_is_kept() {
        let mut set = RecordSet::new();
        set.delete("b", Kind::Bookmark, st(5, "a"));
        assert!(!set.delete("b", Kind::Bookmark, st(3, "b")));
        assert!(set.delete("b", Kind::Bookmark, st(7, "b")));
        assert_eq!(set.get("b").unwrap().deleted, Some(st(7, "b")));
    }

    #[test]
    fn mismatched_kinds_settle_on_the_same_kind() {
        let a = Record::new("x", Kind::Bookmark);
        let b = Record::new("x", Kind::SentTab);
        assert_eq!(merged(&[&a, &b]).get("x").unwrap().kind, Kind::SentTab);
        assert_eq!(merged(&[&b, &a]).get("x").unwrap().kind, Kind::SentTab);
    }

    // A device can write anything into its own record: that it came back, or another kind.
    #[test]
    fn a_removed_devices_record_stays_deleted_and_a_devices() {
        let mut set = RecordSet::new();
        set.delete("d", Kind::Device, st(5, "a"));
        set.set("d", Kind::Device, REVIVED, json!(true), st(9, "d"));
        assert!(set.get("d").unwrap().is_deleted());
        let kinds = [
            Kind::Bookmark,
            Kind::Device,
            Kind::TabGroup,
            Kind::Other("zz".into()),
        ];
        let records = kinds.map(|kind| Record::new("d", kind));
        for order in [[0, 1, 2, 3], [3, 2, 1, 0], [1, 3, 0, 2], [2, 0, 3, 1]] {
            let set = merged(&order.map(|i| &records[i]));
            assert_eq!(set.get("d").unwrap().kind, Kind::Device, "{order:?}");
        }
        // What the group knows of its phrase and its epochs has one record each, by its id, which
        // never turns into a device's.
        for (id, kind) in [("recovery", Kind::Recovery), ("epoch-3", Kind::Epoch)] {
            let (own, device) = (Record::new(id, kind.clone()), Record::new(id, Kind::Device));
            for both in [[&own, &device], [&device, &own]] {
                assert_eq!(merged(&both).get(id).unwrap().kind, kind);
            }
        }
    }

    #[test]
    fn set_reports_whether_anything_changed() {
        let mut set = RecordSet::new();
        assert!(set.is_empty());
        assert!(set.set("s", Kind::Setting, "value", json!(true), st(2, "a")));
        assert!(!set.set("s", Kind::Setting, "value", json!(false), st(1, "a")));
        assert_eq!(set.len(), 1);
        assert_eq!(set.get("s").unwrap().value("value"), Some(&json!(true)));
        assert_eq!(set.get("s").unwrap().text("value"), None);
        assert_eq!(set.get("nope"), None);
    }

    #[test]
    fn newest_stamp_covers_fields_and_the_delete() {
        let mut r = bookmark(
            "b",
            &[
                ("title", json!("T"), st(3, "a")),
                ("url", json!("u"), st(1, "a")),
            ],
        );
        assert_eq!(r.newest_stamp(), Some(&st(3, "a")));
        r.deleted = Some(st(4, "a"));
        assert_eq!(r.newest_stamp(), Some(&st(4, "a")));
        assert_eq!(Record::new("e", Kind::Device).newest_stamp(), None);
    }

    #[test]
    fn history_merges_as_a_union() {
        let mut phone = RecordSet::new();
        phone.set("v1", Kind::HistoryVisit, "url", json!("a"), st(1, "p"));
        let mut laptop = RecordSet::new();
        laptop.set("v2", Kind::HistoryVisit, "url", json!("b"), st(2, "l"));
        phone.merge_all(&laptop);
        assert_eq!(phone.len(), 2);
    }

    #[test]
    fn prune_drops_what_an_old_folder_delete_hid_with_it() {
        let now = TOMBSTONE_MILLIS + 1000;
        let mut set = RecordSet::new();
        set.set("f", Kind::BookmarkFolder, "title", json!("F"), st(1, "a"));
        set.set("g", Kind::BookmarkFolder, "parent", json!("f"), st(2, "a"));
        // Added in f (and in g below it) before seeing f's delete: no tombstone of their own.
        set.set("in-f", Kind::Bookmark, "parent", json!("f"), st(3, "b"));
        set.set("in-g", Kind::Bookmark, "parent", json!("g"), st(3, "b"));
        set.delete("f", Kind::BookmarkFolder, st(500, "a"));
        // Moved into f after the delete: it stays (the tree puts it at the top level).
        set.set("moved", Kind::Bookmark, "parent", json!("f"), st(600, "c"));
        set.set("elsewhere", Kind::Bookmark, "title", json!("E"), st(3, "b"));
        assert_eq!(set.prune(now), 4);
        let left: Vec<&str> = set.records().map(|r| r.id.as_str()).collect();
        assert_eq!(left, ["elsewhere", "moved"]);
    }

    #[test]
    fn prune_keeps_a_re_created_record_and_its_children() {
        let now = TOMBSTONE_MILLIS + 1000;
        let mut set = RecordSet::new();
        set.set("f", Kind::BookmarkFolder, "title", json!("F"), st(1, "a"));
        set.set("in-f", Kind::Bookmark, "parent", json!("f"), st(2, "a"));
        set.delete("f", Kind::BookmarkFolder, st(3, "a"));
        set.revive("f", Kind::BookmarkFolder, st(4, "a"));
        assert_eq!(set.prune(now), 0);
        assert_eq!(set.live().count(), 2);
    }

    #[test]
    fn deleted_visits_and_archived_tabs_go_after_their_window_and_keep_nothing() {
        let now = TOMBSTONE_MILLIS + 1000;
        let mut set = RecordSet::new();
        for (id, kind) in [("v", Kind::HistoryVisit), ("t", Kind::ArchivedTab)] {
            for (prefix, at) in [("old-", now - HISTORY_MILLIS - 1), ("new-", now - 1000)] {
                let id = format!("{prefix}{id}");
                set.set(
                    &id,
                    kind.clone(),
                    "value",
                    json!({"url": "u"}),
                    st(at - 10, "a"),
                );
                set.delete(&id, kind.clone(), st(at, "a"));
            }
        }
        set.set("s", Kind::SentTab, "url", json!("u"), st(now - 2000, "a"));
        set.delete("s", Kind::SentTab, st(now - 1000, "a"));
        set.set("b", Kind::Bookmark, "url", json!("u"), st(now - 2000, "a"));
        set.delete("b", Kind::Bookmark, st(now - 1000, "a"));
        assert_eq!(set.prune(now), 2);
        let left: Vec<&str> = set.records().map(|r| r.id.as_str()).collect();
        assert_eq!(left, ["b", "new-t", "new-v", "s"]);
        // The tombstones left keep no url or title; a bookmark's keeps where it was.
        for id in ["new-t", "new-v", "s"] {
            let r = set.get(id).unwrap();
            assert!(r.is_deleted() && r.fields.is_empty(), "{id}");
        }
        assert_eq!(set.get("b").unwrap().text("url"), Some("u"));
    }

    #[test]
    fn prune_drops_old_tombstones_old_history_and_old_archived_tabs_only() {
        let now = TOMBSTONE_MILLIS + 1000;
        let mut set = RecordSet::new();
        set.delete("old-delete", Kind::Bookmark, st(999, "a"));
        set.delete("new-delete", Kind::Bookmark, st(1000, "a"));
        set.set(
            "old-visit",
            Kind::HistoryVisit,
            "url",
            json!("u"),
            st(now - HISTORY_MILLIS - 1, "a"),
        );
        set.set(
            "new-visit",
            Kind::HistoryVisit,
            "url",
            json!("u"),
            st(now - HISTORY_MILLIS, "a"),
        );
        set.set(
            "old-bookmark",
            Kind::Bookmark,
            "url",
            json!("u"),
            st(1, "a"),
        );
        set.merge(&Record::new("empty-visit", Kind::HistoryVisit));
        set.set(
            "old-archived",
            Kind::ArchivedTab,
            "value",
            json!({}),
            st(now - HISTORY_MILLIS - 1, "a"),
        );
        set.set(
            "new-archived",
            Kind::ArchivedTab,
            "value",
            json!({}),
            st(now - HISTORY_MILLIS, "a"),
        );

        assert_eq!(set.prune(now), 3);
        let left: Vec<&str> = set.records().map(|r| r.id.as_str()).collect();
        assert_eq!(
            left,
            [
                "empty-visit",
                "new-archived",
                "new-delete",
                "new-visit",
                "old-bookmark"
            ]
        );
    }
}

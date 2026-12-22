// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Reading a tree out of merged records (docs/design.md §8.3): bookmarks in their folders,
//! pinned tabs in their pinned groups. A record's `parent` field names its parent's id (missing
//! or `null`: the top level of its profile or space, which its own fields say); its `position`
//! field orders it among its siblings, and equal positions sort by id.
//!
//! Every device reads the same tree from the same records:
//! - **Cycles** from concurrent moves are broken by sending the record in the cycle with the
//!   newest `parent` stamp to the top level.
//! - **Deleting a folder** deletes what is inside it, except records created in it or moved into
//!   it (anywhere below it) with a stamp later than the delete: those go to the nearest folder
//!   above them that still exists. A folder re-created after its delete has them again.
//! - A parent that isn't among the records (not arrived yet, or not one of the tree's kinds)
//!   counts as the top level. So does a tab group that ended ([`holds`]): it doesn't take the tabs
//!   in it along.

use std::collections::{BTreeMap, BTreeSet};

use super::clock::Stamp;
use super::records::{Kind, Record, RecordSet};

/// The field naming a record's parent.
pub const PARENT: &str = "parent";
/// The field holding a record's position key.
pub const POSITION: &str = "position";

/// Whether `parent` holds what names it as its parent: any folder, a deleted one too (what is in
/// it goes with it), but a tab group only while it is there. Ungrouping deletes a group and keeps
/// its tabs, and a tab another device put in it meanwhile stays open, outside any group.
pub fn holds(parent: &Record) -> bool {
    !(parent.is_deleted()
        && matches!(
            parent.kind,
            Kind::TabGroup | Kind::TodayGroup | Kind::PinnedGroup
        ))
}

/// Where each live record of a tree sits.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Tree {
    parents: BTreeMap<String, Option<String>>,
    // Each parent's children as (position, id), sorted.
    children: BTreeMap<Option<String>, Vec<(String, String)>>,
}

impl Tree {
    /// Reads the tree of the records of `kinds` in `set`, such as bookmarks and bookmark folders.
    pub fn read(set: &RecordSet, kinds: &[Kind]) -> Tree {
        Tree::read_where(set, kinds, |_| true)
    }

    /// [`Tree::read`] over only the records `keep` takes (one profile's, one space's): a parent
    /// it doesn't take counts as the top level.
    pub fn read_where(set: &RecordSet, kinds: &[Kind], keep: impl Fn(&Record) -> bool) -> Tree {
        let records: BTreeMap<&str, _> = set
            .records()
            .filter(|r| kinds.contains(&r.kind) && keep(r))
            .map(|r| (r.id.as_str(), r))
            .collect();

        // Each record's parent link and the link's stamp.
        let mut links: BTreeMap<&str, (&str, &Stamp)> = BTreeMap::new();
        for (&id, r) in &records {
            if let Some(field) = r.fields.get(PARENT) {
                if let Some(parent) = field.value.as_str() {
                    if records.get(parent).is_some_and(|p| holds(p)) {
                        links.insert(id, (parent, &field.stamp));
                    }
                }
            }
        }
        break_cycles(&mut links);

        // Hidden: deleted, or inside a folder when it was deleted.
        let hidden: BTreeSet<&str> = records
            .iter()
            .filter(|&(&id, r)| {
                if r.is_deleted() {
                    return true;
                }
                let mut newest_move: Option<&Stamp> = None;
                let mut at = id;
                while let Some(&(parent, stamp)) = links.get(at) {
                    newest_move = newest_move.max(Some(stamp));
                    if let Some(deleted) = records[parent].delete_stamp() {
                        if newest_move <= Some(deleted) {
                            return true;
                        }
                    }
                    at = parent;
                }
                false
            })
            .map(|(&id, _)| id)
            .collect();

        let mut tree = Tree::default();
        for (&id, r) in &records {
            if hidden.contains(id) {
                continue;
            }
            let mut parent = links.get(id).map(|&(p, _)| p);
            while let Some(p) = parent.filter(|p| hidden.contains(p)) {
                parent = links.get(p).map(|&(pp, _)| pp);
            }
            let parent = parent.map(str::to_string);
            tree.parents.insert(id.to_string(), parent.clone());
            let position = r.text(POSITION).unwrap_or("");
            tree.children
                .entry(parent)
                .or_default()
                .push((position.to_string(), id.to_string()));
        }
        tree.children.values_mut().for_each(|v| v.sort());
        tree
    }

    /// Whether `id` is a live record of the tree.
    pub fn contains(&self, id: &str) -> bool {
        self.parents.contains_key(id)
    }

    /// The parent of `id`: `Some(None)` at the top level, `None` when `id` isn't in the tree.
    pub fn parent(&self, id: &str) -> Option<Option<&str>> {
        self.parents.get(id).map(Option::as_deref)
    }

    /// The children of `parent` (`None`: the top level) in order.
    pub fn children(&self, parent: Option<&str>) -> Vec<&str> {
        self.children
            .get(&parent.map(str::to_string))
            .map(|v| v.iter().map(|(_, id)| id.as_str()).collect())
            .unwrap_or_default()
    }
}

/// Removes one link from every cycle: the one with the newest stamp (then the larger id).
fn break_cycles(links: &mut BTreeMap<&str, (&str, &Stamp)>) {
    let mut done: BTreeSet<&str> = BTreeSet::new();
    let ids: Vec<&str> = links.keys().copied().collect();
    for start in ids {
        let mut path: Vec<&str> = Vec::new();
        let mut at = start;
        loop {
            if done.contains(at) {
                break;
            }
            if let Some(i) = path.iter().position(|&p| p == at) {
                let newest = path[i..]
                    .iter()
                    .copied()
                    .max_by_key(|&id| (links[id].1, id))
                    .unwrap_or(at);
                links.remove(newest);
                break;
            }
            path.push(at);
            match links.get(at) {
                Some(&(parent, _)) => at = parent,
                None => break,
            }
        }
        done.extend(path);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::{json, Value};

    const BOOKMARKS: [Kind; 2] = [Kind::Bookmark, Kind::BookmarkFolder];

    fn st(millis: u64) -> Stamp {
        Stamp::new(millis, 0, "d")
    }

    /// Adds `id` under `parent` at `millis`, positioned `pos`.
    fn put(set: &mut RecordSet, id: &str, parent: Option<&str>, pos: &str, millis: u64) {
        let kind = if id.starts_with('f') {
            Kind::BookmarkFolder
        } else {
            Kind::Bookmark
        };
        let parent = parent.map_or(Value::Null, |p| json!(p));
        set.set(id, kind.clone(), PARENT, parent, st(millis));
        set.set(id, kind, POSITION, json!(pos), st(millis));
    }

    fn mv(set: &mut RecordSet, id: &str, parent: Option<&str>, millis: u64) {
        let kind = set.get(id).unwrap().kind.clone();
        let parent = parent.map_or(Value::Null, |p| json!(p));
        set.set(id, kind, PARENT, parent, st(millis));
    }

    fn del(set: &mut RecordSet, id: &str, millis: u64) {
        let kind = set.get(id).unwrap().kind.clone();
        set.delete(id, kind, st(millis));
    }

    #[test]
    fn a_folder_re_created_after_its_delete_has_its_children_again() {
        let mut set = RecordSet::new();
        put(&mut set, "f1", None, "V", 1);
        put(&mut set, "b1", Some("f1"), "V", 2);
        del(&mut set, "f1", 3);
        assert!(!Tree::read(&set, &BOOKMARKS).contains("b1"));
        set.revive("f1", Kind::BookmarkFolder, st(4));
        let tree = Tree::read(&set, &BOOKMARKS);
        assert_eq!(tree.children(None), ["f1"]);
        assert_eq!(tree.children(Some("f1")), ["b1"]);
    }

    #[test]
    fn reads_parents_and_orders_children_by_position_then_id() {
        let mut set = RecordSet::new();
        put(&mut set, "f1", None, "V", 1);
        put(&mut set, "b2", Some("f1"), "W", 1);
        put(&mut set, "b1", Some("f1"), "W", 1);
        put(&mut set, "b3", Some("f1"), "A", 1);
        put(&mut set, "b4", None, "Z", 1);
        let tree = Tree::read(&set, &BOOKMARKS);
        assert_eq!(tree.children(None), ["f1", "b4"]);
        assert_eq!(tree.children(Some("f1")), ["b3", "b1", "b2"]);
        assert_eq!(tree.parent("b1"), Some(Some("f1")));
        assert_eq!(tree.parent("f1"), Some(None));
        assert_eq!(tree.parent("nope"), None);
        assert!(tree.children(Some("b1")).is_empty());
    }

    #[test]
    fn only_the_given_kinds_are_read() {
        let mut set = RecordSet::new();
        put(&mut set, "b1", Some("g1"), "V", 1);
        set.set("g1", Kind::PinnedGroup, POSITION, json!("V"), st(1));
        set.set("t1", Kind::PinnedTab, PARENT, json!("g1"), st(1));
        let tree = Tree::read(&set, &BOOKMARKS);
        assert!(tree.contains("b1"));
        assert!(!tree.contains("g1"));
        // Its parent isn't a bookmark folder, so it is at the top level.
        assert_eq!(tree.parent("b1"), Some(None));
        let pinned = Tree::read(&set, &[Kind::PinnedGroup, Kind::PinnedTab]);
        assert_eq!(pinned.children(Some("g1")), ["t1"]);
    }

    #[test]
    fn missing_null_or_odd_parents_mean_the_top_level() {
        let mut set = RecordSet::new();
        put(&mut set, "b1", Some("not-arrived"), "V", 1);
        put(&mut set, "b2", None, "W", 1);
        set.set("b3", Kind::Bookmark, POSITION, json!("X"), st(1));
        set.set("b4", Kind::Bookmark, PARENT, json!(7), st(1));
        let tree = Tree::read(&set, &BOOKMARKS);
        assert_eq!(tree.children(None), ["b4", "b1", "b2", "b3"]);
    }

    #[test]
    fn a_two_way_move_cycle_sends_the_newest_mover_to_the_top() {
        let mut set = RecordSet::new();
        put(&mut set, "fa", None, "V", 1);
        put(&mut set, "fb", None, "W", 1);
        mv(&mut set, "fa", Some("fb"), 5); // on one device
        mv(&mut set, "fb", Some("fa"), 6); // on another, later
        let tree = Tree::read(&set, &BOOKMARKS);
        assert_eq!(tree.parent("fb"), Some(None));
        assert_eq!(tree.parent("fa"), Some(Some("fb")));
    }

    #[test]
    fn a_longer_cycle_and_a_self_parent_are_broken() {
        let mut set = RecordSet::new();
        put(&mut set, "f1", None, "V", 1);
        put(&mut set, "f2", Some("f1"), "V", 2);
        put(&mut set, "f3", Some("f2"), "V", 3);
        put(&mut set, "b1", Some("f3"), "V", 3);
        mv(&mut set, "f1", Some("f3"), 4);
        put(&mut set, "fs", None, "W", 1);
        mv(&mut set, "fs", Some("fs"), 2);
        let tree = Tree::read(&set, &BOOKMARKS);
        assert_eq!(tree.parent("f1"), Some(None));
        assert_eq!(tree.parent("f2"), Some(Some("f1")));
        assert_eq!(tree.parent("f3"), Some(Some("f2")));
        assert_eq!(tree.parent("b1"), Some(Some("f3")));
        assert_eq!(tree.parent("fs"), Some(None));
    }

    #[test]
    fn equal_stamps_in_a_cycle_break_by_id() {
        let mut set = RecordSet::new();
        put(&mut set, "fa", Some("fb"), "V", 3);
        put(&mut set, "fb", Some("fa"), "V", 3);
        let tree = Tree::read(&set, &BOOKMARKS);
        assert_eq!(tree.parent("fb"), Some(None));
        assert_eq!(tree.parent("fa"), Some(Some("fb")));
    }

    #[test]
    fn deleting_a_folder_deletes_what_was_inside_it() {
        let mut set = RecordSet::new();
        put(&mut set, "f1", None, "V", 1);
        put(&mut set, "f2", Some("f1"), "V", 2);
        put(&mut set, "b1", Some("f2"), "V", 3);
        put(&mut set, "b2", None, "W", 3);
        del(&mut set, "f1", 4);
        let tree = Tree::read(&set, &BOOKMARKS);
        assert_eq!(tree.children(None), ["b2"]);
        assert!(!tree.contains("f1"));
        assert!(!tree.contains("f2"));
        assert!(!tree.contains("b1"));
    }

    #[test]
    fn a_bookmark_saved_into_a_folder_after_its_delete_moves_up() {
        let mut set = RecordSet::new();
        put(&mut set, "f1", None, "V", 1);
        put(&mut set, "f2", Some("f1"), "V", 2);
        del(&mut set, "f2", 4);
        // Another device, which hadn't seen the delete, saved into f2 later.
        put(&mut set, "b1", Some("f2"), "V", 5);
        let tree = Tree::read(&set, &BOOKMARKS);
        assert!(!tree.contains("f2"));
        assert_eq!(tree.parent("b1"), Some(Some("f1")));
    }

    #[test]
    fn a_move_deep_into_a_deleted_folder_after_the_delete_survives() {
        let mut set = RecordSet::new();
        put(&mut set, "f0", None, "V", 1);
        put(&mut set, "f1", Some("f0"), "V", 1);
        put(&mut set, "f2", Some("f1"), "V", 2);
        put(&mut set, "b1", None, "W", 2);
        del(&mut set, "f1", 4);
        mv(&mut set, "b1", Some("f2"), 5);
        let tree = Tree::read(&set, &BOOKMARKS);
        assert!(!tree.contains("f2"));
        assert_eq!(tree.parent("b1"), Some(Some("f0")));
    }

    #[test]
    fn a_survivor_with_no_folder_left_goes_to_the_top() {
        let mut set = RecordSet::new();
        put(&mut set, "f1", None, "V", 1);
        del(&mut set, "f1", 2);
        put(&mut set, "b1", Some("f1"), "V", 3);
        let tree = Tree::read(&set, &BOOKMARKS);
        assert_eq!(tree.children(None), ["b1"]);
    }

    #[test]
    fn a_move_at_the_same_stamp_as_the_delete_loses() {
        let mut set = RecordSet::new();
        put(&mut set, "f1", None, "V", 1);
        put(&mut set, "b1", None, "W", 1);
        mv(&mut set, "b1", Some("f1"), 4);
        del(&mut set, "f1", 4);
        let tree = Tree::read(&set, &BOOKMARKS);
        assert!(!tree.contains("b1"));
    }

    #[test]
    fn deleting_a_folder_spares_what_was_moved_out_of_it() {
        let mut set = RecordSet::new();
        put(&mut set, "f1", None, "V", 1);
        put(&mut set, "b1", Some("f1"), "V", 1);
        mv(&mut set, "b1", None, 3);
        del(&mut set, "f1", 2);
        let tree = Tree::read(&set, &BOOKMARKS);
        assert_eq!(tree.children(None), ["b1"]);
    }

    #[test]
    fn every_merge_order_reads_the_same_tree() {
        let mut laptop = RecordSet::new();
        put(&mut laptop, "f1", None, "V", 1);
        put(&mut laptop, "f2", None, "W", 1);
        let mut phone = laptop.clone();
        mv(&mut laptop, "f1", Some("f2"), 5);
        put(&mut laptop, "b1", Some("f1"), "V", 6);
        mv(&mut phone, "f2", Some("f1"), 7);
        del(&mut phone, "f2", 8);

        let mut a = laptop.clone();
        a.merge_all(&phone);
        let mut b = phone.clone();
        b.merge_all(&laptop);
        assert_eq!(Tree::read(&a, &BOOKMARKS), Tree::read(&b, &BOOKMARKS));
        let tree = Tree::read(&a, &BOOKMARKS);
        // f2 (the newest mover) breaks the cycle, then its delete takes f1 and b1 with it.
        assert!(tree.children(None).is_empty());
    }
}

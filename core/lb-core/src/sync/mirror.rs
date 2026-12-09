// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Mirroring a platform's own tree (Chromium's bookmark model, its pinned groups) into records and
//! back (docs/design.md §8.3: the platform stays the source of truth for its models). The shell
//! describes its tree as [`LocalNode`]s in order; [`local_edits`] says which record fields to
//! write so the records match it, and [`target`] says what the tree should be after records from
//! other devices merged in, for the shell to apply.
//!
//! A [`Scope`] limits both to the records of one profile (or space): records outside it are
//! neither deleted nor listed.
//!
//! Order is kept in `position` keys: when nodes move, [`local_edits`] keeps the keys of the
//! longest run of siblings already in order and gives new keys only to the others, so a move
//! writes one field, not one per sibling.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::Value;

use super::position;
use super::records::{Kind, RecordSet, REVIVED};
use super::tree::{Tree, PARENT, POSITION};

/// A node of the platform's tree: its record id and kind, its parent (`None`: the top level) and
/// its synced fields (title, URL, …). Siblings are in order.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct LocalNode {
    pub id: String,
    pub kind: Kind,
    pub parent: Option<String>,
    pub fields: BTreeMap<String, Value>,
}

/// The records a mirror covers: those whose `field` is `value` (a profile's bookmarks).
#[derive(Debug, Clone, Copy)]
pub struct Scope<'a> {
    pub field: &'a str,
    pub value: &'a Value,
}

impl Scope<'_> {
    fn covers(&self, record: &super::records::Record) -> bool {
        record.value(self.field) == Some(self.value)
    }
}

/// A record edit to make.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Edit {
    Set {
        id: String,
        kind: Kind,
        field: String,
        value: Value,
    },
    Delete {
        id: String,
        kind: Kind,
    },
    /// The record was deleted, and the platform made it again since (a tab pinned again, an
    /// extension installed again): it comes back (`RecordSet::revive`). Comes before its sets.
    Revive {
        id: String,
        kind: Kind,
    },
}

/// Nodes as the shells pass them across the bridge: a JSON array of
/// `{"id", "kind", "parent": null | id, "fields": {name: value}}`.
pub fn nodes_to_json(nodes: &[LocalNode]) -> String {
    let nodes: Vec<Value> = nodes
        .iter()
        .map(|n| {
            serde_json::json!({"id": n.id, "kind": n.kind.name(), "parent": n.parent,
                               "fields": n.fields})
        })
        .collect();
    Value::Array(nodes).to_string()
}

/// Reads [`nodes_to_json`]'s format; `None` for anything else.
pub fn nodes_from_json(text: &str) -> Option<Vec<LocalNode>> {
    let value: Value = serde_json::from_str(text).ok()?;
    value
        .as_array()?
        .iter()
        .map(|n| {
            Some(LocalNode {
                id: n["id"].as_str()?.to_string(),
                kind: Kind::from_name(n["kind"].as_str()?),
                parent: match &n["parent"] {
                    Value::Null => None,
                    p => Some(p.as_str()?.to_string()),
                },
                fields: n["fields"]
                    .as_object()?
                    .iter()
                    .map(|(k, v)| (k.clone(), v.clone()))
                    .collect(),
            })
        })
        .collect()
}

/// The longest strictly increasing run of keys, by index: those keep their keys.
fn keep_in_order(keys: &[Option<&str>]) -> BTreeSet<usize> {
    // Patience sorting over the indexes that have a key.
    let mut tails: Vec<usize> = Vec::new();
    let mut previous: Vec<Option<usize>> = vec![None; keys.len()];
    for (i, key) in keys.iter().enumerate() {
        let Some(key) = key else { continue };
        let at = tails.partition_point(|&t| keys[t].expect("tails have keys") < *key);
        previous[i] = at.checked_sub(1).map(|p| tails[p]);
        if at == tails.len() {
            tails.push(i);
        } else {
            tails[at] = i;
        }
    }
    let mut keep = BTreeSet::new();
    let mut at = tails.last().copied();
    while let Some(i) = at {
        keep.insert(i);
        at = previous[i];
    }
    keep
}

/// The edits that make the records of `kinds` in `set` match `local`: changed fields, parents and
/// positions, and deletes for records the platform no longer has. [`local_edits_since`] with
/// nothing known about what went up before.
pub fn local_edits(
    local: &[LocalNode],
    set: &RecordSet,
    kinds: &[Kind],
    scope: Option<Scope>,
) -> Vec<Edit> {
    local_edits_since(local, set, kinds, scope, None, "")
}

/// [`local_edits`] for a platform whose tree last went up as `base` (`None`: not known), on
/// device `device`. The records may have changes from other devices the platform hasn't applied
/// yet, so only what changed on the platform since `base` is written: a field, parent or order
/// the platform still has as it went up is left as the records have it. A node whose record is
/// deleted is one the platform hasn't removed yet, and is left alone, unless the platform made it
/// again since: it wasn't in `base` (the platform had removed it), or this device deleted it
/// itself. Then it comes back ([`Edit::Revive`]) with the node's fields, and the old record's
/// other fields are cleared.
pub fn local_edits_since(
    local: &[LocalNode],
    set: &RecordSet,
    kinds: &[Kind],
    scope: Option<Scope>,
    base: Option<&[LocalNode]>,
    device: &str,
) -> Vec<Edit> {
    let based: BTreeMap<&str, &LocalNode> = base
        .unwrap_or_default()
        .iter()
        .map(|n| (n.id.as_str(), n))
        .collect();
    let mut base_siblings: BTreeMap<Option<&str>, Vec<&str>> = BTreeMap::new();
    for n in base.unwrap_or_default() {
        base_siblings
            .entry(n.parent.as_deref())
            .or_default()
            .push(&n.id);
    }

    // Nodes whose record is deleted: made again here (revived), or not removed here yet (left).
    let mut revived: BTreeSet<&str> = BTreeSet::new();
    let mut left: BTreeSet<&str> = BTreeSet::new();
    for node in local {
        let Some(deleted) = set.get(&node.id).and_then(|r| r.delete_stamp()) else {
            continue;
        };
        let own = !device.is_empty() && deleted.device == device;
        if own || (base.is_some() && !based.contains_key(node.id.as_str())) {
            revived.insert(&node.id);
        } else {
            left.insert(&node.id);
        }
    }
    let local: Vec<&LocalNode> = local
        .iter()
        .filter(|n| !left.contains(n.id.as_str()))
        .collect();
    let live = |id: &str| set.get(id).filter(|r| !r.is_deleted());

    let mut edits = Vec::new();
    // Writes `field` unless the records have it, or the platform has it as it went up.
    let set_field = |edits: &mut Vec<Edit>,
                     node: &LocalNode,
                     field: &str,
                     value: Value,
                     went_up: Option<&Value>| {
        let have = live(&node.id).and_then(|r| r.value(field));
        if have == Some(&value) || (have.is_some() && went_up == Some(&value)) {
            return;
        }
        edits.push(Edit::Set {
            id: node.id.clone(),
            kind: node.kind.clone(),
            field: field.to_string(),
            value,
        });
    };

    // Siblings in order, per parent.
    let mut siblings: BTreeMap<Option<&str>, Vec<&LocalNode>> = BTreeMap::new();
    for &node in &local {
        siblings
            .entry(node.parent.as_deref())
            .or_default()
            .push(node);
        let before = based
            .get(node.id.as_str())
            .filter(|_| !revived.contains(node.id.as_str()));
        if revived.contains(node.id.as_str()) {
            edits.push(Edit::Revive {
                id: node.id.clone(),
                kind: node.kind.clone(),
            });
            let old = set.get(&node.id).expect("revived nodes have records");
            for (field, f) in &old.fields {
                let ours = [PARENT, POSITION, REVIVED].contains(&field.as_str());
                if !ours && !f.value.is_null() && !node.fields.contains_key(field) {
                    edits.push(Edit::Set {
                        id: node.id.clone(),
                        kind: node.kind.clone(),
                        field: field.clone(),
                        value: Value::Null,
                    });
                }
            }
        }
        for (field, value) in &node.fields {
            let went_up = before.and_then(|b| b.fields.get(field));
            set_field(&mut edits, node, field, value.clone(), went_up);
        }
        let parent = node.parent.clone().map_or(Value::Null, Value::from);
        let went_up = before.map(|b| b.parent.clone().map_or(Value::Null, Value::from));
        set_field(&mut edits, node, PARENT, parent, went_up.as_ref());
    }

    for (parent, nodes) in siblings {
        // A node keeps its key only if it already has this parent.
        let keys: Vec<Option<&str>> = nodes
            .iter()
            .map(|n| {
                let r = live(&n.id)?;
                (r.text(PARENT) == parent)
                    .then(|| r.text(POSITION))
                    .flatten()
                    .filter(|k| position::is_valid(k))
            })
            .collect();
        // In the order they went up, each with a key: the platform moved none of them, so an
        // order (or parent) the records have from elsewhere stays.
        let unmoved = nodes.iter().all(|n| {
            live(&n.id)
                .and_then(|r| r.text(POSITION))
                .is_some_and(position::is_valid)
        }) && base_siblings.get(&parent).is_some_and(|was| {
            was.len() == nodes.len() && was.iter().zip(&nodes).all(|(w, n)| *w == n.id)
        });
        if unmoved {
            continue;
        }
        let keep = keep_in_order(&keys);
        let mut previous: Option<String> = None;
        let mut i = 0;
        while i < nodes.len() {
            if keep.contains(&i) {
                previous = keys[i].map(str::to_string);
                i += 1;
                continue;
            }
            // A run of nodes that need keys, up to the next that keeps its own.
            let end = (i..nodes.len())
                .find(|j| keep.contains(j))
                .unwrap_or(nodes.len());
            let next = keys.get(end).copied().flatten();
            let new_keys = position::spread(previous.as_deref(), next, end - i);
            for (node, key) in nodes[i..end].iter().zip(&new_keys) {
                set_field(&mut edits, node, POSITION, Value::from(key.clone()), None);
            }
            previous = new_keys.last().cloned();
            i = end;
        }
    }

    let present: BTreeSet<&str> = local.iter().map(|n| n.id.as_str()).collect();
    for record in set.live() {
        if kinds.contains(&record.kind)
            && scope.is_none_or(|s| s.covers(record))
            && !present.contains(record.id.as_str())
        {
            edits.push(Edit::Delete {
                id: record.id.clone(),
                kind: record.kind.clone(),
            });
        }
    }
    edits
}

/// The tree the records of `kinds` describe, each parent before its children and siblings in
/// order, with each node's fields but `parent`, `position` and `revived` (and a field cleared to
/// `null` is none): what the platform's tree should become.
pub fn target(set: &RecordSet, kinds: &[Kind], scope: Option<Scope>) -> Vec<LocalNode> {
    let tree = Tree::read(set, kinds);
    let mut out = Vec::new();
    visit(&tree, set, scope, None, &mut out);
    out
}

fn visit(
    tree: &Tree,
    set: &RecordSet,
    scope: Option<Scope>,
    parent: Option<&str>,
    out: &mut Vec<LocalNode>,
) {
    for id in tree.children(parent) {
        let record = set.get(id).expect("the tree's records are in the set");
        if !scope.is_none_or(|s| s.covers(record)) {
            continue;
        }
        out.push(LocalNode {
            id: id.to_string(),
            kind: record.kind.clone(),
            parent: parent.map(str::to_string),
            fields: record
                .fields
                .iter()
                .filter(|(name, f)| {
                    ![PARENT, POSITION, REVIVED].contains(&name.as_str()) && !f.value.is_null()
                })
                .map(|(name, f)| (name.clone(), f.value.clone()))
                .collect(),
        });
        visit(tree, set, scope, Some(id), out);
    }
}

#[cfg(test)]
mod tests {
    use super::super::clock::Stamp;
    use super::*;
    use serde_json::json;

    fn node(id: &str, parent: Option<&str>, title: &str) -> LocalNode {
        let kind = if id.starts_with('f') {
            Kind::BookmarkFolder
        } else {
            Kind::Bookmark
        };
        LocalNode {
            id: id.into(),
            kind,
            parent: parent.map(str::to_string),
            fields: [("title".to_string(), json!(title))].into(),
        }
    }

    const KINDS: [Kind; 2] = [Kind::Bookmark, Kind::BookmarkFolder];

    /// Applies edits as one device would, at `millis`.
    fn apply(set: &mut RecordSet, edits: &[Edit], millis: u64) {
        for edit in edits {
            match edit {
                Edit::Set {
                    id,
                    kind,
                    field,
                    value,
                } => {
                    set.set(
                        id,
                        kind.clone(),
                        field,
                        value.clone(),
                        Stamp::new(millis, 0, "d"),
                    );
                }
                Edit::Delete { id, kind } => {
                    set.delete(id, kind.clone(), Stamp::new(millis, 0, "d"));
                }
                Edit::Revive { id, kind } => {
                    set.revive(id, kind.clone(), Stamp::new(millis, 0, "d"));
                }
            }
        }
    }

    fn ids(nodes: &[LocalNode]) -> Vec<(&str, Option<&str>)> {
        nodes
            .iter()
            .map(|n| (n.id.as_str(), n.parent.as_deref()))
            .collect()
    }

    fn positions(edits: &[Edit]) -> usize {
        edits
            .iter()
            .filter(|e| matches!(e, Edit::Set { field, .. } if field == POSITION))
            .count()
    }

    #[test]
    fn a_tree_round_trips_through_records() {
        let local = vec![
            node("f1", None, "Folder"),
            node("b1", Some("f1"), "One"),
            node("b2", Some("f1"), "Two"),
            node("b3", None, "Three"),
        ];
        let mut set = RecordSet::new();
        let edits = local_edits(&local, &set, &KINDS, None);
        apply(&mut set, &edits, 1);
        let back = target(&set, &KINDS, None);
        assert_eq!(back, local);
        // Nothing changed: no edits.
        assert!(local_edits(&local, &set, &KINDS, None).is_empty());
    }

    #[test]
    fn moving_one_node_writes_one_position_and_one_parent_at_most() {
        let local: Vec<LocalNode> = (0..6).map(|i| node(&format!("b{i}"), None, "x")).collect();
        let mut set = RecordSet::new();
        let e = local_edits(&local, &set, &KINDS, None);
        apply(&mut set, &e, 1);

        // b4 to the front.
        let mut moved = local.clone();
        let b4 = moved.remove(4);
        moved.insert(0, b4);
        let edits = local_edits(&moved, &set, &KINDS, None);
        assert_eq!(edits.len(), 1);
        apply(&mut set, &edits, 2);
        assert_eq!(target(&set, &KINDS, None), moved);

        // b0 into a new folder at the end.
        let mut nested = moved.clone();
        nested.push(node("f9", None, "New"));
        let i = nested.iter().position(|n| n.id == "b0").unwrap();
        let mut b0 = nested.remove(i);
        b0.parent = Some("f9".into());
        nested.push(b0);
        let edits = local_edits(&nested, &set, &KINDS, None);
        // The folder's title, parent and position; b0's parent, and its position unless its old
        // key happens to be the one an only child gets. None of the other siblings change.
        assert!((4..=5).contains(&edits.len()), "{edits:?}");
        assert!(edits
            .iter()
            .all(|e| matches!(e, Edit::Set { id, .. } if id == "f9" || id == "b0")));
        assert!(positions(&edits) >= 1);
        apply(&mut set, &edits, 3);
        assert_eq!(target(&set, &KINDS, None), nested);
    }

    #[test]
    fn edits_and_deletes() {
        let local = vec![node("b1", None, "One"), node("b2", None, "Two")];
        let mut set = RecordSet::new();
        let e = local_edits(&local, &set, &KINDS, None);
        apply(&mut set, &e, 1);
        let renamed = vec![node("b1", None, "Uno")];
        let edits = local_edits(&renamed, &set, &KINDS, None);
        assert_eq!(
            edits,
            vec![
                Edit::Set {
                    id: "b1".into(),
                    kind: Kind::Bookmark,
                    field: "title".into(),
                    value: json!("Uno")
                },
                Edit::Delete {
                    id: "b2".into(),
                    kind: Kind::Bookmark
                },
            ]
        );
        apply(&mut set, &edits, 2);
        assert_eq!(target(&set, &KINDS, None), renamed);
        // Records of other kinds are left alone.
        set.set("s", Kind::Setting, "v", json!(1), Stamp::new(3, 0, "d"));
        assert!(local_edits(&renamed, &set, &KINDS, None).is_empty());
    }

    #[test]
    fn a_record_deleted_elsewhere_and_not_yet_applied_here_stays_deleted() {
        let local = vec![node("b1", None, "One"), node("b2", None, "Two")];
        let mut set = RecordSet::new();
        let e = local_edits(&local, &set, &KINDS, None);
        apply(&mut set, &e, 1);
        set.delete("b1", Kind::Bookmark, Stamp::new(2, 0, "other"));
        // The platform still has it (it hasn't applied the delete yet): nothing is written for
        // it, with or without what was last sent up, and the target drops it.
        for base in [None, Some(&local[..])] {
            let edits = local_edits_since(&local, &set, &KINDS, None, base, "d");
            assert!(edits.is_empty(), "{edits:?}");
        }
        assert_eq!(ids(&target(&set, &KINDS, None)), [("b2", None)]);
    }

    #[test]
    fn a_node_made_again_after_its_delete_comes_back() {
        let local = vec![node("b1", None, "One"), node("b2", None, "Two")];
        let mut set = RecordSet::new();
        let e = local_edits(&local, &set, &KINDS, None);
        apply(&mut set, &e, 1);
        set.set(
            "b1",
            Kind::Bookmark,
            "extra",
            json!("x"),
            Stamp::new(1, 0, "d"),
        );
        set.delete("b1", Kind::Bookmark, Stamp::new(2, 0, "other"));
        // Applied here (b1 went, and that went up), then b1 made again with the same id: a tab
        // pinned again, an extension installed again.
        let without = vec![local[1].clone()];
        assert!(local_edits_since(&without, &set, &KINDS, None, Some(&local), "d").is_empty());
        let edits = local_edits_since(&local, &set, &KINDS, None, Some(&without), "d");
        assert_eq!(
            edits[0],
            Edit::Revive {
                id: "b1".into(),
                kind: Kind::Bookmark
            }
        );
        // A field the old record had and the new node hasn't is cleared.
        assert!(edits.contains(&Edit::Set {
            id: "b1".into(),
            kind: Kind::Bookmark,
            field: "extra".into(),
            value: Value::Null
        }));
        apply(&mut set, &edits, 3);
        assert_eq!(target(&set, &KINDS, None), local);
        assert!(local_edits_since(&local, &set, &KINDS, None, Some(&local), "d").is_empty());
    }

    #[test]
    fn a_node_this_device_deleted_and_made_again_comes_back_whatever_went_up() {
        let local = vec![node("b1", None, "One")];
        let mut set = RecordSet::new();
        let e = local_edits(&local, &set, &KINDS, None);
        apply(&mut set, &e, 1);
        // Deleted here (unpinned) and made again (pinned) before the next time it went up.
        set.delete("b1", Kind::Bookmark, Stamp::new(2, 0, "d"));
        for base in [None, Some(&local[..])] {
            let edits = local_edits_since(&local, &set, &KINDS, None, base, "d");
            let mut copy = set.clone();
            apply(&mut copy, &edits, 3);
            assert_eq!(target(&copy, &KINDS, None), local);
        }
        // Another device's delete is that device's: without what went up, it stays.
        assert!(local_edits_since(&local, &set, &KINDS, None, None, "e").is_empty());
    }

    #[test]
    fn changes_from_elsewhere_not_applied_here_yet_are_not_written_back() {
        let local = vec![
            node("f1", None, "Folder"),
            node("b1", None, "One"),
            node("b2", None, "Two"),
            node("b3", None, "Three"),
        ];
        let mut set = RecordSet::new();
        let e = local_edits(&local, &set, &KINDS, None);
        apply(&mut set, &e, 1);
        // Another device renamed b1, moved b3 to the front and b2 into f1.
        let mut there = vec![
            local[3].clone(),
            local[0].clone(),
            node("b1", None, "Uno"),
            local[2].clone(),
        ];
        there[3].parent = Some("f1".into());
        let mut theirs = set.clone();
        let e = local_edits(&there, &theirs, &KINDS, None);
        apply(&mut theirs, &e, 2);
        set.merge_all(&theirs);
        // This device sends its tree up before applying them: nothing goes.
        let edits = local_edits_since(&local, &set, &KINDS, None, Some(&local), "d");
        assert!(edits.is_empty(), "{edits:?}");
        assert_eq!(target(&set, &KINDS, None), {
            let mut t = there.clone();
            // The target lists f1's child after it.
            let b2 = t.remove(3);
            t.insert(2, b2);
            t
        });
        // Its own rename of b3 still goes, and only that.
        let mut renamed = local.clone();
        renamed[3] = node("b3", None, "Tres");
        let edits = local_edits_since(&renamed, &set, &KINDS, None, Some(&local), "d");
        assert_eq!(
            edits,
            vec![Edit::Set {
                id: "b3".into(),
                kind: Kind::Bookmark,
                field: "title".into(),
                value: json!("Tres")
            }]
        );
    }

    #[test]
    fn many_new_siblings_get_short_keys() {
        let local: Vec<LocalNode> = (0..10_000)
            .map(|i| node(&format!("b{i:05}"), None, "x"))
            .collect();
        let mut set = RecordSet::new();
        let edits = local_edits(&local, &set, &KINDS, None);
        let longest = edits
            .iter()
            .filter_map(|e| match e {
                Edit::Set { field, value, .. } if field == POSITION => value.as_str(),
                _ => None,
            })
            .map(str::len)
            .max();
        assert!(longest.is_some_and(|n| n <= 4), "{longest:?}");
        apply(&mut set, &edits, 1);
        assert_eq!(target(&set, &KINDS, None), local);
        // Ten more at the end, one export each, stay short too.
        let mut more = local.clone();
        for i in 0..10 {
            more.push(node(&format!("c{i}"), None, "y"));
            let e = local_edits(&more, &set, &KINDS, None);
            assert_eq!(positions(&e), 1);
            apply(&mut set, &e, 2 + i);
        }
        assert_eq!(target(&set, &KINDS, None), more);
    }

    #[test]
    fn two_devices_inserting_at_the_same_place_keep_both() {
        let base = vec![node("b1", None, "A"), node("b2", None, "B")];
        let mut set = RecordSet::new();
        let e = local_edits(&base, &set, &KINDS, None);
        apply(&mut set, &e, 1);
        let (mut one, mut two) = (set.clone(), set.clone());
        let with_x = vec![base[0].clone(), node("x", None, "X"), base[1].clone()];
        let with_y = vec![base[0].clone(), node("y", None, "Y"), base[1].clone()];
        let e = local_edits(&with_x, &one, &KINDS, None);
        apply(&mut one, &e, 2);
        let e = local_edits(&with_y, &two, &KINDS, None);
        apply(&mut two, &e, 2);
        one.merge_all(&two);
        let merged = target(&one, &KINDS, None);
        let order: Vec<&str> = merged.iter().map(|n| n.id.as_str()).collect();
        assert_eq!(order.len(), 4);
        assert_eq!((order[0], order[3]), ("b1", "b2"));
    }

    #[test]
    fn a_scope_keeps_each_profiles_records_apart() {
        let with_profile = |mut n: LocalNode, p: &str| {
            n.fields.insert("profile".into(), json!(p));
            n
        };
        let work = vec![with_profile(node("w1", None, "Work"), "work")];
        let home = vec![with_profile(node("h1", None, "Home"), "home")];
        let (w, h) = (json!("work"), json!("home"));
        let work_scope = Scope {
            field: "profile",
            value: &w,
        };
        let home_scope = Scope {
            field: "profile",
            value: &h,
        };
        let mut set = RecordSet::new();
        let e = local_edits(&work, &set, &KINDS, Some(work_scope));
        apply(&mut set, &e, 1);
        let e = local_edits(&home, &set, &KINDS, Some(home_scope));
        apply(&mut set, &e, 2);
        // Neither deleted the other's.
        assert_eq!(target(&set, &KINDS, Some(work_scope)), work);
        assert_eq!(target(&set, &KINDS, Some(home_scope)), home);
        assert_eq!(target(&set, &KINDS, None).len(), 2);
        // An empty profile deletes only its own.
        let e = local_edits(&[], &set, &KINDS, Some(home_scope));
        assert_eq!(e.len(), 1);
    }

    #[test]
    fn nodes_round_trip_through_json() {
        let nodes = vec![node("f1", None, "F"), node("b1", Some("f1"), "B")];
        assert_eq!(nodes_from_json(&nodes_to_json(&nodes)), Some(nodes));
        for bad in [
            "nope",
            "{}",
            r#"[{"kind": "bookmark", "parent": null, "fields": {}}]"#,
            r#"[{"id": "a", "parent": null, "fields": {}}]"#,
            r#"[{"id": "a", "kind": "bookmark", "parent": 5, "fields": {}}]"#,
            r#"[{"id": "a", "kind": "bookmark", "parent": null}]"#,
        ] {
            assert_eq!(nodes_from_json(bad), None, "{bad}");
        }
    }

    #[test]
    fn keep_in_order_finds_the_longest_increasing_run() {
        let keys = [Some("B"), Some("A"), None, Some("C"), Some("D"), Some("0V")];
        let keep = keep_in_order(&keys);
        assert_eq!(keep.len(), 3);
        assert!(keep.contains(&3) && keep.contains(&4));
        assert!(keep_in_order(&[]).is_empty());
        assert!(keep_in_order(&[None, None]).is_empty());
    }

    #[test]
    fn target_lists_parents_before_children() {
        let local = vec![
            node("f1", None, "F1"),
            node("f2", Some("f1"), "F2"),
            node("b1", Some("f2"), "B1"),
            node("b2", Some("f1"), "B2"),
            node("b3", None, "B3"),
        ];
        let mut set = RecordSet::new();
        let e = local_edits(&local, &set, &KINDS, None);
        apply(&mut set, &e, 1);
        assert_eq!(
            ids(&target(&set, &KINDS, None)),
            [
                ("f1", None),
                ("f2", Some("f1")),
                ("b1", Some("f2")),
                ("b2", Some("f1")),
                ("b3", None)
            ]
        );
    }
}

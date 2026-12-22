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
//! Order is kept in `position` keys. When nodes move, those still in the order they were last
//! reported in keep their records' keys, whatever order another device gave them since; only the
//! others get new keys ([`keys_since`]). Without a last report the longest run of siblings
//! already in the records' order keeps its keys. So a move writes one field, not one per sibling.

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

/// The records a mirror covers: those whose `field` is `value` (a profile's bookmarks). Fields
/// joined by commas name several, and `value` is then an array of their values in order (a
/// space's pinned tabs: `space,pinned` and `["<space id>", true]`).
#[derive(Debug, Clone, Copy)]
pub struct Scope<'a> {
    pub field: &'a str,
    pub value: &'a Value,
}

impl Scope<'_> {
    pub fn covers(&self, record: &super::records::Record) -> bool {
        if !self.field.contains(',') {
            return record.value(self.field) == Some(self.value);
        }
        let Some(values) = self.value.as_array() else {
            return false;
        };
        let fields: Vec<&str> = self.field.split(',').collect();
        fields.len() == values.len()
            && fields
                .iter()
                .zip(values)
                .all(|(f, v)| record.value(f) == Some(v))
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
    /// extension installed again): it comes back (`RecordSet::revive`). Comes before its sets,
    /// which go up whole.
    Revive {
        id: String,
        kind: Kind,
    },
    /// The record's sets that follow go up whole, values the records have included: it is new
    /// here, or moved here from another scope. Changes nothing itself.
    Whole {
        id: String,
        kind: Kind,
    },
}

/// The record an edit is to.
pub fn edit_id(edit: &Edit) -> &str {
    match edit {
        Edit::Set { id, .. }
        | Edit::Delete { id, .. }
        | Edit::Revive { id, .. }
        | Edit::Whole { id, .. } => id,
    }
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

/// The keys siblings have between keys `low` and `high`, in order: the longest run of `keys`
/// (`None`: without one) already in order there keep theirs, the others get new ones between.
fn keys_between(keys: &[Option<&str>], low: Option<&str>, high: Option<&str>) -> Vec<String> {
    let there: Vec<Option<&str>> = keys
        .iter()
        .map(|key| key.filter(|k| low.is_none_or(|l| *k > l) && high.is_none_or(|h| *k < h)))
        .collect();
    let keep = keep_in_order(&there);
    let mut out: Vec<String> = Vec::with_capacity(keys.len());
    while out.len() < keys.len() {
        let i = out.len();
        if let Some(key) = there[i].filter(|_| keep.contains(&i)) {
            out.push(key.to_string());
            continue;
        }
        let next = keep.range(i..).next().copied();
        let end = next.unwrap_or(keys.len());
        let before = out.last().map(String::as_str).or(low);
        let after = next.and_then(|n| there[n]).or(high);
        out.extend(position::spread(before, after, end - i));
    }
    out
}

/// The keys to give siblings, by index, for an order made here since they were last reported.
/// `was_at`: where each was among them then (`None`: new here, or without a key), and `keys` the
/// records' keys of those that have this parent there too. The longest run still in its order
/// gets none: the records' order of those stays. Each of the others goes right after the one
/// before it here, or, first here, right before the next one that stays, if its key isn't there
/// already; the records' order may not be this device's, so its key is made against its
/// neighbours there.
fn keys_since(was_at: &[Option<usize>], keys: &[Option<&str>]) -> Vec<(usize, String)> {
    let stay = keep_in_order(was_at);
    let kept: BTreeSet<&str> = stay.iter().filter_map(|&i| keys[i]).collect();
    let mut out = Vec::new();
    let mut previous: Option<String> = None;
    let mut i = 0;
    while i < was_at.len() {
        if stay.contains(&i) {
            previous = keys[i].map(str::to_string).or(previous);
            i += 1;
            continue;
        }
        let end = (i..was_at.len())
            .find(|j| stay.contains(j))
            .unwrap_or(was_at.len());
        let (low, high) = match &previous {
            Some(p) => (Some(p.as_str()), kept.iter().find(|k| **k > p.as_str())),
            None => {
                let next = stay.range(end..).find_map(|&j| keys[j]);
                let high = next.and_then(|n| kept.get(n));
                let low = high.and_then(|h| kept.iter().rev().find(|k| *k < h));
                (low.copied(), high)
            }
        };
        let new = keys_between(&keys[i..end], low, high.copied());
        previous = new.last().cloned();
        out.extend((i..end).zip(new));
        i = end;
    }
    out
}

/// The longest strictly increasing run of keys, by index: those keep their keys.
fn keep_in_order<K: Ord>(keys: &[Option<K>]) -> BTreeSet<usize> {
    // Patience sorting over the indexes that have a key.
    let mut tails: Vec<usize> = Vec::new();
    let mut previous: Vec<Option<usize>> = vec![None; keys.len()];
    for (i, key) in keys.iter().enumerate() {
        let Some(key) = key else { continue };
        let at = tails.partition_point(|&t| keys[t].as_ref() < Some(key));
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

/// The edits that bring `local`'s nodes into the records of `kinds` in `set`: new and changed
/// fields, parents and positions, deleting nothing ([`local_edits_since`] with no base, as on
/// meeting the group).
pub fn local_edits(
    local: &[LocalNode],
    set: &RecordSet,
    kinds: &[Kind],
    scope: Option<Scope>,
) -> Vec<Edit> {
    local_edits_since(local, set, kinds, scope, None)
}

/// [`local_edits`] for a platform whose tree was `base` (`None`: not known) when it last
/// reported it (docs/design.md §8.3, Mirrors): what it changed since, and only that, so a change
/// from another device it hasn't applied yet is never written over.
///
/// - A field, parent or order the platform still has as `base` had it is left as the records
///   have it: closing one tab doesn't undo an order another device gave the rest.
/// - A node in `base` that the platform no longer has was removed here: its record is deleted.
///   Without a `base` nothing is (meeting the group adds, never removes).
/// - A node whose record is deleted comes back ([`Edit::Revive`]) only if `base` doesn't have it:
///   the platform made it again. One `base` has is a delete from elsewhere not applied here yet,
///   and is left alone, also once its record is forgotten. A tab made again always has a new id
///   ([`super::tabs`]), so one closed elsewhere that the platform still has is only still
///   closing: it doesn't come back.
/// - A node whose record left this scope (another device moved it: pinned, unpinned, to another
///   space or profile) while `base` has it here is a move not applied here yet, and is left alone
///   too.
/// - A node made, revived or moved into this scope goes up whole: every field, its parent and
///   its position ([`Edit::Whole`]), so a device that dropped the record's old fields gets a
///   complete record. A revived record's other fields are cleared.
pub fn local_edits_since(
    local: &[LocalNode],
    set: &RecordSet,
    kinds: &[Kind],
    scope: Option<Scope>,
    base: Option<&[LocalNode]>,
) -> Vec<Edit> {
    local_edits_by(local, set, kinds, scope, base, None, "")
}

/// [`local_edits_since`] on device `device`: a node whose record this device deleted, and that
/// `base` doesn't have, comes back even without a base (a tab moved into a space that hasn't
/// reported yet, after the space it left deleted its record).
///
/// `sent`: without a base, the tree as this device last sent it, if known (saved by a version
/// that kept no bases). It says only what is unchanged here since, which the records' newer
/// values aren't written over with; it is no proof that a node missing here was removed.
#[allow(clippy::too_many_arguments)]
pub fn local_edits_by(
    local: &[LocalNode],
    set: &RecordSet,
    kinds: &[Kind],
    scope: Option<Scope>,
    base: Option<&[LocalNode]>,
    sent: Option<&[LocalNode]>,
    device: &str,
) -> Vec<Edit> {
    fn by_id(nodes: &[LocalNode]) -> BTreeMap<&str, &LocalNode> {
        nodes.iter().map(|n| (n.id.as_str(), n)).collect()
    }
    let based = by_id(base.unwrap_or_default());
    let known_nodes = base.or(sent).unwrap_or_default();
    let known = by_id(known_nodes);
    let mut base_siblings: BTreeMap<Option<&str>, Vec<&str>> = BTreeMap::new();
    for n in known_nodes {
        base_siblings
            .entry(n.parent.as_deref())
            .or_default()
            .push(&n.id);
    }

    // Nodes whose record is deleted: made again here (revived), or not removed here yet (left);
    // and nodes moved out of this scope elsewhere, not applied here yet (left).
    let mut revived: BTreeSet<&str> = BTreeSet::new();
    let mut left: BTreeSet<&str> = BTreeSet::new();
    for node in local {
        let in_base = based.contains_key(node.id.as_str());
        let Some(record) = set.get(&node.id) else {
            if in_base {
                left.insert(&node.id);
            }
            continue;
        };
        let Some(deleted) = record.delete_stamp() else {
            if known.contains_key(node.id.as_str()) && scope.is_some_and(|s| !s.covers(record)) {
                left.insert(&node.id);
            }
            continue;
        };
        let own = !device.is_empty() && deleted.device == device;
        // Its id was never another tab's, so it was open here all along. Moved here from another
        // scope since, it stays: the user did that.
        let closing = matches!(record.kind, Kind::Tab | Kind::TodayTab)
            && scope.is_none_or(|s| s.covers(record));
        if !in_base && (own || (base.is_some() && !closing)) {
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
    // Made here, revived, or moved here from another scope: goes up whole.
    let whole: BTreeSet<&str> = local
        .iter()
        .filter(|n| {
            revived.contains(n.id.as_str())
                || live(&n.id).is_none_or(|r| scope.is_some_and(|s| !s.covers(r)))
        })
        .map(|n| n.id.as_str())
        .collect();

    let mut edits = Vec::new();
    // Writes `field` unless the records have it, or the platform has it as it went up; always
    // for a node going up whole.
    let set_field = |edits: &mut Vec<Edit>,
                     node: &LocalNode,
                     field: &str,
                     value: Value,
                     went_up: Option<&Value>| {
        if !whole.contains(node.id.as_str()) {
            let have = live(&node.id).and_then(|r| r.value(field));
            if have == Some(&value) || (have.is_some() && went_up == Some(&value)) {
                return;
            }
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
        let before = known
            .get(node.id.as_str())
            .filter(|_| !revived.contains(node.id.as_str()));
        if whole.contains(node.id.as_str()) && !revived.contains(node.id.as_str()) {
            edits.push(Edit::Whole {
                id: node.id.clone(),
                kind: node.kind.clone(),
            });
        }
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
        if let Some(was) = base_siblings.get(&parent) {
            let ranks: BTreeMap<&str, usize> =
                was.iter().enumerate().map(|(i, id)| (*id, i)).collect();
            let was_at: Vec<Option<usize>> = nodes
                .iter()
                .map(|n| {
                    let has_key = live(&n.id)
                        .and_then(|r| r.text(POSITION))
                        .is_some_and(position::is_valid);
                    (has_key && !whole.contains(n.id.as_str()))
                        .then(|| ranks.get(n.id.as_str()).copied())
                        .flatten()
                })
                .collect();
            for (i, key) in keys_since(&was_at, &keys) {
                set_field(&mut edits, nodes[i], POSITION, Value::from(key), None);
            }
            continue;
        }
        for (node, key) in nodes.iter().zip(keys_between(&keys, None, None)) {
            set_field(&mut edits, node, POSITION, Value::from(key), None);
        }
    }

    let present: BTreeSet<&str> = local
        .iter()
        .map(|n| n.id.as_str())
        .chain(left.iter().copied())
        .collect();
    for record in set.live() {
        if kinds.contains(&record.kind)
            && scope.is_none_or(|s| s.covers(record))
            && based.contains_key(record.id.as_str())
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

/// Whether `local` isn't the model `base` is of: it has none of its nodes. The model's file was
/// lost or reset, which isn't the user removing them all ([`super::engine::Engine::mirror_local`]).
pub fn lost(base: &[LocalNode], local: &[LocalNode]) -> bool {
    let here: BTreeSet<&str> = local.iter().map(|n| n.id.as_str()).collect();
    !base.is_empty() && !base.iter().any(|n| here.contains(n.id.as_str()))
}

/// The tree the records of `kinds` describe, each parent before its children and siblings in
/// order, with each node's fields but `parent`, `position` and `revived` (and a field cleared to
/// `null` is none): what the platform's tree should become.
///
/// The tree is read over the scope's records alone: a record whose parent is outside the scope
/// (moved to another profile or space while its parent stayed) is at the scope's top level.
pub fn target(set: &RecordSet, kinds: &[Kind], scope: Option<Scope>) -> Vec<LocalNode> {
    let tree = Tree::read_where(set, kinds, |r| scope.is_none_or(|s| s.covers(r)));
    let mut out = Vec::new();
    // What is still to visit, the next one last: another device may nest folders deeper than the
    // stack.
    let below = |parent: Option<&str>| -> Vec<(Option<String>, String)> {
        let parent_id = parent.map(str::to_string);
        tree.children(parent)
            .into_iter()
            .rev()
            .map(|id| (parent_id.clone(), id.to_string()))
            .collect()
    };
    let mut next = below(None);
    while let Some((parent, id)) = next.pop() {
        let record = set.get(&id).expect("the tree's records are in the set");
        out.push(LocalNode {
            id: id.clone(),
            kind: record.kind.clone(),
            parent,
            fields: record
                .fields
                .iter()
                .filter(|(name, f)| {
                    ![PARENT, POSITION, REVIVED].contains(&name.as_str()) && !f.value.is_null()
                })
                .map(|(name, f)| (name.clone(), f.value.clone()))
                .collect(),
        });
        next.extend(below(Some(&id)));
    }
    out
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
                Edit::Whole { .. } => {}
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
        let edits: Vec<Edit> = local_edits(&nested, &set, &KINDS, None)
            .into_iter()
            .filter(|e| !matches!(e, Edit::Whole { .. }))
            .collect();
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
        let edits = local_edits_since(&renamed, &set, &KINDS, None, Some(&local));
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
            let edits = local_edits_since(&local, &set, &KINDS, None, base);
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
        assert!(local_edits_since(&without, &set, &KINDS, None, Some(&local)).is_empty());
        let edits = local_edits_since(&local, &set, &KINDS, None, Some(&without));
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
        assert!(local_edits_since(&local, &set, &KINDS, None, Some(&local)).is_empty());
    }

    #[test]
    fn a_node_removed_here_and_made_again_comes_back() {
        let local = vec![node("b1", None, "One")];
        let mut set = RecordSet::new();
        let e = local_edits_since(&local, &set, &KINDS, None, Some(&[]));
        apply(&mut set, &e, 1);
        // Removed here (unpinned): the report without it deletes its record.
        let edits = local_edits_since(&[], &set, &KINDS, None, Some(&local));
        assert_eq!(
            edits,
            [Edit::Delete {
                id: "b1".into(),
                kind: Kind::Bookmark
            }]
        );
        apply(&mut set, &edits, 2);
        // Made again (pinned): the base doesn't have it, so it comes back, whole.
        let edits = local_edits_since(&local, &set, &KINDS, None, Some(&[]));
        apply(&mut set, &edits, 3);
        assert_eq!(target(&set, &KINDS, None), local);
        // Without a base (meeting the group) a deleted record stays deleted.
        set.delete("b1", Kind::Bookmark, Stamp::new(4, 0, "d"));
        assert!(local_edits_since(&local, &set, &KINDS, None, None).is_empty());
    }

    #[test]
    fn a_node_new_revived_or_moved_into_the_scope_goes_up_whole() {
        let local = vec![node("b1", None, "One")];
        let mut set = RecordSet::new();
        let edits = local_edits_since(&local, &set, &KINDS, None, Some(&[]));
        assert_eq!(
            edits[0],
            Edit::Whole {
                id: "b1".into(),
                kind: Kind::Bookmark
            }
        );
        apply(&mut set, &edits, 1);
        // Moved from profile p to profile q, with its title unchanged: every field goes.
        set.set(
            "b1",
            Kind::Bookmark,
            "profile",
            json!("p"),
            Stamp::new(2, 0, "d"),
        );
        let mut moved = local.clone();
        moved[0].fields.insert("profile".into(), json!("q"));
        let q = json!("q");
        let scope = Some(Scope {
            field: "profile",
            value: &q,
        });
        let edits = local_edits_since(&moved, &set, &KINDS, scope, Some(&[]));
        let fields: BTreeSet<&str> = edits
            .iter()
            .filter_map(|e| match e {
                Edit::Set { field, .. } => Some(field.as_str()),
                _ => None,
            })
            .collect();
        assert_eq!(fields, ["parent", "position", "profile", "title"].into());
    }

    #[test]
    fn a_move_out_of_the_scope_from_elsewhere_isnt_undone_by_a_report_from_before_it() {
        let mut set = RecordSet::new();
        let s = json!("s");
        let scope = Some(Scope {
            field: "space",
            value: &s,
        });
        let mut tab = node("t", None, "T");
        tab.fields.insert("space".into(), json!("s"));
        let local = vec![tab];
        let e = local_edits_since(&local, &set, &KINDS, scope, Some(&[]));
        apply(&mut set, &e, 1);
        // Another device moves it to space r; this one hasn't applied that yet.
        set.set(
            "t",
            Kind::Bookmark,
            "space",
            json!("r"),
            Stamp::new(9, 0, "d"),
        );
        assert!(local_edits_since(&local, &set, &KINDS, scope, Some(&local)).is_empty());
        // Gone from here once applied: no delete either.
        assert!(local_edits_since(&[], &set, &KINDS, scope, Some(&local)).is_empty());
        // Moved here by this one (its base didn't have it here): it goes up whole.
        let edits = local_edits_since(&local, &set, &KINDS, scope, Some(&[]));
        assert!(edits.contains(&Edit::Set {
            id: "t".into(),
            kind: Kind::Bookmark,
            field: "space".into(),
            value: json!("s"),
        }));
    }

    #[test]
    fn a_node_this_device_deleted_comes_back_even_without_a_base() {
        let mut set = RecordSet::new();
        let local = vec![node("t", None, "T")];
        let e = local_edits(&local, &set, &KINDS, None);
        apply(&mut set, &e, 1);
        set.delete("t", Kind::Bookmark, Stamp::new(5, 0, "me"));
        // Its own delete: made again (moved here from where it was deleted).
        let edits = local_edits_by(&local, &set, &KINDS, None, None, None, "me");
        assert_eq!(
            edits[0],
            Edit::Revive {
                id: "t".into(),
                kind: Kind::Bookmark
            }
        );
        // Another's, or one its base has: not applied here yet.
        assert!(local_edits_by(&local, &set, &KINDS, None, None, None, "other").is_empty());
        assert!(local_edits_by(&local, &set, &KINDS, None, Some(&local), None, "me").is_empty());
    }

    #[test]
    fn a_scope_of_several_fields_covers_records_with_all_of_them() {
        let mut set = RecordSet::new();
        let st = Stamp::new(1, 0, "d");
        set.set("t", Kind::Tab, "space", json!("s"), st.clone());
        set.set("t", Kind::Tab, "pinned", json!(true), st);
        let r = set.get("t").unwrap();
        let scope = |field, value: &Value| Scope { field, value }.covers(r);
        assert!(scope("space,pinned", &json!(["s", true])));
        assert!(!scope("space,pinned", &json!(["s", false])));
        assert!(!scope("space,pinned", &json!(["s"])));
        assert!(!scope("space,pinned", &json!("s")));
        assert!(scope("space", &json!("s")));
    }

    #[test]
    fn a_record_whose_parent_is_in_another_scope_is_at_the_top_level() {
        let mut set = RecordSet::new();
        let s = |set: &mut RecordSet, id: &str, kind: Kind, f: &str, v: Value| {
            set.set(id, kind, f, v, Stamp::new(1, 0, "d"));
        };
        s(&mut set, "f1", Kind::BookmarkFolder, "profile", json!("p"));
        s(&mut set, "f1", Kind::BookmarkFolder, "title", json!("F"));
        s(&mut set, "b1", Kind::Bookmark, "profile", json!("q"));
        s(&mut set, "b1", Kind::Bookmark, "title", json!("One"));
        s(&mut set, "b1", Kind::Bookmark, PARENT, json!("f1"));
        let q = json!("q");
        let scope = Some(Scope {
            field: "profile",
            value: &q,
        });
        assert_eq!(ids(&target(&set, &KINDS, scope)), [("b1", None)]);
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
        let edits = local_edits_since(&local, &set, &KINDS, None, Some(&local));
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
        let edits = local_edits_since(&renamed, &set, &KINDS, None, Some(&local));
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
        let e = local_edits_since(&[], &set, &KINDS, Some(home_scope), Some(&home));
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
        assert!(keep_in_order::<&str>(&[]).is_empty());
        assert!(keep_in_order::<&str>(&[None, None]).is_empty());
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

    #[test]
    fn what_the_base_never_had_is_not_deleted() {
        let mut set = RecordSet::new();
        let theirs = [node("b1", None, "Theirs")];
        let edits = local_edits(&theirs, &set, &KINDS, None);
        apply(&mut set, &edits, 1_000);
        let mine = [node("b2", None, "Mine")];
        // Meeting the group, and a report from before the other device's node was applied here.
        for base in [None, Some(&mine[..])] {
            let edits = local_edits_since(&mine, &set, &KINDS, None, base);
            assert!(
                !edits.iter().any(|e| matches!(e, Edit::Delete { .. })),
                "{base:?}: {edits:?}"
            );
        }
    }
}

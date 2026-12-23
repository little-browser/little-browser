// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! The browser's profiles as records (docs/design.md §8.3, docs/ux.md §15): each one a record of
//! kind `profile` with its name, whose id is the one bookmarks and spaces name in their `profile`
//! field. Every device keeps the id of each of its profiles (on Chromium platforms in Local
//! State); these rules say which ids they take and what a device does to its profiles so they
//! match the records.
//!
//! - **Meeting the group** ([`adopted_ids`]): once a device has read the group, each of its
//!   profiles the group doesn't know yet takes the id of the group's profile with the same name,
//!   so the "Personal" every device starts with is one profile, not one per device. The others
//!   go up as new profiles, one that the group deleted before this device joined too
//!   (`Engine::meet_profiles`).
//! - **Following the records** ([`changes`]): a profile the records have and the device doesn't
//!   is made, and one renamed elsewhere is renamed. One is deleted only when its record is
//!   (`Engine::unconfirmed_profiles`), never for not being in the records: its passwords,
//!   cookies and history are only here.
//! - **Deleting one** writes only its record's delete. While it is deleted nothing that names it
//!   changes ([`frozen`]); each device confirms once it no longer has the profile
//!   ([`DONE`]), and one that keeps it renews it under a derived id
//!   (`Engine::renew_profile`). Once every device of the group has confirmed, every device drops
//!   the profile and everything that names it or its spaces ([`droppable`]).

use std::collections::BTreeSet;

use serde_json::{json, Value};

use super::mirror::LocalNode;
use super::records::{Kind, Record, RecordSet};

/// The start of a deleted profile's fields that confirm its delete: `done:<device id>`.
pub const DONE: &str = "done:";

/// The field naming a record's profile (bookmarks, folders, spaces, settings, kinds kept by key).
pub const PROFILE: &str = "profile";

/// The field naming a tab's or tab group's space.
pub const SPACE: &str = "space";

/// The profiles whose records are deleted and not dropped yet, in id order.
pub fn deleted(set: &RecordSet) -> Vec<String> {
    set.records()
        .filter(|r| r.kind == Kind::Profile && r.is_deleted())
        .map(|r| r.id.clone())
        .collect()
}

/// Whether `device` confirmed that it no longer has deleted profile `profile`.
pub fn confirmed(profile: &Record, device: &str) -> bool {
    profile.value(&format!("{DONE}{device}")) == Some(&Value::Bool(true))
}

/// What names one of `profiles` (deleted ones) and so is frozen: the profiles themselves, what
/// has one of them in its `profile` field, and what has in its `space` field a space of theirs.
/// `fields` are a record's or a node's. Never what says who has the group's keys
/// ([`Kind::keeps_keys`]).
pub fn frozen(
    set: &RecordSet,
    profiles: &BTreeSet<String>,
    id: &str,
    fields: impl Fn(&str) -> Option<Value>,
) -> bool {
    if profiles.is_empty() || set.get(id).is_some_and(|r| r.kind.keeps_keys()) {
        return false;
    }
    let names = |field: &str, ids: &dyn Fn(&str) -> bool| {
        fields(field)
            .as_ref()
            .and_then(Value::as_str)
            .is_some_and(ids)
    };
    let space_of_profile = |space: &str| {
        set.get(space)
            .and_then(|s| s.text(PROFILE))
            .is_some_and(|p| profiles.contains(p))
    };
    profiles.contains(id)
        || names(PROFILE, &|p| profiles.contains(p))
        || names(SPACE, &space_of_profile)
}

/// The deleted profiles that every device of `devices` confirmed, and what goes with each
/// ([`with_what_names`]). Only those that `went_up` says so of: until then the delete, or this
/// device's confirmation of it, is still to go up, and would be lost with the profile.
pub fn droppable(
    set: &RecordSet,
    devices: &[String],
    went_up: impl Fn(&str) -> bool,
) -> BTreeSet<String> {
    let profiles: BTreeSet<String> = set
        .records()
        .filter(|r| r.kind == Kind::Profile && r.is_deleted())
        .filter(|r| !devices.is_empty() && devices.iter().all(|d| confirmed(r, d)))
        .filter(|r| went_up(&r.id))
        .map(|r| r.id.clone())
        .collect();
    with_what_names(set, &profiles)
}

/// The ids of the records that go with `profiles` (deleted ones): theirs, those of every record
/// naming one, and those of every record naming one of their spaces.
pub fn with_what_names(set: &RecordSet, profiles: &BTreeSet<String>) -> BTreeSet<String> {
    set.records()
        .filter(|r| frozen(set, profiles, &r.id, |f| r.value(f).cloned()))
        .map(|r| r.id.clone())
        .collect()
}

/// The name a profile made from a record without one gets.
pub const UNNAMED: &str = "Profile";

/// One profile: its record id and its name.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Profile {
    pub id: String,
    pub name: String,
}

/// The device's profiles as the mirror's nodes, in order.
pub fn to_nodes(profiles: &[Profile]) -> Vec<LocalNode> {
    profiles
        .iter()
        .map(|p| LocalNode {
            id: p.id.clone(),
            kind: Kind::Profile,
            parent: None,
            fields: [("name".to_string(), json!(p.name))].into(),
        })
        .collect()
}

/// The profiles the mirror's target describes (its profile nodes, in order).
pub fn from_nodes(nodes: &[LocalNode]) -> Vec<Profile> {
    nodes
        .iter()
        .filter(|n| n.kind == Kind::Profile)
        .map(|n| Profile {
            id: n.id.clone(),
            name: n
                .fields
                .get("name")
                .and_then(Value::as_str)
                .unwrap_or_default()
                .to_string(),
        })
        .collect()
}

/// The id each of the device's profiles (`local`) takes on meeting the group's (`synced`, its live
/// profiles): its own when the records have ever had it (`had`, live or deleted: one deleted
/// elsewhere must not take another's id), else that of the first of the group's profiles with
/// its name that no profile here has or took, else its own.
pub fn adopted_ids(local: &[Profile], synced: &[Profile], had: &BTreeSet<String>) -> Vec<String> {
    let synced_ids: BTreeSet<&str> = synced
        .iter()
        .map(|p| p.id.as_str())
        .chain(had.iter().map(String::as_str))
        .collect();
    let mut taken: BTreeSet<&str> = local.iter().map(|p| p.id.as_str()).collect();
    local
        .iter()
        .map(|p| {
            if synced_ids.contains(p.id.as_str()) {
                return p.id.clone();
            }
            match synced
                .iter()
                .find(|s| s.name == p.name && !taken.contains(s.id.as_str()))
            {
                Some(s) => {
                    taken.insert(&s.id);
                    s.id.clone()
                }
                None => p.id.clone(),
            }
        })
        .collect()
}

/// What a device does to its profiles so they match the records.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changes {
    /// Profiles to make, in the records' order, each with its id.
    pub create: Vec<Profile>,
    /// The device's profiles (indexes into `local`) to rename, with their new names.
    pub rename: Vec<(usize, String)>,
}

/// What changes `local` (the device's profiles, each with its id) to match `target` (the
/// records' profiles). One that isn't in `target` stays as it is.
pub fn changes(local: &[Profile], target: &[Profile]) -> Changes {
    let local_ids: BTreeSet<&str> = local.iter().map(|p| p.id.as_str()).collect();
    let mut changes = Changes {
        create: target
            .iter()
            .filter(|t| !local_ids.contains(t.id.as_str()))
            .map(|t| Profile {
                id: t.id.clone(),
                name: if t.name.is_empty() {
                    UNNAMED.to_string()
                } else {
                    t.name.clone()
                },
            })
            .collect(),
        ..Changes::default()
    };
    for (i, p) in local.iter().enumerate() {
        if let Some(t) = target.iter().find(|t| t.id == p.id) {
            if !t.name.is_empty() && t.name != p.name {
                changes.rename.push((i, t.name.clone()));
            }
        }
    }
    changes
}

#[cfg(test)]
mod tests {
    use super::*;

    fn p(id: &str, name: &str) -> Profile {
        Profile {
            id: id.into(),
            name: name.into(),
        }
    }

    #[test]
    fn profiles_are_nodes_and_back() {
        let profiles = vec![p("a", "Personal"), p("b", "Work")];
        let nodes = to_nodes(&profiles);
        assert_eq!(nodes[1].kind, Kind::Profile);
        assert_eq!(nodes[1].parent, None);
        assert_eq!(nodes[1].fields["name"], json!("Work"));
        assert_eq!(from_nodes(&nodes), profiles);
    }

    #[test]
    fn nodes_of_other_kinds_or_without_a_name() {
        let mut nodes = to_nodes(&[p("a", "Personal"), p("b", "Work")]);
        nodes[0].kind = Kind::Space;
        nodes[1].fields.clear();
        assert_eq!(from_nodes(&nodes), vec![p("b", "")]);
    }

    fn none() -> BTreeSet<String> {
        BTreeSet::new()
    }

    #[test]
    fn a_profile_deleted_elsewhere_keeps_its_id_and_takes_no_other() {
        // "x" was deleted on another device; a live "Work" of the group's must not take it over.
        let synced = [p("w", "Work")];
        let had: BTreeSet<String> = ["x".to_string()].into();
        assert_eq!(adopted_ids(&[p("x", "Work")], &synced, &had), ["x"]);
        assert_eq!(adopted_ids(&[p("x", "Work")], &synced, &none()), ["w"]);
    }

    #[test]
    fn what_names_a_deleted_profile_is_frozen_and_dropped_once_all_confirmed() {
        use crate::sync::clock::Stamp;
        let st = |n| Stamp::new(n, 0, "a");
        let mut set = RecordSet::new();
        set.set("p", Kind::Profile, "name", json!("Work"), st(1));
        set.set("s", Kind::Space, PROFILE, json!("p"), st(1));
        set.set("b", Kind::Bookmark, PROFILE, json!("p"), st(1));
        set.set("t", Kind::Tab, SPACE, json!("s"), st(1));
        set.set("o", Kind::Bookmark, PROFILE, json!("q"), st(1));
        set.set("u", Kind::Tab, SPACE, json!("elsewhere"), st(1));
        let gone: BTreeSet<String> = ["p".to_string()].into();
        let of = |id: &str| {
            let r = set.get(id).unwrap();
            frozen(&set, &gone, id, |f| r.value(f).cloned())
        };
        assert!(of("p") && of("s") && of("b") && of("t"));
        assert!(!of("o") && !of("u"));
        assert!(!frozen(&set, &none(), "p", |_| None));

        let devices = ["a".to_string(), "b".to_string()];
        assert!(
            droppable(&set, &devices, |_| true).is_empty(),
            "the profile is live"
        );
        set.delete("p", Kind::Profile, st(2));
        assert_eq!(deleted(&set), ["p"]);
        set.set("p", Kind::Profile, "done:a", json!(true), st(3));
        assert!(confirmed(set.get("p").unwrap(), "a"));
        assert!(
            droppable(&set, &devices, |_| true).is_empty(),
            "b hasn't confirmed"
        );
        set.set("p", Kind::Profile, "done:b", json!(true), st(4));
        let drop = droppable(&set, &devices, |_| true);
        assert_eq!(drop, ["b", "p", "s", "t"].map(String::from).into());
        // Not before what this device deleted there is up.
        assert!(droppable(&set, &devices, |id| id != "p").is_empty());
        assert!(droppable(&set, &[], |_| true).is_empty());
    }

    #[test]
    fn a_profile_the_group_has_keeps_its_id() {
        let synced = [p("a", "Personal"), p("w", "Work")];
        assert_eq!(adopted_ids(&[p("a", "Renamed")], &synced, &none()), ["a"]);
    }

    #[test]
    fn a_new_profile_takes_the_id_of_the_groups_one_with_its_name() {
        let synced = [p("a", "Personal"), p("w", "Work")];
        let local = [p("x", "Work"), p("y", "Personal"), p("z", "Games")];
        assert_eq!(adopted_ids(&local, &synced, &none()), ["w", "a", "z"]);
    }

    #[test]
    fn a_name_is_taken_once_and_never_from_a_profile_here() {
        // Two profiles here named Work: the first takes the group's, the second stays itself.
        let synced = [p("w", "Work"), p("a", "Personal")];
        assert_eq!(
            adopted_ids(&[p("x", "Work"), p("y", "Work")], &synced, &none()),
            ["w", "y"]
        );
        // The group's Personal is a profile here already (renamed): no other takes its id.
        let local = [p("a", "Home"), p("y", "Personal")];
        assert_eq!(adopted_ids(&local, &synced, &none()), ["a", "y"]);
        // Of two of the group's profiles with one name, the first not taken.
        let synced = [p("w1", "Work"), p("w2", "Work")];
        let local = [p("w1", "Work"), p("x", "Work")];
        assert_eq!(adopted_ids(&local, &synced, &none()), ["w1", "w2"]);
    }

    #[test]
    fn nothing_to_meet() {
        assert_eq!(adopted_ids(&[p("x", "Personal")], &[], &none()), ["x"]);
        assert!(adopted_ids(&[], &[p("a", "Personal")], &none()).is_empty());
    }

    #[test]
    fn records_make_and_rename_profiles_and_leave_the_others() {
        let local = [p("a", "Personal"), p("b", "Work"), p("c", "Old")];
        let target = [p("n", "New"), p("b", "Job"), p("a", "Personal"), p("m", "")];
        assert_eq!(
            changes(&local, &target),
            Changes {
                create: vec![p("n", "New"), p("m", UNNAMED)],
                rename: vec![(1, "Job".into())],
            }
        );
    }

    #[test]
    fn a_record_without_a_name_renames_nothing() {
        let c = changes(&[p("a", "Personal")], &[p("a", "")]);
        assert_eq!(c, Changes::default());
        assert_eq!(changes(&[], &[]), Changes::default());
    }
}

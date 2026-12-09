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
//!   go up as new profiles.
//! - **Following the records** ([`changes`]): a profile the records have and the device doesn't
//!   is made, one renamed elsewhere is renamed, and one the records no longer have was deleted
//!   on another device. That holds only once the device's own profiles went up: a profile made
//!   here is in the records from then on.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use super::mirror::LocalNode;
use super::records::Kind;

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

/// The id each of the device's profiles (`local`) takes on meeting the group's (`synced`): its own
/// when the group has it, else that of the first of the group's profiles with its name that no
/// profile here has or took, else its own.
pub fn adopted_ids(local: &[Profile], synced: &[Profile]) -> Vec<String> {
    let synced_ids: BTreeSet<&str> = synced.iter().map(|p| p.id.as_str()).collect();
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
    /// The device's profiles (indexes into `local`) deleted on another device.
    pub gone: Vec<usize>,
}

/// What changes `local` (the device's profiles, each with its id) to match `target` (the
/// records' profiles). Only once `local` went up: a profile not in `target` was deleted
/// elsewhere.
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
        match target.iter().find(|t| t.id == p.id) {
            Some(t) if !t.name.is_empty() && t.name != p.name => {
                changes.rename.push((i, t.name.clone()))
            }
            Some(_) => {}
            None => changes.gone.push(i),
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

    #[test]
    fn a_profile_the_group_has_keeps_its_id() {
        let synced = [p("a", "Personal"), p("w", "Work")];
        assert_eq!(adopted_ids(&[p("a", "Renamed")], &synced), ["a"]);
    }

    #[test]
    fn a_new_profile_takes_the_id_of_the_groups_one_with_its_name() {
        let synced = [p("a", "Personal"), p("w", "Work")];
        let local = [p("x", "Work"), p("y", "Personal"), p("z", "Games")];
        assert_eq!(adopted_ids(&local, &synced), ["w", "a", "z"]);
    }

    #[test]
    fn a_name_is_taken_once_and_never_from_a_profile_here() {
        // Two profiles here named Work: the first takes the group's, the second stays itself.
        let synced = [p("w", "Work"), p("a", "Personal")];
        assert_eq!(
            adopted_ids(&[p("x", "Work"), p("y", "Work")], &synced),
            ["w", "y"]
        );
        // The group's Personal is a profile here already (renamed): no other takes its id.
        let local = [p("a", "Home"), p("y", "Personal")];
        assert_eq!(adopted_ids(&local, &synced), ["a", "y"]);
        // Of two of the group's profiles with one name, the first not taken.
        let synced = [p("w1", "Work"), p("w2", "Work")];
        let local = [p("w1", "Work"), p("x", "Work")];
        assert_eq!(adopted_ids(&local, &synced), ["w1", "w2"]);
    }

    #[test]
    fn nothing_to_meet() {
        assert_eq!(adopted_ids(&[p("x", "Personal")], &[]), ["x"]);
        assert!(adopted_ids(&[], &[p("a", "Personal")]).is_empty());
    }

    #[test]
    fn records_make_rename_and_delete_profiles() {
        let local = [p("a", "Personal"), p("b", "Work"), p("c", "Old")];
        let target = [p("n", "New"), p("b", "Job"), p("a", "Personal"), p("m", "")];
        assert_eq!(
            changes(&local, &target),
            Changes {
                create: vec![p("n", "New"), p("m", UNNAMED)],
                rename: vec![(1, "Job".into())],
                gone: vec![2],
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

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Spaces meeting the group's (docs/design.md §8.3, docs/ux.md §15). Every device starts with a
//! "Personal" space, and a device that joins a group may have made others with the same names as
//! the group's: once its profiles met the group's, each of its spaces the records have never had
//! takes the id of the group's space with its name in its profile, so the two are one space and
//! their pinned tabs merge, rather than two spaces with one name.
//!
//! A space the records have had (even one deleted since) keeps its id: it went up once, and
//! taking another's id would undo a rename or a delete made on another device.

use std::collections::BTreeSet;

use super::mirror;
use super::records::{Kind, RecordSet};

/// One of the device's spaces: its id, its name and its profile's sync id.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Space {
    pub id: String,
    pub name: String,
    pub profile: String,
}

/// The id each of the device's spaces (`local`, in order) takes on meeting the group's spaces in
/// `records`: that of the first of the group's live spaces, in their order, with its name and
/// profile that no space here has or took, if the records have never had it; else its own.
pub fn adopted_ids(local: &[Space], records: &RecordSet) -> Vec<String> {
    let synced = mirror::target(records, &[Kind::Space], None);
    let mut taken: BTreeSet<&str> = local.iter().map(|s| s.id.as_str()).collect();
    local
        .iter()
        .map(|s| {
            if records.get(&s.id).is_some() {
                return s.id.clone();
            }
            let same = synced.iter().find(|r| {
                !taken.contains(r.id.as_str())
                    && r.fields.get("name").and_then(|v| v.as_str()) == Some(s.name.as_str())
                    && r.fields.get("profile").and_then(|v| v.as_str()) == Some(s.profile.as_str())
            });
            match same {
                Some(r) => {
                    taken.insert(&r.id);
                    r.id.clone()
                }
                None => s.id.clone(),
            }
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use serde_json::json;

    use super::*;
    use crate::sync::clock::Stamp;
    use crate::sync::position;
    use crate::sync::tree::POSITION;

    fn s(id: &str, name: &str, profile: &str) -> Space {
        Space {
            id: id.into(),
            name: name.into(),
            profile: profile.into(),
        }
    }

    /// The group's spaces, in this order.
    fn group(spaces: &[Space]) -> RecordSet {
        let mut set = RecordSet::new();
        let mut key: Option<String> = None;
        for sp in spaces {
            key = Some(position::between(key.as_deref(), None));
            let at = Stamp::new(1, 0, "other");
            set.set(&sp.id, Kind::Space, "name", json!(sp.name), at.clone());
            set.set(
                &sp.id,
                Kind::Space,
                "profile",
                json!(sp.profile),
                at.clone(),
            );
            set.set(&sp.id, Kind::Space, "parent", json!(null), at.clone());
            set.set(&sp.id, Kind::Space, POSITION, json!(key), at);
        }
        set
    }

    #[test]
    fn a_new_space_takes_the_id_of_the_groups_one_with_its_name_and_profile() {
        let records = group(&[s("gp", "Personal", "p"), s("gw", "Work", "p")]);
        let local = [
            s("x", "Work", "p"),
            s("y", "Personal", "p"),
            s("z", "Games", "p"),
        ];
        assert_eq!(adopted_ids(&local, &records), ["gw", "gp", "z"]);
    }

    #[test]
    fn another_profiles_space_with_the_name_is_another_space() {
        let records = group(&[s("gp", "Personal", "p")]);
        assert_eq!(adopted_ids(&[s("x", "Personal", "q")], &records), ["x"]);
    }

    #[test]
    fn a_space_the_records_have_had_keeps_its_id() {
        let mut records = group(&[s("gp", "Work", "p"), s("old", "Work", "p")]);
        // Renamed here once, and since deleted on another device.
        records.delete("old", Kind::Space, Stamp::new(2, 0, "other"));
        let local = [s("a", "Work", "p"), s("old", "Work", "p")];
        assert_eq!(adopted_ids(&local, &records), ["gp", "old"]);
        // One the group has keeps its own, whatever its name now.
        assert_eq!(adopted_ids(&[s("gp", "Job", "p")], &records), ["gp"]);
    }

    #[test]
    fn a_groups_space_is_taken_once_and_never_from_a_space_here() {
        let records = group(&[s("w1", "Work", "p"), s("w2", "Work", "p")]);
        // In the group's order, each once.
        let local = [
            s("x", "Work", "p"),
            s("y", "Work", "p"),
            s("z", "Work", "p"),
        ];
        assert_eq!(adopted_ids(&local, &records), ["w1", "w2", "z"]);
        // w1 is a space here already: the new one takes w2.
        let local = [s("w1", "Job", "p"), s("x", "Work", "p")];
        assert_eq!(adopted_ids(&local, &records), ["w1", "w2"]);
    }

    #[test]
    fn deleted_spaces_and_other_kinds_are_not_met() {
        let mut records = group(&[s("gw", "Work", "p")]);
        records.delete("gw", Kind::Space, Stamp::new(2, 0, "other"));
        let at = Stamp::new(1, 0, "other");
        records.set("b", Kind::Bookmark, "name", json!("Work"), at.clone());
        records.set("b", Kind::Bookmark, "profile", json!("p"), at);
        assert_eq!(adopted_ids(&[s("x", "Work", "p")], &records), ["x"]);
    }

    #[test]
    fn nothing_to_meet() {
        assert_eq!(
            adopted_ids(&[s("x", "Personal", "p")], &RecordSet::new()),
            ["x"]
        );
        assert!(adopted_ids(&[], &group(&[s("gp", "Personal", "p")])).is_empty());
    }
}

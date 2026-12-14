// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A space's today tabs and today groups as records (docs/design.md §8.3, docs/ux.md §15), the
//! same on every device, as its pinned tabs are ([`super::pinned`]): each group a record whose
//! `space` field names its space, with its name and colour, and each today tab a record with its
//! link, its title, the name the user gave it and when it was last used, its group (if any) as
//! its `parent`, all in the space's order.
//!
//! - A group's id is the group's own, which each device keeps for it.
//! - A tab's id is its own too: a device gives each today tab one when it first saves it (and a
//!   fresh one to a copy of a tab), keeps it as long as the tab is open, and gives a tab that
//!   comes from another device the id of its record. Following a link changes the record's link,
//!   never which tab it is, so the tab stays open on every device.
//! - Closing a tab deletes its record, and a device whose record went closes the tab.
//! - When a tab was last used is rounded up to the hour ([`to_nodes`]), so using tabs doesn't
//!   rewrite their records all the time; each device keeps the later of its own and the
//!   record's, so auto-archive doesn't take a tab another device uses.
//! - What a tab shows now, whether it sleeps, which tab is active, split views and whether a group
//!   is collapsed stay on each device; a tab new to a device opens at its record's link, and the
//!   shells collapse a group new to a device (`chromium/lb/browser/sync/pinned_records.cc`).
//!
//! The shells pass the today tabs across in [`super::pinned::tabs_to_json`]'s format.

use std::collections::BTreeSet;

use super::mirror::LocalNode;
use super::pinned::{self, PinnedTab};
use super::records::Kind;

/// An hour, in milliseconds: how finely a record keeps when its tab was last used.
pub const USED_STEP_MS: i64 = 60 * 60 * 1000;

/// The today tabs of `tabs` that are synced: those with an id, each with when it was last used
/// rounded up to the hour. A tab without an id isn't synced until its device has given it one.
pub fn synced(tabs: &[PinnedTab]) -> Vec<PinnedTab> {
    tabs.iter()
        .filter(|t| !t.id.is_empty())
        .map(|t| PinnedTab {
            used: up_to_the_hour(t.used.max(0)),
            ..t.clone()
        })
        .collect()
}

/// `ms` rounded up to the hour: never earlier than the use, so another device never archives a
/// tab before its time.
fn up_to_the_hour(ms: i64) -> i64 {
    match ms % USED_STEP_MS {
        0 => ms,
        part => ms.saturating_add(USED_STEP_MS - part),
    }
}

/// The mirror's nodes for the synced today tabs of `space` (in order, [`synced`]): each group
/// before its tabs, each tab under its own id.
pub fn to_nodes(space: &str, tabs: &[PinnedTab]) -> Vec<LocalNode> {
    pinned::to_nodes_of(space, &synced(tabs), Kind::TodayGroup, Kind::TodayTab)
}

/// The today tabs the mirror's target for one space describes, in order. A tab without a link is
/// left out, and so is a group without tabs; a tab whose group is gone is in none.
pub fn from_nodes(nodes: &[LocalNode]) -> Vec<PinnedTab> {
    pinned::from_nodes_of(nodes, &Kind::TodayGroup, &Kind::TodayTab)
}

/// Which of a window's today tabs (their ids, in order) need a new id: one with none, and one
/// with an earlier tab's (a copy of a tab, which is another tab).
pub fn needs_new_ids(ids: &[String]) -> Vec<bool> {
    let mut seen = BTreeSet::new();
    ids.iter()
        .map(|id| id.is_empty() || !seen.insert(id.as_str()))
        .collect()
}

/// For each synced tab's id (`wanted`), the index of the device's tab with that id among `live`
/// (the ids of its today tabs), or `None` for a tab to add. Only the first live tab with
/// an id is that tab, and an empty id is no tab's. A live tab that no wanted one is closes.
pub fn matching(live: &[String], wanted: &[String]) -> Vec<Option<usize>> {
    let mut used = BTreeSet::new();
    wanted
        .iter()
        .map(|id| {
            let at = live.iter().position(|l| !id.is_empty() && l == id)?;
            used.insert(at).then_some(at)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::crypto::fake::FakeCrypto;
    use super::super::mirror::{self, Scope};
    use super::super::pinned::Group;
    use super::super::records::Kind as K;
    use super::super::records::RecordSet;
    use super::*;
    use serde_json::json;

    fn tab(link: &str, group: Option<&str>) -> PinnedTab {
        PinnedTab {
            id: format!("id {link}"),
            link: link.into(),
            title: format!("Title of {link}"),
            name: String::new(),
            group: group.map(|id| Group {
                id: id.into(),
                title: format!("Group {id}"),
                color: 2,
            }),
            used: 0,
        }
    }

    #[test]
    fn every_tab_with_an_id_is_synced_under_it_in_or_out_of_a_group() {
        let mut no_id = tab("https://new/", Some("g1"));
        no_id.id.clear();
        let tabs = [
            tab("https://a/", Some("g1")),
            tab("https://loose/", None),
            no_id,
            tab("https://b/", Some("g2")),
        ];
        let ids: Vec<String> = synced(&tabs).into_iter().map(|t| t.id).collect();
        assert_eq!(ids, ["id https://a/", "id https://loose/", "id https://b/"]);
        let nodes = to_nodes("s", &tabs);
        let tab_ids: Vec<&str> = nodes
            .iter()
            .filter(|n| n.kind == K::TodayTab)
            .map(|n| n.id.as_str())
            .collect();
        assert_eq!(
            tab_ids,
            ["id https://a/", "id https://loose/", "id https://b/"]
        );
        let loose = nodes.iter().find(|n| n.id == "id https://loose/").unwrap();
        assert_eq!(loose.parent, None);
        // Its id is the tab's, so following a link changes only the record's link.
        let mut moved = tabs.clone();
        moved[0].link = "https://a/next".into();
        let moved_nodes = to_nodes("s", &moved);
        assert_eq!(moved_nodes[1].id, nodes[1].id);
        assert_eq!(moved_nodes[1].fields["link"], json!("https://a/next"));
    }

    #[test]
    fn through_the_records_another_device_gets_the_same_groups() {
        let tabs = [
            tab("https://a/", Some("g1")),
            tab("https://b/", Some("g1")),
            tab("https://loose/", None),
            tab("https://c/", Some("g2")),
        ];
        let nodes = to_nodes("s1", &tabs);
        let tabs = synced(&tabs);
        assert_eq!(nodes.len(), 6, "two groups, four tabs");
        assert_eq!(nodes[0].kind, Kind::TodayGroup);
        assert_eq!(nodes[1].kind, Kind::TodayTab);
        assert_eq!(nodes[1].parent.as_deref(), Some("g1"));
        let kinds = [Kind::TodayGroup, Kind::TodayTab];
        let space = json!("s1");
        let scope = Some(Scope {
            field: pinned::SPACE,
            value: &space,
        });
        let mut set = RecordSet::new();
        for (i, edit) in mirror::local_edits(&nodes, &set, &kinds, scope)
            .into_iter()
            .enumerate()
        {
            let mirror::Edit::Set {
                id,
                kind,
                field,
                value,
            } = edit
            else {
                panic!("only sets for new tabs");
            };
            set.set(
                &id,
                kind,
                &field,
                value,
                super::super::clock::Stamp::new(1, i as u32, "mac"),
            );
        }
        let target = mirror::target(&set, &kinds, scope);
        assert_eq!(from_nodes(&target), tabs);
        // Pinned groups' records are another kind: none of them come.
        assert!(pinned::from_nodes(&target).is_empty());
    }

    #[test]
    fn a_tab_whose_group_is_gone_stays_in_none() {
        let nodes: Vec<LocalNode> = to_nodes("s", &[tab("https://a/", Some("g1"))])
            .into_iter()
            .filter(|n| n.kind == Kind::TodayTab)
            .collect();
        let tabs = from_nodes(&nodes);
        assert_eq!(tabs.len(), 1);
        assert_eq!(tabs[0].group, None);
    }

    #[test]
    fn when_a_tab_was_last_used_goes_up_to_the_hour() {
        let hour = USED_STEP_MS;
        let mut used = tab("https://a/", None);
        used.used = 5 * hour + 59 * 60 * 1000;
        let mut unknown = tab("https://b/", None);
        unknown.used = 0;
        let mut bad = tab("https://c/", None);
        bad.used = -7;
        let nodes = to_nodes("s", &[used, unknown, bad]);
        assert_eq!(nodes[0].fields["used"], json!(6 * hour));
        assert!(!nodes[1].fields.contains_key("used"), "unknown: none");
        assert!(!nodes[2].fields.contains_key("used"));
        // Using it again within the hour leaves its record as it was.
        let mut again = tab("https://a/", None);
        again.used = 5 * hour + 1;
        assert_eq!(to_nodes("s", &[again]), nodes[..1]);
        assert_eq!(from_nodes(&nodes)[0].used, 6 * hour);
        assert_eq!(from_nodes(&nodes)[1].used, 0);
        // On the hour, it stays.
        let mut exact = tab("https://a/", None);
        exact.used = 5 * hour;
        assert_eq!(to_nodes("s", &[exact])[0].fields["used"], json!(5 * hour));
    }

    #[test]
    fn another_device_never_archives_a_tab_before_its_time() {
        use crate::archive::{to_archive, AutoArchive, TodayTab};
        let day = 24 * USED_STEP_MS;
        // Used at 10:59; the record is all another device knows of it.
        let mut used = tab("https://a/", None);
        used.used = 100 * day + 10 * USED_STEP_MS + 59 * 60 * 1000;
        let there = from_nodes(&to_nodes("s", &[used.clone()]))[0].used;
        let seen = [TodayTab {
            group: String::new(),
            last_used_ms: there as u64,
            in_use: false,
        }];
        let just_before = (used.used + day - 60 * 1000) as u64;
        assert_eq!(to_archive(&seen, just_before, AutoArchive::Day), [false]);
    }

    #[test]
    fn synced_tabs_match_the_live_ones_by_id_whatever_they_show() {
        let ids = |v: &[&str]| -> Vec<String> { v.iter().map(|s| s.to_string()).collect() };
        let live = ids(&["t1", "t2", "t1", ""]);
        let wanted = ids(&["t2", "t1", "t1", "t3", ""]);
        // The second live t1 (a copy not saved yet) is no synced tab: it closes, as one more t1
        // is added; an empty id matches nothing.
        assert_eq!(
            matching(&live, &wanted),
            vec![Some(1), Some(0), None, None, None]
        );
        assert!(matching(&[], &ids(&["t1"])) == vec![None]);
    }

    #[test]
    fn a_tab_without_an_id_or_with_an_earlier_tabs_needs_a_new_one() {
        let ids: Vec<String> = ["a", "", "b", "a", "b", "c"].map(String::from).into();
        assert_eq!(needs_new_ids(&ids), [false, true, false, true, true, false]);
        assert!(needs_new_ids(&[]).is_empty());
    }

    #[test]
    fn a_pinned_tabs_records_are_not_a_today_tabs() {
        let c = FakeCrypto::default();
        let tabs = [tab("https://a/", Some("g1"))];
        assert_ne!(pinned::with_ids(&c, "s", &tabs)[0].id, synced(&tabs)[0].id);
    }
}

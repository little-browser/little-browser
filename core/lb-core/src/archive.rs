// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Auto-archive (docs/ux.md §6): today tabs not used for a while close and go to the archive,
//! which keeps them for 30 days and from which they come back. Every shell keeps its tabs' last
//! use and its archive, and asks these rules which tabs go, what is still kept and how the
//! Archived tabs list is laid out.
//!
//! - **What goes**: a today tab unused for longer than the setting ([`AutoArchive`]), unless it is
//!   in use now (shown in a window, in a split view with the shown tab, or playing audio). A
//!   group goes as a unit, once none of its tabs is used or in use: [`to_archive`].
//! - **The archive** is a list of [`ArchivedTab`]s, newest first. A tab archived with its group
//!   remembers the group, and the group's tabs come back together: [`rows`].
//! - **Kept 30 days** ([`KEEP_MS`], [`kept`]); sync drops its records at the same age.
//!
//! The shells pass the archive across as JSON ([`to_json`], [`from_json`]); sync keeps each
//! archived tab as one record by its id ([`to_items`], [`from_items`]).

use serde_json::{json, Value};

use crate::sync::keyed::Items;

pub const HOUR_MS: u64 = 3_600_000;
pub const DAY_MS: u64 = 24 * HOUR_MS;

/// How long the archive keeps a tab.
pub const KEEP_MS: u64 = 30 * DAY_MS;

/// How long an unused today tab stays before it goes to the archive, the same on every device of
/// a sync group. The values are the shells' (the pref's and Settings' order).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum AutoArchive {
    Day = 0,
    #[default]
    Week = 1,
    Month = 2,
    Never = 3,
}

impl AutoArchive {
    /// The choices, in the order Settings lists them.
    pub const ALL: [AutoArchive; 4] = [Self::Day, Self::Week, Self::Month, Self::Never];

    /// The choice with `value`; the default for a value this version doesn't know.
    pub fn from_value(value: i64) -> AutoArchive {
        Self::ALL
            .into_iter()
            .find(|c| *c as i64 == value)
            .unwrap_or_default()
    }

    /// How long a tab may stay unused, or `None` for never.
    pub fn max_idle_ms(self) -> Option<u64> {
        match self {
            Self::Day => Some(DAY_MS),
            Self::Week => Some(7 * DAY_MS),
            Self::Month => Some(30 * DAY_MS),
            Self::Never => None,
        }
    }
}

/// A today tab as auto-archive sees it.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TodayTab {
    /// Its group's id, empty for none.
    pub group: String,
    /// When it was last shown, in milliseconds since the Unix epoch; 0 if not known yet (the
    /// shell starts counting from when it first sees the tab).
    pub last_used_ms: u64,
    /// In use now: shown in a window, in a split view with the shown tab, or playing audio.
    pub in_use: bool,
}

/// Which of a space's today tabs go to the archive at `now_ms`. A tab goes once it is unused for
/// longer than `setting` allows and isn't in use; a tab in a group goes only with all of the
/// group's tabs, once each of them would. A tab whose last use isn't known stays.
pub fn to_archive(tabs: &[TodayTab], now_ms: u64, setting: AutoArchive) -> Vec<bool> {
    let Some(max_idle_ms) = setting.max_idle_ms() else {
        return vec![false; tabs.len()];
    };
    let unused = |t: &TodayTab| {
        !t.in_use && t.last_used_ms != 0 && now_ms.saturating_sub(t.last_used_ms) > max_idle_ms
    };
    whole_groups(tabs, unused)
}

/// Archive Now (phones' ⋯ menu): which of a space's today tabs go at once. Every tab not in use
/// goes, whenever it was last used; a tab in a group only with all of the group's tabs, so a
/// group holding the shown tab stays.
pub fn archive_now(tabs: &[TodayTab]) -> Vec<bool> {
    whole_groups(tabs, |t| !t.in_use)
}

/// For each tab, whether `goes` holds for it, or for a tab in a group, for each of the group's.
fn whole_groups(tabs: &[TodayTab], goes: impl Fn(&TodayTab) -> bool) -> Vec<bool> {
    tabs.iter()
        .map(|t| {
            if t.group.is_empty() {
                goes(t)
            } else {
                tabs.iter().filter(|o| o.group == t.group).all(&goes)
            }
        })
        .collect()
}

/// The group an archived tab was in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArchivedGroup {
    pub id: String,
    pub title: String,
    pub color: i64,
}

/// A tab in the archive.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ArchivedTab {
    /// The tab's sync id, or one the shell gave it on the way in: the archive's key for it.
    pub id: String,
    pub url: String,
    pub title: String,
    /// The name the user gave it, empty for none.
    pub name: String,
    /// The space it was in.
    pub space: String,
    pub group: Option<ArchivedGroup>,
    /// When it was archived, in milliseconds since the Unix epoch.
    pub archived_ms: u64,
}

impl ArchivedTab {
    fn to_value(&self) -> Value {
        let mut v = json!({
            "url": self.url,
            "title": self.title,
            "name": self.name,
            "space": self.space,
            "archived": self.archived_ms,
        });
        if let Some(g) = &self.group {
            v["group"] = json!({"id": g.id, "title": g.title, "color": g.color});
        }
        v
    }

    /// The tab `id` describes; `None` without a link or a space.
    fn from_value(id: &str, v: &Value) -> Option<ArchivedTab> {
        let text = |v: &Value, name: &str| {
            v.get(name)
                .and_then(Value::as_str)
                .unwrap_or("")
                .to_string()
        };
        let url = text(v, "url");
        let space = text(v, "space");
        if id.is_empty() || url.is_empty() || space.is_empty() {
            return None;
        }
        let group = v.get("group").filter(|g| g.is_object()).and_then(|g| {
            let id = text(g, "id");
            (!id.is_empty()).then(|| ArchivedGroup {
                id,
                title: text(g, "title"),
                color: g.get("color").and_then(Value::as_i64).unwrap_or(0),
            })
        });
        Some(ArchivedTab {
            id: id.to_string(),
            url,
            title: text(v, "title"),
            name: text(v, "name"),
            space,
            group,
            // Chromium's JSON writer writes a large number as a float.
            archived_ms: v
                .get("archived")
                .and_then(|a| a.as_u64().or_else(|| a.as_f64().map(|f| f.max(0.0) as u64)))
                .unwrap_or(0),
        })
    }
}

/// The archive in the order the list shows it: newest first; tabs archived together keep their
/// order.
pub fn sorted(mut archive: Vec<ArchivedTab>) -> Vec<ArchivedTab> {
    archive.sort_by_key(|t| std::cmp::Reverse(t.archived_ms));
    archive
}

/// Which archived tabs are still kept at `now_ms`: those archived within the last 30 days. One
/// archived in the future (another device's clock ahead) is kept.
pub fn kept(archive: &[ArchivedTab], now_ms: u64) -> Vec<bool> {
    archive
        .iter()
        .map(|t| t.archived_ms.saturating_add(KEEP_MS) >= now_ms)
        .collect()
}

/// A row of the Archived tabs list: a tab, or a group's tabs archived together.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Row {
    /// The indexes of its tabs in the archive given to [`rows`], in order.
    pub tabs: Vec<usize>,
    /// How many days before today (local time) it was archived: 0 today, 1 yesterday.
    pub days_ago: i64,
}

/// The rows of the Archived tabs list for `archive` ([`sorted`]), at `now_ms` in a time zone
/// `utc_offset_ms` from UTC. A group's tabs archived at the same time from the same space make
/// one row, wherever they are in the list.
pub fn rows(archive: &[ArchivedTab], now_ms: u64, utc_offset_ms: i64) -> Vec<Row> {
    let day = |ms: u64| (ms as i64 + utc_offset_ms).div_euclid(DAY_MS as i64);
    let today = day(now_ms);
    let mut rows: Vec<Row> = Vec::new();
    let mut row_of_group: Vec<(&str, &str, u64, usize)> = Vec::new();
    for (i, tab) in archive.iter().enumerate() {
        if let Some(g) = &tab.group {
            let key = (g.id.as_str(), tab.space.as_str(), tab.archived_ms);
            if let Some(&(_, _, _, row)) = row_of_group
                .iter()
                .find(|(id, space, at, _)| (*id, *space, *at) == key)
            {
                rows[row].tabs.push(i);
                continue;
            }
            row_of_group.push((key.0, key.1, key.2, rows.len()));
        }
        rows.push(Row {
            tabs: vec![i],
            days_ago: (today - day(tab.archived_ms)).max(0),
        });
    }
    rows
}

/// The archive as the shells pass it: a JSON list of tabs with their ids.
pub fn to_json(archive: &[ArchivedTab]) -> String {
    Value::Array(
        archive
            .iter()
            .map(|t| {
                let mut v = t.to_value();
                v["id"] = json!(t.id);
                v
            })
            .collect(),
    )
    .to_string()
}

/// The archive in `text` ([`to_json`]); entries without an id, a link or a space are left out,
/// and so is anything that isn't a list.
pub fn from_json(text: &str) -> Vec<ArchivedTab> {
    let Ok(Value::Array(list)) = serde_json::from_str::<Value>(text) else {
        return Vec::new();
    };
    list.iter()
        .filter_map(|v| ArchivedTab::from_value(v.get("id")?.as_str()?, v))
        .collect()
}

/// The archive as sync's items ([`crate::sync::keyed`]), one per tab, by its id. Each carries
/// its place among the tabs archived at the same time (`order`), so they come back in their
/// order on other devices; archiving more tabs later changes no earlier tab's item.
pub fn to_items(archive: &[ArchivedTab]) -> Items {
    let mut seen: std::collections::BTreeMap<u64, u64> = std::collections::BTreeMap::new();
    archive
        .iter()
        .map(|t| {
            let order = seen.entry(t.archived_ms).or_default();
            let mut v = t.to_value();
            v["order"] = json!(*order);
            *order += 1;
            (t.id.clone(), v)
        })
        .collect()
}

/// The archive sync's items describe ([`to_items`]), newest first, tabs archived together in
/// their order (an item without one, from an older version, after those with one).
pub fn from_items(items: &Items) -> Vec<ArchivedTab> {
    let mut tabs: Vec<(u64, ArchivedTab)> = items
        .iter()
        .filter_map(|(id, v)| {
            let order = v
                .get("order")
                .and_then(|o| o.as_u64().or_else(|| o.as_f64().map(|f| f.max(0.0) as u64)))
                .unwrap_or(u64::MAX);
            Some((order, ArchivedTab::from_value(id, v)?))
        })
        .collect();
    tabs.sort_by_key(|(order, t)| (std::cmp::Reverse(t.archived_ms), *order));
    tabs.into_iter().map(|(_, t)| t).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tab(group: &str, last_used_ms: u64) -> TodayTab {
        TodayTab {
            group: group.into(),
            last_used_ms,
            in_use: false,
        }
    }

    // Midday.
    const NOW: u64 = 100 * DAY_MS + 12 * HOUR_MS;

    #[test]
    fn the_week_is_the_default_and_unknown_values_fall_back_to_it() {
        assert_eq!(AutoArchive::default(), AutoArchive::Week);
        assert_eq!(AutoArchive::from_value(0), AutoArchive::Day);
        assert_eq!(AutoArchive::from_value(2), AutoArchive::Month);
        assert_eq!(AutoArchive::from_value(3), AutoArchive::Never);
        assert_eq!(AutoArchive::from_value(9), AutoArchive::Week);
        assert_eq!(AutoArchive::from_value(-1), AutoArchive::Week);
        assert_eq!(AutoArchive::Day.max_idle_ms(), Some(DAY_MS));
        assert_eq!(AutoArchive::Month.max_idle_ms(), Some(30 * DAY_MS));
    }

    #[test]
    fn archive_now_takes_every_tab_not_in_use_and_groups_whole() {
        let mut shown = tab("", NOW);
        shown.in_use = true;
        let mut shown_in_group = tab("g", NOW);
        shown_in_group.in_use = true;
        let tabs = [
            tab("", NOW),
            shown,
            tab("", 0),
            tab("g", NOW - DAY_MS),
            shown_in_group,
            tab("h", NOW),
            tab("h", 0),
        ];
        assert_eq!(
            archive_now(&tabs),
            vec![true, false, true, false, false, true, true]
        );
        assert!(archive_now(&[]).is_empty());
    }

    #[test]
    fn a_tab_goes_once_unused_for_longer_than_the_setting() {
        let tabs = [
            tab("", NOW - 8 * DAY_MS),
            tab("", NOW - 7 * DAY_MS),
            tab("", NOW - DAY_MS),
            tab("", NOW),
        ];
        assert_eq!(
            to_archive(&tabs, NOW, AutoArchive::Week),
            [true, false, false, false]
        );
        assert_eq!(
            to_archive(&tabs, NOW, AutoArchive::Day),
            [true, true, false, false]
        );
        assert_eq!(to_archive(&tabs, NOW, AutoArchive::Month), [false; 4]);
        assert_eq!(to_archive(&tabs, NOW, AutoArchive::Never), [false; 4]);
    }

    #[test]
    fn a_tab_in_use_or_never_seen_stays() {
        let mut shown = tab("", 1);
        shown.in_use = true;
        let unknown = tab("", 0);
        assert_eq!(
            to_archive(&[shown, unknown], NOW, AutoArchive::Day),
            [false, false]
        );
    }

    #[test]
    fn a_tab_last_used_in_the_future_stays() {
        assert_eq!(
            to_archive(&[tab("", NOW + DAY_MS)], NOW, AutoArchive::Day),
            [false]
        );
    }

    #[test]
    fn a_group_goes_whole_once_none_of_its_tabs_is_used() {
        let old = NOW - 10 * DAY_MS;
        let tabs = [
            tab("g", old),
            tab("g", NOW - DAY_MS),
            tab("h", old),
            tab("", old),
            tab("h", old),
        ];
        assert_eq!(
            to_archive(&tabs, NOW, AutoArchive::Week),
            [false, false, true, true, true]
        );
        let mut in_use = tabs.clone();
        in_use[2].in_use = true;
        assert_eq!(
            to_archive(&in_use, NOW, AutoArchive::Week),
            [false, false, false, true, false]
        );
    }

    fn archived(id: &str, group: Option<&str>, archived_ms: u64) -> ArchivedTab {
        ArchivedTab {
            id: id.into(),
            url: format!("https://{id}.example/"),
            title: id.to_uppercase(),
            name: String::new(),
            space: "s".into(),
            group: group.map(|g| ArchivedGroup {
                id: g.into(),
                title: format!("Group {g}"),
                color: 2,
            }),
            archived_ms,
        }
    }

    #[test]
    fn the_archive_keeps_thirty_days() {
        let archive = [
            archived("a", None, NOW - 31 * DAY_MS),
            archived("b", None, NOW - 30 * DAY_MS),
            archived("c", None, NOW),
            archived("d", None, NOW + DAY_MS),
        ];
        assert_eq!(kept(&archive, NOW), [false, true, true, true]);
    }

    #[test]
    fn the_list_is_newest_first_with_a_groups_tabs_in_one_row() {
        let archive = sorted(vec![
            archived("old", None, NOW - 3 * DAY_MS),
            archived("g1", Some("g"), NOW - HOUR_MS),
            archived("new", None, NOW),
            archived("g2", Some("g"), NOW - HOUR_MS),
            // The same group archived again later is another row.
            archived("g3", Some("g"), NOW - 2 * DAY_MS),
        ]);
        let ids: Vec<&str> = archive.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["new", "g1", "g2", "g3", "old"]);
        let rows = rows(&archive, NOW, 0);
        assert_eq!(
            rows,
            [
                Row {
                    tabs: vec![0],
                    days_ago: 0
                },
                Row {
                    tabs: vec![1, 2],
                    days_ago: 0
                },
                Row {
                    tabs: vec![3],
                    days_ago: 2
                },
                Row {
                    tabs: vec![4],
                    days_ago: 3
                },
            ]
        );
    }

    #[test]
    fn a_groups_tabs_from_two_spaces_are_two_rows() {
        let a = archived("a", Some("g"), NOW);
        let mut b = archived("b", Some("g"), NOW);
        b.space = "t".into();
        assert_eq!(rows(&[a, b], NOW, 0).len(), 2);
    }

    #[test]
    fn days_count_in_local_time() {
        let midnight = 100 * DAY_MS;
        // 23:00 UTC yesterday is today in a zone two hours ahead.
        let archive = [archived("a", None, midnight - HOUR_MS)];
        assert_eq!(rows(&archive, midnight + HOUR_MS, 0)[0].days_ago, 1);
        let ahead = 2 * HOUR_MS as i64;
        assert_eq!(rows(&archive, midnight + HOUR_MS, ahead)[0].days_ago, 0);
        // A tab archived in the future counts as today.
        let future = [archived("f", None, NOW + DAY_MS)];
        assert_eq!(rows(&future, NOW, 0)[0].days_ago, 0);
    }

    #[test]
    fn the_archive_round_trips_through_json_and_sync_items() {
        let mut named = archived("n", None, NOW);
        named.name = "Mine".into();
        let archive = vec![archived("g", Some("g1"), NOW - 1), named];
        assert_eq!(from_json(&to_json(&archive)), archive);
        let back = from_items(&to_items(&archive));
        assert_eq!(back, sorted(archive.clone()));
    }

    #[test]
    fn tabs_archived_together_keep_their_order_through_sync() {
        // A group archived at once, its tabs in an order their ids don't sort in.
        let archive = vec![
            archived("c", Some("g1"), NOW),
            archived("a", Some("g1"), NOW),
            archived("b", Some("g1"), NOW),
            archived("z", None, NOW - 1),
            archived("y", None, NOW - 1),
        ];
        let back = from_items(&to_items(&archive));
        let ids: Vec<&str> = back.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["c", "a", "b", "z", "y"]);
        // Archiving more keeps the earlier tabs' items as they were.
        let mut more = vec![archived("new", None, NOW + 1)];
        more.extend(archive.clone());
        let (before, after) = (to_items(&archive), to_items(&more));
        assert!(before.iter().all(|(id, v)| after.get(id) == Some(v)));
        // An order written as a float (Chromium's JSON), and none (an older version's item).
        let mut items = to_items(&archive[..2]);
        items.get_mut("c").unwrap()["order"] = json!(1.0);
        items
            .get_mut("a")
            .unwrap()
            .as_object_mut()
            .unwrap()
            .remove("order");
        let ids: Vec<String> = from_items(&items).into_iter().map(|t| t.id).collect();
        assert_eq!(ids, ["c", "a"]);
    }

    #[test]
    fn broken_entries_are_left_out() {
        assert!(from_json("{}").is_empty());
        assert!(from_json("not json").is_empty());
        let text = r#"[{"id":"a","url":"https://a/","space":"s"},
                       {"id":"","url":"https://b/","space":"s"},
                       {"url":"https://c/","space":"s"},
                       {"id":"d","space":"s"},
                       {"id":"e","url":"https://e/"},
                       {"id":"f","url":"https://f/","space":"s","group":{"title":"x"}}]"#;
        let archive = from_json(text);
        let ids: Vec<&str> = archive.iter().map(|t| t.id.as_str()).collect();
        assert_eq!(ids, ["a", "f"]);
        assert_eq!(archive[0].archived_ms, 0);
        let float = from_json(r#"[{"id":"a","url":"https://a/","space":"s","archived":1.8e12}]"#);
        assert_eq!(float[0].archived_ms, 1_800_000_000_000);
        assert_eq!(archive[1].group, None);
    }
}

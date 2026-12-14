// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A space's pinned tabs and pinned groups as records (docs/design.md §8.3, docs/ux.md §15), the
//! same on every device: each one a record whose `space` field names its space, a pinned tab in a
//! group with the group as its `parent`, all in their order ([`super::mirror`] keeps it in
//! `position` keys).
//!
//! - A pinned tab's record has its link, its title at the link and the name the user gave it.
//!   What it shows now, whether it sleeps and which tab is active stay on each device.
//! - A pinned group's record has its name and colour; whether it is collapsed stays on each
//!   device, and one new to a device comes collapsed there. Its id is the group's own.
//! - A pinned tab's id comes from its space, its link and which tab with that link it is in the
//!   space (the first, the second…), so a device needs to keep no id of its own: two devices that
//!   pin the same link in a space have one tab, and a tab given another link is another tab.
//!
//! The shells pass the tabs across as JSON ([`tabs_to_json`]), as the mirror's nodes are.

use std::collections::BTreeMap;

use serde_json::{json, Value};

use super::crypto::Crypto;
use super::mirror::LocalNode;
use super::records::Kind;

/// The field naming a pinned tab's or pinned group's space.
pub const SPACE: &str = "space";

/// The field holding when a tab was last used ([`PinnedTab::used`]).
const USED: &str = "used";

/// A pinned group, as its tabs carry it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Group {
    pub id: String,
    pub title: String,
    pub color: i64,
}

/// A pinned tab of a space, in order: the tabs of one group are neighbours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PinnedTab {
    /// Its record id ([`with_ids`]); empty until it has one.
    pub id: String,
    pub link: String,
    pub title: String,
    /// The user's name for it; empty for the page's own title.
    pub name: String,
    pub group: Option<Group>,
    /// When it was last used on any device, in milliseconds since the epoch; 0 when unknown.
    /// Only today tabs carry it ([`super::today`]), for auto-archive.
    pub used: i64,
}

/// `tabs` of `space` with their record ids.
pub fn with_ids(crypto: &dyn Crypto, space: &str, tabs: &[PinnedTab]) -> Vec<PinnedTab> {
    let mut seen: BTreeMap<&str, u32> = BTreeMap::new();
    tabs.iter()
        .map(|tab| {
            let nth = seen.entry(tab.link.as_str()).or_default();
            *nth += 1;
            let hash = crypto.sha256(format!("{space}\n{}\n{nth}", tab.link).as_bytes());
            let hex: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
            PinnedTab {
                id: format!("pin-{hex}"),
                ..tab.clone()
            }
        })
        .collect()
}

/// Which of a device's pinned tabs (`live`, their links in order) each of the synced ones
/// (`wanted`) is: the index of the live tab with the same link that comes as often before it
/// (the first with a link is the first, the second the second, as their ids say), or `None` for a
/// tab to add. A live tab that no wanted one is closes.
pub fn matching(live: &[String], wanted: &[String]) -> Vec<Option<usize>> {
    let mut at: BTreeMap<&str, Vec<usize>> = BTreeMap::new();
    for (i, link) in live.iter().enumerate() {
        at.entry(link.as_str()).or_default().push(i);
    }
    let mut seen: BTreeMap<&str, usize> = BTreeMap::new();
    wanted
        .iter()
        .map(|link| {
            let nth = seen.entry(link.as_str()).or_default();
            *nth += 1;
            at.get(link.as_str()).and_then(|v| v.get(*nth - 1)).copied()
        })
        .collect()
}

/// The mirror's nodes for the pinned tabs of `space` (in order, with ids from [`with_ids`]): each
/// group before its tabs.
pub fn to_nodes(space: &str, tabs: &[PinnedTab]) -> Vec<LocalNode> {
    to_nodes_of(space, tabs, Kind::PinnedGroup, Kind::PinnedTab)
}

/// [`to_nodes`] with groups and tabs of these kinds (today groups use it too).
pub(super) fn to_nodes_of(
    space: &str,
    tabs: &[PinnedTab],
    group_kind: Kind,
    tab_kind: Kind,
) -> Vec<LocalNode> {
    let mut nodes = Vec::new();
    let mut groups_seen: Vec<&str> = Vec::new();
    for tab in tabs {
        if let Some(group) = &tab.group {
            if !groups_seen.contains(&group.id.as_str()) {
                groups_seen.push(&group.id);
                nodes.push(LocalNode {
                    id: group.id.clone(),
                    kind: group_kind.clone(),
                    parent: None,
                    fields: [
                        (SPACE.to_string(), json!(space)),
                        ("title".to_string(), json!(group.title)),
                        ("color".to_string(), json!(group.color)),
                    ]
                    .into(),
                });
            }
        }
        let mut fields: BTreeMap<String, Value> = [
            (SPACE.to_string(), json!(space)),
            ("link".to_string(), json!(tab.link)),
            ("title".to_string(), json!(tab.title)),
            // Always, empty for none, so clearing a name reaches the records.
            ("name".to_string(), json!(tab.name)),
        ]
        .into();
        if tab.used > 0 {
            fields.insert(USED.to_string(), json!(tab.used));
        }
        nodes.push(LocalNode {
            id: tab.id.clone(),
            kind: tab_kind.clone(),
            parent: tab.group.as_ref().map(|g| g.id.clone()),
            fields,
        });
    }
    nodes
}

/// The pinned tabs the mirror's target for one space describes, in order. A tab without a link
/// is left out, and so is a group without tabs.
pub fn from_nodes(nodes: &[LocalNode]) -> Vec<PinnedTab> {
    from_nodes_of(nodes, &Kind::PinnedGroup, &Kind::PinnedTab)
}

/// [`from_nodes`] for groups and tabs of these kinds.
pub(super) fn from_nodes_of(
    nodes: &[LocalNode],
    group_kind: &Kind,
    tab_kind: &Kind,
) -> Vec<PinnedTab> {
    let text = |node: &LocalNode, field: &str| {
        node.fields
            .get(field)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    let groups: BTreeMap<&str, Group> = nodes
        .iter()
        .filter(|n| &n.kind == group_kind)
        .map(|n| {
            let group = Group {
                id: n.id.clone(),
                title: text(n, "title"),
                color: n.fields.get("color").and_then(Value::as_i64).unwrap_or(0),
            };
            (n.id.as_str(), group)
        })
        .collect();
    nodes
        .iter()
        .filter(|n| &n.kind == tab_kind && !text(n, "link").is_empty())
        .map(|n| PinnedTab {
            id: n.id.clone(),
            link: text(n, "link"),
            title: text(n, "title"),
            name: text(n, "name"),
            group: n.parent.as_deref().and_then(|p| groups.get(p)).cloned(),
            used: n.fields.get(USED).and_then(Value::as_i64).unwrap_or(0),
        })
        .collect()
}

/// Tabs as the shells pass them across: a JSON array of `{"id", "link", "title", "name",
/// "group": null | {"id", "title", "color"}, "used"}`.
pub fn tabs_to_json(tabs: &[PinnedTab]) -> String {
    let tabs: Vec<Value> = tabs
        .iter()
        .map(|t| {
            json!({"id": t.id, "link": t.link, "title": t.title, "name": t.name,
                   "group": t.group.as_ref().map(|g| json!({"id": g.id, "title": g.title,
                                                              "color": g.color})),
                   "used": t.used})
        })
        .collect();
    Value::Array(tabs).to_string()
}

/// Reads [`tabs_to_json`]'s format; `None` for anything else. Missing texts are empty, and a
/// missing `used` is 0.
pub fn tabs_from_json(text: &str) -> Option<Vec<PinnedTab>> {
    let value: Value = serde_json::from_str(text).ok()?;
    let str_of = |v: &Value, field: &str| v[field].as_str().unwrap_or_default().to_string();
    value
        .as_array()?
        .iter()
        .map(|t| {
            let group = match &t["group"] {
                Value::Null => None,
                g => Some(Group {
                    id: g["id"].as_str()?.to_string(),
                    title: str_of(g, "title"),
                    color: g["color"].as_i64().unwrap_or(0),
                }),
            };
            Some(PinnedTab {
                id: str_of(t, "id"),
                link: t["link"].as_str()?.to_string(),
                title: str_of(t, "title"),
                name: str_of(t, "name"),
                group,
                // Chromium's JSON writes it as a double.
                used: t["used"]
                    .as_i64()
                    .or_else(|| t["used"].as_f64().map(|ms| ms as i64))
                    .unwrap_or(0),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::super::crypto::fake::FakeCrypto;
    use super::super::mirror::{self, Scope};
    use super::super::records::RecordSet;
    use super::*;

    fn tab(link: &str, group: Option<&str>) -> PinnedTab {
        PinnedTab {
            id: String::new(),
            link: link.into(),
            title: format!("Title of {link}"),
            name: String::new(),
            group: group.map(|id| Group {
                id: id.into(),
                title: "Work".into(),
                color: 3,
            }),
            used: 0,
        }
    }

    #[test]
    fn ids_come_from_the_space_the_link_and_which_tab_with_it_it_is() {
        let c = FakeCrypto::default();
        let tabs = [
            tab("https://a/", None),
            tab("https://b/", None),
            tab("https://a/", None),
        ];
        let ids: Vec<String> = with_ids(&c, "s1", &tabs)
            .into_iter()
            .map(|t| t.id)
            .collect();
        assert!(ids
            .iter()
            .all(|id| id.starts_with("pin-") && id.len() == 36));
        assert_ne!(ids[0], ids[2], "the second tab with a link is another tab");
        // The same on every device, whatever else the tab has.
        let mut renamed = tabs.clone();
        renamed[0].name = "Mail".into();
        renamed[0].group = Some(Group {
            id: "g".into(),
            title: String::new(),
            color: 0,
        });
        assert_eq!(with_ids(&c, "s1", &renamed)[0].id, ids[0]);
        // Another space, or another link, is another tab.
        assert_ne!(with_ids(&c, "s2", &tabs)[0].id, ids[0]);
        let mut moved = tabs.clone();
        moved[0].link = "https://c/".into();
        assert_ne!(with_ids(&c, "s1", &moved)[0].id, ids[0]);
        // Removing the first of two with a link makes the second the first.
        assert_eq!(with_ids(&c, "s1", &tabs[1..])[1].id, ids[0]);
    }

    #[test]
    fn tabs_become_nodes_with_each_group_before_its_tabs_and_come_back() {
        let c = FakeCrypto::default();
        let mut tabs = with_ids(
            &c,
            "s1",
            &[
                tab("https://a/", None),
                tab("https://b/", Some("g1")),
                tab("https://c/", Some("g1")),
                tab("https://d/", None),
            ],
        );
        tabs[3].name = "Docs".into();
        let nodes = to_nodes("s1", &tabs);
        let shape: Vec<(&str, &str, Option<&str>)> = nodes
            .iter()
            .map(|n| (n.id.as_str(), n.kind.name(), n.parent.as_deref()))
            .collect();
        assert_eq!(
            shape,
            [
                (tabs[0].id.as_str(), "pinned_tab", None),
                ("g1", "pinned_group", None),
                (tabs[1].id.as_str(), "pinned_tab", Some("g1")),
                (tabs[2].id.as_str(), "pinned_tab", Some("g1")),
                (tabs[3].id.as_str(), "pinned_tab", None),
            ]
        );
        assert_eq!(nodes[1].fields["title"], json!("Work"));
        assert_eq!(nodes[1].fields["color"], json!(3));
        assert_eq!(nodes[4].fields["name"], json!("Docs"));
        assert_eq!(
            nodes[0].fields["name"],
            json!(""),
            "no name: the page's title"
        );
        assert!(nodes.iter().all(|n| n.fields[SPACE] == json!("s1")));
        assert_eq!(from_nodes(&nodes), tabs);
    }

    #[test]
    fn clearing_a_tabs_name_reaches_the_records() {
        let c = FakeCrypto::default();
        let mut tabs = with_ids(&c, "s1", &[tab("https://a/", None)]);
        tabs[0].name = "Mail".into();
        let kinds = [Kind::PinnedTab, Kind::PinnedGroup];
        let mut set = RecordSet::new();
        let write = |set: &mut RecordSet, tabs: &[PinnedTab], millis: u64| {
            for edit in mirror::local_edits(&to_nodes("s1", tabs), set, &kinds, None) {
                if let mirror::Edit::Set {
                    id,
                    kind,
                    field,
                    value,
                } = edit
                {
                    let stamp = super::super::clock::Stamp::new(millis, 0, "mac");
                    set.set(&id, kind, &field, value, stamp);
                }
            }
        };
        write(&mut set, &tabs, 1);
        tabs[0].name.clear();
        write(&mut set, &tabs, 2);
        assert_eq!(from_nodes(&mirror::target(&set, &kinds, None)), tabs);
    }

    #[test]
    fn through_the_records_another_device_gets_the_same_tabs() {
        let c = FakeCrypto::default();
        let tabs = with_ids(
            &c,
            "s1",
            &[tab("https://a/", Some("g1")), tab("https://b/", None)],
        );
        let kinds = [Kind::PinnedTab, Kind::PinnedGroup];
        let space = json!("s1");
        let scope = Some(Scope {
            field: SPACE,
            value: &space,
        });
        let mut set = RecordSet::new();
        for (i, edit) in mirror::local_edits(&to_nodes("s1", &tabs), &set, &kinds, scope)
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
            let stamp = super::super::clock::Stamp::new(1, i as u32, "mac");
            set.set(&id, kind, &field, value, stamp);
        }
        let target = mirror::target(&set, &kinds, scope);
        assert_eq!(from_nodes(&target), tabs);
        // Another space's records stay out.
        let other = json!("s2");
        let out = mirror::target(
            &set,
            &kinds,
            Some(Scope {
                field: SPACE,
                value: &other,
            }),
        );
        assert!(out.is_empty());
    }

    #[test]
    fn a_tab_without_a_link_and_a_group_without_tabs_are_left_out() {
        let node = |id: &str, kind: Kind, parent: Option<&str>, fields: Value| LocalNode {
            id: id.into(),
            kind,
            parent: parent.map(str::to_string),
            fields: serde_json::from_value(fields).unwrap(),
        };
        let nodes = [
            node(
                "g-empty",
                Kind::PinnedGroup,
                None,
                json!({"title": "Empty"}),
            ),
            node("t1", Kind::PinnedTab, None, json!({"title": "No link"})),
            node(
                "t2",
                Kind::PinnedTab,
                Some("gone"),
                json!({"link": "https://x/"}),
            ),
        ];
        let tabs = from_nodes(&nodes);
        assert_eq!(tabs.len(), 1);
        assert_eq!((tabs[0].id.as_str(), tabs[0].group.as_ref()), ("t2", None));
        assert_eq!(tabs[0].title, "");
    }

    #[test]
    fn synced_tabs_match_the_live_ones_by_link_and_which_with_it_they_are() {
        let links = |v: &[&str]| v.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        let live = links(&["https://a/", "https://b/", "https://a/", "https://c/"]);
        let wanted = links(&[
            "https://b/",
            "https://a/",
            "https://d/",
            "https://a/",
            "https://a/",
        ]);
        assert_eq!(
            matching(&live, &wanted),
            [Some(1), Some(0), None, Some(2), None]
        );
        assert_eq!(matching(&[], &wanted[..1]), [None]);
        assert!(matching(&live, &[]).is_empty());
    }

    #[test]
    fn tabs_cross_as_json_and_anything_else_is_refused() {
        let c = FakeCrypto::default();
        let mut tabs = with_ids(
            &c,
            "s",
            &[tab("https://a/", Some("g")), tab("https://b/", None)],
        );
        tabs[1].name = "B".into();
        tabs[1].used = 1_700_000_000_000;
        assert_eq!(tabs_from_json(&tabs_to_json(&tabs)), Some(tabs));
        assert_eq!(
            tabs_from_json(r#"[{"link": "https://a/", "used": 1.8e7}]"#).unwrap()[0].used,
            18_000_000
        );
        assert_eq!(
            tabs_from_json(r#"[{"link": "https://a/"}]"#).unwrap()[0],
            PinnedTab {
                id: String::new(),
                link: "https://a/".into(),
                title: String::new(),
                name: String::new(),
                group: None,
                used: 0,
            }
        );
        for bad in [
            "",
            "{}",
            r#"[{"title": "x"}]"#,
            r#"[{"link": "x", "group": {"title": 1}}]"#,
        ] {
            assert_eq!(tabs_from_json(bad), None, "{bad}");
        }
    }
}

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A space's tabs and tab groups as one kind of record each (docs/design.md §8.3, Tabs): a `tab`
//! or `tab_group` record whose `space` field names its space and whose `pinned` field says
//! whether it is pinned, so pinning or unpinning a tab changes its one record. The shells mirror a
//! space's pinned tabs and its today tabs apart, each within its own scope ([`scope_field`]); a
//! tab moving from one to the other goes up whole as it joins its new scope.
//!
//! - **Ids.** A tab's id is random and saved with the tab. One without an id, or with an earlier
//!   tab's (a copy), and every tab when its device meets the group, first takes over a record of
//!   its space with its link that no tab there has ([`ids`]); only a tab no record is left for gets
//!   a new id. So a tab that lost its id doesn't come back twice.
//! - **Rollout.** Until every device of the group says it knows tab records, the group keeps its
//!   tabs in the older kinds ([`super::pinned`], [`super::today`]); then each device turns every
//!   one of them into a tab record under the same id (`Engine::convert_tabs`), whole, with
//!   `pinned` set. Tab records come after the older kinds, so the two merge into a tab record.
//!   A device of an older version let in after that keeps its own tabs, in the older kinds,
//!   until it is updated.
//!
//! The shells pass tabs across in [`super::pinned::tabs_to_json`]'s format.

use std::collections::{BTreeMap, BTreeSet};

use serde_json::{json, Value};

use super::crypto::Crypto;
use super::engine::{Engine, Report};
use super::ids;
use super::mirror::{LocalNode, Scope};
use super::pinned::{self, PinnedTab};
use super::records::{Kind, RecordSet};
use super::today;

/// The field saying whether a tab or tab group is pinned.
pub const PINNED: &str = "pinned";

/// The scope fields of a space's pinned or today tabs: its space and whether they are pinned
/// (a mirror's scope over two fields, `mirror::Scope`).
pub const SCOPE_FIELDS: &str = "space,pinned";

/// The scope value of `space`'s pinned (or today) tabs, as JSON.
pub fn scope_value(space: &str, pinned: bool) -> Value {
    json!([space, pinned])
}

/// The older kinds a space's tabs had before tab records, and what each becomes.
pub const OLD_KINDS: [(Kind, Kind, bool); 4] = [
    (Kind::PinnedTab, Kind::Tab, true),
    (Kind::PinnedGroup, Kind::TabGroup, true),
    (Kind::TodayTab, Kind::Tab, false),
    (Kind::TodayGroup, Kind::TabGroup, false),
];

/// The mirror's nodes for `space`'s pinned (or today) tabs, in order, each under its id: each
/// group before its tabs, every one with `pinned` set. A tab without an id isn't synced yet. When
/// it was last used is rounded up to the hour (`today::synced`).
pub fn to_nodes(space: &str, tabs: &[PinnedTab], pinned: bool) -> Vec<LocalNode> {
    let mut nodes = pinned::to_nodes_of(space, &today::synced(tabs), Kind::TabGroup, Kind::Tab);
    for node in &mut nodes {
        node.fields.insert(PINNED.to_string(), json!(pinned));
    }
    nodes
}

/// The tabs the mirror's target for one space's pinned (or today) tabs describes, in order.
pub fn from_nodes(nodes: &[LocalNode]) -> Vec<PinnedTab> {
    pinned::from_nodes_of(nodes, &Kind::TabGroup, &Kind::Tab)
}

/// What else this device has when the tabs of one part of a space get their ids ([`ids`]).
#[derive(Debug, Clone, Default)]
pub struct Beside<'a> {
    /// The ids of the device's other tabs: the space's of the other part, and other spaces'.
    pub others: BTreeSet<&'a str>,
    /// The ids this part had when it was last reported.
    pub base: BTreeSet<&'a str>,
    /// Whether the space's other part doesn't sync here.
    pub other_part_off: bool,
}

/// The id of each of `space`'s tabs (`tabs`: each its id, empty for none, and its link), all of
/// one part (pinned or today, `pinned`), in order. A tab keeps an id the records have, live or
/// deleted. It needs another when that is an earlier tab's (a copy), or a record of the other
/// part's older kind; and, unless this part had the tab when last reported (so another device
/// moved it, and that isn't applied here yet), when another tab here has it too, or when it is
/// in the other part and that doesn't sync here: pinning or unpinning a tab then changes nothing
/// on the other devices.
///
/// One that needs an id, has none, or has one the records never had (a tab made here since the
/// last report, one whose id was lost, every tab of a device meeting the group) first takes over
/// a live tab record of the space and part with its link that no tab here has or took, in the
/// records' order; else it keeps its own id, or, without one it can keep, gets a new one.
pub fn ids(
    crypto: &dyn Crypto,
    set: &RecordSet,
    space: &str,
    pinned: bool,
    tabs: &[(String, String)],
    beside: &Beside,
) -> Vec<String> {
    let kinds = if pinned {
        [Kind::Tab, Kind::PinnedTab]
    } else {
        [Kind::Tab, Kind::TodayTab]
    };
    // An id of the other part's older kind (a tab pinned or unpinned while the group keeps
    // those): its record can't become this part's, so the tab takes another.
    let of_other_part = |id: &str| {
        set.get(id).is_some_and(|r| match r.kind {
            Kind::PinnedTab | Kind::PinnedGroup => !pinned,
            Kind::TodayTab | Kind::TodayGroup => pinned,
            _ => false,
        })
    };
    // An id that is another tab's here, or a tab's of the part that doesn't sync here.
    let not_its_own = |id: &str| {
        !beside.base.contains(id)
            && (beside.others.contains(id)
                || beside.other_part_off
                    && set.get(id).is_some_and(|r| {
                        r.kind == Kind::Tab && r.value(PINNED) == Some(&json!(!pinned))
                    }))
    };
    // Whether each tab needs a new id, and whether it may take a record over.
    let fresh: Vec<bool> =
        today::needs_new_ids(&tabs.iter().map(|(id, _)| id.clone()).collect::<Vec<_>>())
            .into_iter()
            .zip(tabs)
            .map(|(fresh, (id, _))| fresh || of_other_part(id) || not_its_own(id))
            .collect();
    let needs: Vec<bool> = tabs
        .iter()
        .zip(&fresh)
        .map(|((id, _), fresh)| *fresh || set.get(id).is_none())
        .collect();
    // Held: every id a tab here keeps.
    let mut taken: BTreeSet<String> = tabs
        .iter()
        .zip(&needs)
        .filter(|(_, needs)| !**needs)
        .map(|((id, _), _)| id.clone())
        .chain(beside.others.iter().map(|id| id.to_string()))
        .collect();
    // The space's live tab records of this part, by link, in id order.
    let mut free: BTreeMap<&str, Vec<&str>> = BTreeMap::new();
    for r in set.live() {
        let of_part = match r.kind {
            Kind::Tab => r.value(PINNED) == Some(&json!(pinned)),
            ref k => kinds.contains(k),
        };
        if of_part && r.text(pinned::SPACE) == Some(space) && !taken.contains(&r.id) {
            if let Some(link) = r.text("link") {
                free.entry(link).or_default().push(&r.id);
            }
        }
    }
    tabs.iter()
        .zip(needs.iter().zip(&fresh))
        .map(|((id, link), (needs, fresh))| {
            if !needs {
                return id.clone();
            }
            let adopted = free.get_mut(link.as_str()).and_then(|ids| {
                let at = ids.iter().position(|i| !taken.contains(*i))?;
                Some(ids.remove(at).to_string())
            });
            let id = adopted.unwrap_or_else(|| {
                if *fresh {
                    ids::new_id(crypto)
                } else {
                    id.clone()
                }
            });
            taken.insert(id.clone());
            id
        })
        .collect()
}

/// A space's pinned (or today) tabs' mirror as the engine knows it: its name, its kinds and its
/// scope's field and value. Tab records once the group knows them, else the older kinds.
struct TabsMirror {
    space: String,
    pinned: bool,
    name: String,
    kinds: Vec<Kind>,
    field: &'static str,
    value: Value,
}

fn tabs_mirror(engine: &Engine, space: &str, pinned: bool) -> TabsMirror {
    let (kinds, field, value) = if engine.group_knows_tabs() {
        (
            vec![Kind::Tab, Kind::TabGroup],
            SCOPE_FIELDS,
            scope_value(space, pinned),
        )
    } else if pinned {
        (
            vec![Kind::PinnedTab, Kind::PinnedGroup],
            pinned::SPACE,
            json!(space),
        )
    } else {
        (
            vec![Kind::TodayTab, Kind::TodayGroup],
            pinned::SPACE,
            json!(space),
        )
    };
    let names: Vec<&str> = kinds.iter().map(Kind::name).collect();
    TabsMirror {
        space: space.to_string(),
        pinned,
        name: format!("{}|{field}|{value}", names.join(",")),
        kinds,
        field,
        value,
    }
}

/// A space's tabs here, by part, each in order; `None` for a part that doesn't sync here.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct Parts {
    pub pinned: Option<Vec<PinnedTab>>,
    pub today: Option<Vec<PinnedTab>>,
}

/// A space's tabs here reported to `engine` (docs/design.md §8.3, Mirrors): after a change here,
/// or after the records were `applied`. Both parts at once: pinning a tab takes it from one to
/// the other, and with only one of them reported it would be gone. Each tab first gets its id
/// ([`ids`]): one it keeps, one it takes over, or a new one; pinned tabs of the older kind have
/// theirs from their links (`pinned::with_ids`). `others` are the ids of the device's other tabs:
/// those of a part that doesn't sync, and other spaces'. A tab on a blank page comes without a
/// link: its record keeps the link and title it has, and one that has no record isn't reported.
/// Returns the tabs with their ids (empty for one not reported), for the shell to keep, and whether
/// the records changed.
pub fn mirror_tabs(
    engine: &mut Engine,
    crypto: &dyn Crypto,
    space: &str,
    parts: &Parts,
    others: &[String],
    applied: bool,
    now: u64,
) -> (Parts, bool) {
    let mut out = parts.clone();
    let mut changed = false;
    for pinned in [true, false] {
        let (part, other) = if pinned {
            (&out.pinned, &out.today)
        } else {
            (&out.today, &out.pinned)
        };
        let Some(tabs) = part else {
            continue;
        };
        let m = tabs_mirror(engine, space, pinned);
        let mut all = tabs.clone();
        for tab in all.iter_mut().filter(|t| t.link.is_empty()) {
            m.keep_page(engine, tab);
        }
        let tabs: Vec<PinnedTab> = all.iter().filter(|t| !t.link.is_empty()).cloned().collect();
        let with_ids = if applied {
            tabs
        } else {
            let beside = Beside {
                others: others
                    .iter()
                    .chain(other.iter().flatten().map(|t| &t.id))
                    .map(String::as_str)
                    .filter(|id| !id.is_empty())
                    .collect(),
                base: engine
                    .mirror_base(&m.name)
                    .unwrap_or_default()
                    .iter()
                    .map(|n| n.id.as_str())
                    .collect(),
                other_part_off: other.is_none(),
            };
            m.with_ids(crypto, engine.records(), &tabs, &beside)
        };
        changed |= m.report(engine, &with_ids, applied, now);
        let mut reported = with_ids.into_iter();
        for tab in &mut all {
            if tab.link.is_empty() {
                tab.id.clear();
            } else if let Some(t) = reported.next() {
                *tab = t;
            }
        }
        *(if pinned {
            &mut out.pinned
        } else {
            &mut out.today
        }) = Some(all);
    }
    (out, changed)
}

impl TabsMirror {
    fn unified(&self) -> bool {
        self.kinds.contains(&Kind::Tab)
    }

    /// Gives `tab`, which shows a blank page, the link and title of its record, or of the base's
    /// tab when the record is gone.
    fn keep_page(&self, engine: &Engine, tab: &mut PinnedTab) {
        let base = engine.mirror_base(&self.name).unwrap_or_default();
        let known = |field: &str| {
            let record = engine.records().get(&tab.id).and_then(|r| r.text(field));
            let node = base.iter().find(|n| n.id == tab.id);
            record
                .or_else(|| {
                    node.and_then(|n| n.fields.get(field))
                        .and_then(Value::as_str)
                })
                .unwrap_or_default()
                .to_string()
        };
        (tab.link, tab.title) = (known("link"), known("title"));
    }

    /// `tabs`, each with the id it goes up under.
    fn with_ids(
        &self,
        crypto: &dyn Crypto,
        set: &RecordSet,
        tabs: &[PinnedTab],
        beside: &Beside,
    ) -> Vec<PinnedTab> {
        if self.pinned && !self.unified() {
            return pinned::with_ids(crypto, &self.space, tabs);
        }
        let pairs: Vec<(String, String)> = tabs
            .iter()
            .map(|t| (t.id.clone(), t.link.clone()))
            .collect();
        tabs.iter()
            .zip(ids(crypto, set, &self.space, self.pinned, &pairs, beside))
            .map(|(t, id)| PinnedTab { id, ..t.clone() })
            .collect()
    }

    /// Reports `tabs`, each with its id. Returns whether the records changed.
    fn report(&self, engine: &mut Engine, tabs: &[PinnedTab], applied: bool, now: u64) -> bool {
        let nodes = if self.unified() {
            to_nodes(&self.space, tabs, self.pinned)
        } else if self.pinned {
            pinned::to_nodes(&self.space, tabs)
        } else {
            today::to_nodes(&self.space, tabs)
        };
        let scope = Some(Scope {
            field: self.field,
            value: &self.value,
        });
        let report = if applied {
            Report::Applied
        } else {
            Report::Changed
        };
        engine.mirror_local(&self.name, &nodes, &self.kinds, scope, report, now)
    }
}

/// The pinned (or today) tabs of `space` the records describe, in order: what the shell applies.
pub fn tabs_target(engine: &Engine, space: &str, pinned: bool) -> Vec<PinnedTab> {
    let m = tabs_mirror(engine, space, pinned);
    let scope = Some(Scope {
        field: m.field,
        value: &m.value,
    });
    let nodes = super::mirror::target(engine.records(), &m.kinds, scope);
    if m.kinds.contains(&Kind::Tab) {
        from_nodes(&nodes)
    } else if pinned {
        pinned::from_nodes(&nodes)
    } else {
        today::from_nodes(&nodes)
    }
}

/// For each synced tab (`wanted`: its id and link, in order), the index of the device's tab it is
/// among `live` (each its id, empty for none, and its link), or `None` for a tab to add: the one
/// with its id, else the first with its link that no wanted tab is by id (one without an id yet,
/// or whose id sync replaced, [`ids`]), which then takes the record's id. A live tab with an id
/// that no wanted one is closes; one without an id stays.
pub fn matching(live: &[(String, String)], wanted: &[(String, String)]) -> Vec<Option<usize>> {
    let mut used: BTreeSet<usize> = BTreeSet::new();
    let mut at: Vec<Option<usize>> = wanted
        .iter()
        .map(|(id, _)| {
            let i = live.iter().position(|(l, _)| !id.is_empty() && l == id)?;
            used.insert(i).then_some(i)
        })
        .collect();
    for (slot, (_, link)) in at.iter_mut().zip(wanted) {
        if slot.is_none() {
            *slot = live
                .iter()
                .enumerate()
                .position(|(i, (_, l))| l == link && !used.contains(&i));
            if let Some(i) = *slot {
                used.insert(i);
            }
        }
    }
    at
}

#[cfg(test)]
mod tests {
    use super::super::clock::Stamp;
    use super::super::crypto::fake::FakeCrypto;
    use super::super::pinned::Group;
    use super::*;

    fn tab(id: &str, link: &str) -> PinnedTab {
        PinnedTab {
            id: id.into(),
            link: link.into(),
            title: format!("Title of {link}"),
            name: String::new(),
            group: None,
            used: 0,
        }
    }

    fn record(set: &mut RecordSet, id: &str, kind: Kind, link: &str, pinned: Option<bool>) {
        let st = Stamp::new(1, 0, "x");
        set.set(id, kind.clone(), "space", json!("s"), st.clone());
        set.set(id, kind.clone(), "link", json!(link), st.clone());
        if let Some(p) = pinned {
            set.set(id, kind, PINNED, json!(p), st);
        }
    }

    fn pairs(tabs: &[(&str, &str)]) -> Vec<(String, String)> {
        tabs.iter()
            .map(|(i, l)| (i.to_string(), l.to_string()))
            .collect()
    }

    #[test]
    fn tabs_are_tab_records_with_pinned_set_and_come_back() {
        let mut grouped = tab("t2", "https://b/");
        grouped.group = Some(Group {
            id: "g".into(),
            title: "G".into(),
            color: 3,
        });
        let tabs = [tab("t1", "https://a/"), grouped, tab("", "https://new/")];
        let nodes = to_nodes("s", &tabs, true);
        let kinds: Vec<(&str, &Kind)> = nodes.iter().map(|n| (n.id.as_str(), &n.kind)).collect();
        assert_eq!(
            kinds,
            [
                ("t1", &Kind::Tab),
                ("g", &Kind::TabGroup),
                ("t2", &Kind::Tab)
            ]
        );
        assert!(nodes.iter().all(|n| n.fields[PINNED] == json!(true)));
        assert_eq!(nodes[0].fields["space"], json!("s"));
        assert_eq!(from_nodes(&nodes), tabs[..2].to_vec());
        assert_eq!(scope_value("s", false), json!(["s", false]));
    }

    #[test]
    fn a_tab_without_an_id_takes_over_a_free_record_with_its_link() {
        let c = FakeCrypto::default();
        let mut set = RecordSet::new();
        record(&mut set, "r1", Kind::Tab, "https://a/", Some(false));
        record(&mut set, "r2", Kind::Tab, "https://a/", Some(false));
        record(&mut set, "r3", Kind::TodayTab, "https://b/", None);
        record(&mut set, "rp", Kind::Tab, "https://c/", Some(true));
        // r1 is held by a tab here; the copy of it and the tab that lost its id take r2 and r3.
        let tabs = pairs(&[
            ("r1", "https://a/"),
            ("r1", "https://a/"),
            ("", "https://b/"),
            ("", "https://c/"),
        ]);
        let got = ids(&c, &set, "s", false, &tabs, &Beside::default());
        assert_eq!(&got[..3], ["r1", "r2", "r3"]);
        // The pinned tab's record is of the other part: a new id.
        assert!(ids::is_id(&got[3]), "{got:?}");
    }

    #[test]
    fn a_tab_whose_id_the_records_never_had_takes_one_over_else_keeps_its_id() {
        let c = FakeCrypto::default();
        let mut set = RecordSet::new();
        record(&mut set, "r1", Kind::PinnedTab, "https://a/", None);
        record(&mut set, "held", Kind::Tab, "https://b/", Some(true));
        record(&mut set, "kept", Kind::Tab, "https://k/", Some(true));
        // "mine" (made here, or a device meeting the group) takes r1; "held" is the other part's
        // here, so "other" keeps its own id.
        let tabs = pairs(&[("mine", "https://a/"), ("other", "https://b/")]);
        assert_eq!(
            ids(
                &c,
                &set,
                "s",
                true,
                &tabs,
                &Beside {
                    others: ["held"].into(),
                    ..Beside::default()
                }
            ),
            ["r1", "other"]
        );
        // One the records have keeps its id, even on another tab's link.
        let tabs = pairs(&[("held", "https://b/"), ("kept", "https://z/")]);
        assert_eq!(
            ids(&c, &set, "s", true, &tabs, &Beside::default()),
            ["held", "kept"]
        );
    }

    #[test]
    fn tabs_match_by_id_then_a_tab_without_one_by_link() {
        let live = pairs(&[
            ("a", "https://a/"),
            ("", "https://b/"),
            ("", "https://b/"),
            ("c", "https://c/"),
        ]);
        let wanted = pairs(&[
            ("x", "https://b/"),
            ("a", "https://z/"),
            ("y", "https://b/"),
            ("n", "https://n/"),
        ]);
        assert_eq!(matching(&live, &wanted), [Some(1), Some(0), Some(2), None]);
        // An id is one tab's only.
        let live = pairs(&[("a", "https://a/"), ("a", "https://b/")]);
        let wanted = pairs(&[("a", "https://a/"), ("a", "https://a/")]);
        assert_eq!(matching(&live, &wanted), [Some(0), None]);
        // A tab whose id sync replaced (a record taken over) is the one on its link; one whose
        // record went, with no other on its link, closes.
        let live = pairs(&[("mine", "https://a/"), ("gone", "https://g/")]);
        let wanted = pairs(&[("r1", "https://a/")]);
        assert_eq!(matching(&live, &wanted), [Some(0)]);
        // Two that have no id yet are told apart by their links.
        let live = pairs(&[("", "https://a/"), ("", "https://b/")]);
        let wanted = pairs(&[("", "https://b/"), ("", "https://a/")]);
        assert_eq!(matching(&live, &wanted), [Some(1), Some(0)]);
    }

    #[test]
    fn a_tab_with_an_id_of_the_other_parts_older_kind_takes_another() {
        let c = FakeCrypto::default();
        let mut set = RecordSet::new();
        record(&mut set, "pin-h", Kind::PinnedTab, "https://p/", None);
        record(&mut set, "t", Kind::TodayTab, "https://t/", None);
        let today = ids(
            &c,
            &set,
            "s",
            false,
            &pairs(&[("pin-h", "https://p/")]),
            &Beside::default(),
        );
        assert_ne!(today[0], "pin-h");
        let pinned = ids(
            &c,
            &set,
            "s",
            true,
            &pairs(&[("t", "https://t/")]),
            &Beside::default(),
        );
        assert_ne!(pinned[0], "t");
        // A tab record serves both parts.
        record(&mut set, "u", Kind::Tab, "https://u/", Some(true));
        assert_eq!(
            ids(
                &c,
                &set,
                "s",
                false,
                &pairs(&[("u", "https://u/")]),
                &Beside::default()
            ),
            ["u"]
        );
    }

    #[test]
    fn records_of_other_spaces_and_deleted_ones_are_not_taken() {
        let c = FakeCrypto::default();
        let mut set = RecordSet::new();
        record(&mut set, "gone", Kind::Tab, "https://a/", Some(false));
        set.delete("gone", Kind::Tab, Stamp::new(2, 0, "x"));
        set.set("far", Kind::Tab, "space", json!("t"), Stamp::new(1, 0, "x"));
        set.set(
            "far",
            Kind::Tab,
            "link",
            json!("https://a/"),
            Stamp::new(1, 0, "x"),
        );
        set.set(
            "far",
            Kind::Tab,
            PINNED,
            json!(false),
            Stamp::new(1, 0, "x"),
        );
        let got = ids(
            &c,
            &set,
            "s",
            false,
            &pairs(&[("", "https://a/")]),
            &Beside::default(),
        );
        assert!(ids::is_id(&got[0]));
    }

    #[test]
    fn a_new_tab_doesnt_take_over_the_record_of_a_tab_that_is_open() {
        let c = FakeCrypto::default();
        let mut set = RecordSet::new();
        record(&mut set, "r1", Kind::Tab, "https://a/", Some(false));
        let tabs = pairs(&[("", "https://a/"), ("r1", "https://a/")]);
        let got = ids(&c, &set, "s", false, &tabs, &Beside::default());
        assert_eq!(got[1], "r1");
        assert!(got[0] != "r1" && !got[0].is_empty());
    }
}

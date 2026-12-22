// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A profile's data kept as one record per key (docs/design.md §8.3): its settings, autofill
//! addresses, history visits, extensions list and archived tabs. Each record has its key, its value and its
//! profile's sync id; its id comes from the kind, the profile and the key, so every device writes
//! the same record for the same thing and no platform keeps an id of its own.
//!
//! - **Meeting the group** ([`plan`] with `meeting`): when sync is turned on, a key the records
//!   have takes their value here, and only what the device has that the records don't goes up.
//! - **Following the records** (after that): only a key changed here since it last went up or
//!   came down goes up ([`changed`]), so one unchanged here never writes over a newer value from
//!   another device that hasn't arrived yet; one changed elsewhere takes its value here, and one
//!   the records no longer have was removed on another device.
//! - **Models that answer later** (addresses saved to a database, extensions installed from the
//!   store): what the mirror set may come much later, or never. Until then it is neither in the
//!   base ([`in_model`]) nor removed or changed here ([`changed_awaiting`]).
//!
//! The shells pass a profile's items across as one JSON object, key to value.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use super::crypto::Crypto;
use super::mirror::LocalNode;
use super::records::{is_expired, Kind};

/// A profile's items of one kind, by key.
pub type Items = BTreeMap<String, Value>;

/// The field naming a record's profile.
pub const PROFILE: &str = "profile";
/// The field with a record's value.
pub const VALUE: &str = super::records::VALUE;

/// The start of the record ids of `kind`.
fn id_prefix(kind: &Kind) -> &str {
    match kind {
        Kind::Setting => "set",
        Kind::Address => "adr",
        Kind::HistoryVisit => "his",
        Kind::Extension => "ext",
        Kind::ArchivedTab => "arc",
        other => other.name(),
    }
}

/// The record id of `profile`'s item `key` of `kind`.
pub fn record_id(crypto: &dyn Crypto, kind: &Kind, profile: &str, key: &str) -> String {
    let hash = crypto.sha256(format!("{}\n{profile}\n{key}", kind.name()).as_bytes());
    let hex: String = hash[..16].iter().map(|b| format!("{b:02x}")).collect();
    format!("{}-{hex}", id_prefix(kind))
}

/// `profile`'s items of `kind` as the mirror's nodes, in key order.
pub fn to_nodes(crypto: &dyn Crypto, kind: &Kind, profile: &str, items: &Items) -> Vec<LocalNode> {
    items
        .iter()
        .map(|(key, value)| LocalNode {
            id: record_id(crypto, kind, profile, key),
            kind: kind.clone(),
            parent: None,
            fields: [
                ("key".to_string(), json!(key)),
                (VALUE.to_string(), value.clone()),
                (PROFILE.to_string(), json!(profile)),
            ]
            .into(),
        })
        .collect()
}

/// The items of `kind` the mirror's target for one profile describes. A record without a key or
/// a value is left out, and so is one of another kind.
pub fn from_nodes(kind: &Kind, nodes: &[LocalNode]) -> Items {
    nodes
        .iter()
        .filter(|n| &n.kind == kind)
        .filter_map(|n| {
            let key = n.fields.get("key")?.as_str()?;
            let value = n.fields.get(VALUE).filter(|v| !v.is_null())?;
            Some((key.to_string(), value.clone()))
        })
        .collect()
}

/// What a device does to a profile's items and their records.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Plan {
    /// Items to give these values here.
    pub apply: Items,
    /// Items to remove here (removed on another device).
    pub remove: Vec<String>,
    /// Items to send up as they are here.
    pub upload: Items,
}

/// What makes `local` (a profile's items here) and `target` (the records') agree. `meeting`:
/// sync is starting, so the records win where they have a key and the rest of `local` goes up.
/// Otherwise `local` went up already, and a key the records don't have was removed elsewhere.
pub fn plan(local: &Items, target: &Items, meeting: bool) -> Plan {
    let apply: Items = target
        .iter()
        .filter(|(key, value)| local.get(*key) != Some(*value))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect();
    let missing = local.keys().filter(|key| !target.contains_key(*key));
    if meeting {
        Plan {
            apply,
            remove: vec![],
            upload: missing
                .map(|key| (key.clone(), local[key].clone()))
                .collect(),
        }
    } else {
        Plan {
            apply,
            remove: missing.cloned().collect(),
            upload: Items::new(),
        }
    }
}

/// What changed here since the items last went up or came down.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Changed {
    /// Items new or changed here, to send up.
    pub set: Items,
    /// Items removed here, whose records go.
    pub gone: Vec<String>,
}

/// What changed in `local` (a profile's items here) since `known` (as they were when they last
/// went up or came down).
pub fn changed(known: &Items, local: &Items) -> Changed {
    Changed {
        set: local
            .iter()
            .filter(|(key, value)| known.get(*key) != Some(*value))
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect(),
        gone: known
            .keys()
            .filter(|key| !local.contains_key(*key))
            .cloned()
            .collect(),
    }
}

/// The items of `local` (what the mirror shows, with those it set) that the model has by now, as
/// it has them (`model`): what the base is. One the model hasn't yet, which the browser may be
/// killed before or whose install may fail, would look removed here at the next start, and go
/// from every device.
pub fn in_model(local: &Items, model: &Items) -> Items {
    model
        .iter()
        .filter(|(key, _)| local.contains_key(*key))
        .map(|(key, value)| (key.clone(), value.clone()))
        .collect()
}

/// The items of `local` the model hasn't as they are, each with what it has instead (`Null` for
/// nothing): for [`changed_awaiting`], after the records were applied.
pub fn awaited(local: &Items, model: &Items) -> Items {
    local
        .iter()
        .filter(|(key, value)| model.get(*key) != Some(*value))
        .map(|(key, _)| (key.clone(), model.get(key).cloned().unwrap_or(Value::Null)))
        .collect()
}

/// [`changed`] for `kind` at wall-clock `now_ms`, with the items `awaited` when the records were
/// last applied. One the model never took (it still has what it had) isn't a change made here;
/// one it has now (`model`) goes with those to send up, which its record has already: so it joins
/// the base. One that is only past its time isn't removed here ([`is_expired`]), and a visit is
/// never edited ([`super::history`]).
pub fn changed_awaiting(
    kind: &Kind,
    known: &Items,
    local: &Items,
    model: &Items,
    awaited: &Items,
    now_ms: u64,
) -> Changed {
    let mut changed = changed(known, local);
    changed
        .gone
        .retain(|key| !is_expired(kind, known.get(key), now_ms));
    if *kind == Kind::HistoryVisit {
        changed.set.retain(|key, _| !known.contains_key(key));
    }
    for (key, had) in awaited {
        let now = local.get(key);
        if now.unwrap_or(&Value::Null) == had {
            changed.set.remove(key);
            changed.gone.retain(|k| k != key);
        } else if let Some(value) = now.filter(|v| model.get(key) == Some(*v)) {
            changed.set.insert(key.clone(), value.clone());
        }
    }
    changed
}

/// Whether `local` isn't the model `known` (the base) is of: it has none of its items. The
/// addresses' or the history's database or the extensions' settings were lost or reset, which
/// isn't the user removing them all: they come back from the group. A shell that knows the user
/// did remove items since doesn't ask: history that was cleared must never come back.
pub fn lost(kind: &Kind, known: &Items, local: &Items) -> bool {
    matches!(kind, Kind::Address | Kind::Extension | Kind::HistoryVisit)
        && !known.is_empty()
        && !known.keys().any(|key| local.contains_key(key))
}

/// [`plan`] for addresses, and the records that go. Devices may each have had the same address
/// before they synced, under an id of its own, and a platform keeps no two equal ones: it would
/// drop the other's, whose record would then go as removed here, on both. So one id stays, the
/// smallest of the records', and every device takes it and deletes the others' records.
pub fn plan_addresses(local: &Items, target: &Items, meeting: bool) -> (Plan, Vec<String>) {
    let id_of = |value: &Value| target.iter().find(|(_, v)| *v == value).map(|(id, _)| id);
    let (kept, twins): (Items, Items) = target
        .clone()
        .into_iter()
        .partition(|(id, value)| id_of(value) == Some(id));
    let mut plan = plan(local, &kept, meeting);
    let (theirs, upload): (Items, Items) = plan
        .upload
        .into_iter()
        .partition(|(_, value)| id_of(value).is_some());
    plan.upload = upload;
    plan.remove.extend(theirs.into_keys());
    (plan, twins.into_keys().collect())
}

/// Items as the shells pass them: a JSON object, key to value.
pub fn to_json(items: &Items) -> String {
    Value::Object(items.clone().into_iter().collect::<Map<_, _>>()).to_string()
}

/// Reads [`awaited`]'s items from [`to_json`]'s format, nulls included.
pub fn awaited_from_json(text: &str) -> Option<Items> {
    serde_json::from_str(text).ok()
}

/// Reads [`to_json`]'s format; `None` for anything else. Null values are left out.
pub fn from_json(text: &str) -> Option<Items> {
    match serde_json::from_str::<Value>(text).ok()? {
        Value::Object(map) => Some(map.into_iter().filter(|(_, v)| !v.is_null()).collect()),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::crypto::fake::FakeCrypto;
    use crate::sync::mirror::{self, Scope};
    use crate::sync::records::RecordSet;

    fn items(pairs: &[(&str, Value)]) -> Items {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    #[test]
    fn each_kind_has_its_own_ids() {
        let c = FakeCrypto::default();
        let ids: Vec<String> = [
            Kind::Setting,
            Kind::Address,
            Kind::HistoryVisit,
            Kind::Extension,
        ]
        .iter()
        .map(|k| record_id(&c, k, "p", "key"))
        .collect();
        assert!(ids[0].starts_with("set-"));
        assert!(ids[1].starts_with("adr-"));
        assert!(ids[2].starts_with("his-"));
        assert!(ids[3].starts_with("ext-"));
        for (i, a) in ids.iter().enumerate() {
            assert_eq!(a.len(), 4 + 32);
            for b in &ids[i + 1..] {
                assert_ne!(a, b);
            }
        }
        assert!(record_id(&c, &Kind::Other("x".into()), "p", "k").starts_with("x-"));
    }

    #[test]
    fn items_of_one_kind_come_back_from_the_records() {
        let c = FakeCrypto::default();
        let a = items(&[("g1", json!({"NAME_FULL": ["Ann", 2]}))]);
        let e = items(&[("abc", json!({"name": "Dark Reader"}))]);
        let mut nodes = to_nodes(&c, &Kind::Address, "p", &a);
        nodes.extend(to_nodes(&c, &Kind::Extension, "p", &e));
        assert_eq!(nodes[0].kind, Kind::Address);
        assert_eq!(nodes[0].fields[PROFILE], json!("p"));
        assert_eq!(from_nodes(&Kind::Address, &nodes), a);
        assert_eq!(from_nodes(&Kind::Extension, &nodes), e);
        assert!(from_nodes(&Kind::HistoryVisit, &nodes).is_empty());

        // Through the records, as another device reads them.
        let kinds = [Kind::Address];
        let profile = json!("p");
        let scope = Some(Scope {
            field: PROFILE,
            value: &profile,
        });
        let mut set = RecordSet::new();
        let local = to_nodes(&c, &Kind::Address, "p", &a);
        for (i, edit) in mirror::local_edits(&local, &set, &kinds, scope)
            .into_iter()
            .filter(|e| !matches!(e, mirror::Edit::Whole { .. }))
            .enumerate()
        {
            let mirror::Edit::Set {
                id,
                kind,
                field,
                value,
            } = edit
            else {
                panic!("only sets for new items");
            };
            set.set(
                &id,
                kind,
                &field,
                value,
                crate::sync::clock::Stamp::new(1, i as u32, "mac"),
            );
        }
        let target = mirror::target(&set, &kinds, scope);
        assert_eq!(from_nodes(&Kind::Address, &target), a);
    }

    #[test]
    fn an_item_the_model_never_took_is_neither_in_the_base_nor_removed_here() {
        // "new" is being installed, "old" saved with its new value; "gone" being removed.
        let model = items(&[
            ("here", json!(1)),
            ("old", json!("was")),
            ("gone", json!(1)),
        ]);
        let local = items(&[("here", json!(1)), ("old", json!("is")), ("new", json!(3))]);
        let base = in_model(&local, &model);
        assert_eq!(base, items(&[("here", json!(1)), ("old", json!("was"))]));
        let waits = awaited(&local, &model);
        assert_eq!(waits, items(&[("new", Value::Null), ("old", json!("was"))]));
        assert_eq!(awaited_from_json(&to_json(&waits)), Some(waits.clone()));
        assert_eq!(awaited_from_json("[]"), None);

        // Still on their way: nothing goes up.
        let changed = |known: &Items, local: &Items, model: &Items, awaited: &Items| {
            changed_awaiting(&Kind::Extension, known, local, model, awaited, 0)
        };
        let nothing = Changed::default();
        assert_eq!(changed(&local, &local, &model, &waits), nothing);
        // They never came: no record is deleted or set back.
        let never = items(&[("here", json!(1)), ("old", json!("was"))]);
        assert_eq!(changed(&local, &never, &never, &waits), nothing);
        // They came: they join the base, with what goes up.
        let came = changed(&local, &local, &local, &waits);
        let both = items(&[("new", json!(3)), ("old", json!("is"))]);
        assert_eq!((came.set, came.gone.len()), (both, 0));
        // Changed or removed here since, once they came, they go up as any change does.
        let after = items(&[("old", json!("mine"))]);
        let mine = changed(&local, &after, &after, &items(&[("old", json!("was"))]));
        assert_eq!(mine.set, after);
        assert_eq!(mine.gone, ["here", "new"]);
    }

    #[test]
    fn a_kind_whose_store_was_lost_is_told_from_one_the_user_emptied() {
        let known = items(&[("a", json!(1)), ("b", json!(2))]);
        let none = Items::new();
        for kind in [Kind::Address, Kind::Extension, Kind::HistoryVisit] {
            assert!(lost(&kind, &known, &none));
            assert!(lost(&kind, &known, &items(&[("c", json!(3))])));
            assert!(!lost(&kind, &known, &items(&[("b", json!(5))])));
            assert!(!lost(&kind, &none, &none));
        }
        assert!(!lost(&Kind::ArchivedTab, &known, &none));
    }

    #[test]
    fn equal_addresses_of_two_devices_become_one_everywhere() {
        let home = json!({"NAME_FULL": ["Ann", 4]});
        let work = json!({"NAME_FULL": ["Ann at work", 4]});
        let mac = items(&[("a1", home.clone()), ("a2", work.clone())]);
        let phone = items(&[("b1", home.clone())]);
        // The phone joins: it takes the group's id for its own and sends nothing.
        let (plan, expired) = plan_addresses(&phone, &mac, true);
        assert_eq!(plan.apply, mac);
        assert_eq!(plan.remove, ["b1"]);
        assert!(plan.upload.is_empty() && expired.is_empty());
        // Both joined at once, so both records are there: each device keeps the smaller id.
        let mut both = mac.clone();
        both.extend(phone.clone());
        let (plan, expired) = plan_addresses(&mac, &both, false);
        assert_eq!(expired, ["b1"]);
        assert_eq!(plan, Plan::default());
        let (plan, expired) = plan_addresses(&phone, &both, false);
        assert_eq!(expired, ["b1"]);
        assert_eq!((plan.apply, plan.remove), (mac.clone(), vec!["b1".into()]));
        // Different ones are both kept, and one only this device has goes up.
        let other = items(&[("c1", json!({"NAME_FULL": ["Ann", 3]}))]);
        let (plan, expired) = plan_addresses(&other, &mac, true);
        assert_eq!((plan.upload, plan.remove.len()), (other, 0));
        assert!(expired.is_empty());
    }

    #[test]
    fn plans_and_changes_work_for_any_kind() {
        let local = items(&[("a", json!(1)), ("b", json!(2))]);
        let target = items(&[("a", json!(3)), ("c", json!(4))]);
        let meet = plan(&local, &target, true);
        assert_eq!(meet.apply, items(&[("a", json!(3)), ("c", json!(4))]));
        assert_eq!(meet.upload, items(&[("b", json!(2))]));
        assert!(meet.remove.is_empty());
        let follow = plan(&local, &target, false);
        assert_eq!(follow.remove, vec!["b".to_string()]);
        assert!(follow.upload.is_empty());
        let c = changed(&local, &items(&[("a", json!(1)), ("d", json!(5))]));
        assert_eq!(c.set, items(&[("d", json!(5))]));
        assert_eq!(c.gone, vec!["b".to_string()]);
        assert_eq!(from_json(&to_json(&local)), Some(local));
        assert_eq!(from_json("[]"), None);
    }
}

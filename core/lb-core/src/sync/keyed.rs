// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A profile's data kept as one record per key (docs/design.md §8.3): its settings, autofill
//! addresses, history visits, extensions list and archived tabs. Each record has its key, its value and its
//! profile's sync id; its id comes from the kind, the profile and the key, so every device writes
//! the same record for the same thing and no platform keeps an id of its own.
//!
//! - **Meeting the group** ([`plan`] with `meeting`): each time sync starts, a key the records
//!   have takes their value here, and only what the device has that the records don't goes up.
//! - **Following the records** (after that): only a key changed here since it last went up or
//!   came down goes up ([`changed`]), so one unchanged here never writes over a newer value from
//!   another device that hasn't arrived yet; one changed elsewhere takes its value here, and one
//!   the records no longer have was removed on another device.
//!
//! The shells pass a profile's items across as one JSON object, key to value.

use std::collections::BTreeMap;

use serde_json::{json, Map, Value};

use super::crypto::Crypto;
use super::mirror::LocalNode;
use super::records::Kind;

/// A profile's items of one kind, by key.
pub type Items = BTreeMap<String, Value>;

/// The field naming a record's profile.
pub const PROFILE: &str = "profile";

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
                ("value".to_string(), value.clone()),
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
            let value = n.fields.get("value").filter(|v| !v.is_null())?;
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

/// Items as the shells pass them: a JSON object, key to value.
pub fn to_json(items: &Items) -> String {
    Value::Object(items.clone().into_iter().collect::<Map<_, _>>()).to_string()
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

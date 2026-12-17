// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! A profile's settings that follow sync (docs/design.md §8.3, docs/ux.md §15): its default search
//! engine, whether sites can show ads, the sites where the user allowed or blocked ads, whether
//! playing videos pop out when the user switches away (auto-PiP) and the sites where the user
//! allowed or blocked that, and how long unused today tabs stay before they are archived. Each
//! is a record of kind `setting` with its key, its value and its profile's sync id; its id comes
//! from the profile and the key, so every device writes the same record and no platform keeps an
//! id of its own. Auto-archive is the browser's, not a profile's: its one record is in the
//! [`BROWSER`] scope.
//!
//! - **Meeting the group** ([`plan`] with `meeting`): each time sync starts, a setting the records
//!   have takes their value here, and only the device's settings the records don't have go up.
//!   A device that joins takes the group's search engine rather than sending its own.
//! - **Following the records** (after that): only a setting changed here since it last went up or
//!   came down goes up ([`changed`]), so one unchanged here never writes over a newer value from
//!   another device that hasn't arrived yet; one changed elsewhere takes its value here, and a
//!   site's choice the records no longer have was removed on another device. Only a site's
//!   choice is ever deleted ([`removable`]).
//!
//! The shells pass a profile's settings across as one JSON object, key to value.

use super::crypto::Crypto;
use super::keyed;
use super::mirror::LocalNode;
use super::records::Kind;

pub use super::keyed::{from_json, plan, to_json, Changed, Plan};

/// The default search engine: `{"name", "keyword", "url", "prepopulate_id"}`, the id 0 for one
/// the user added.
pub const SEARCH_ENGINE: &str = "search_engine";
/// Whether sites can show ads: `"allow"` or `"block"`.
pub const ADS: &str = "ads";
/// How long unused today tabs stay before they go to the archive ([`crate::archive::AutoArchive`]'s
/// value). The browser has one: its record is in the [`BROWSER`] scope, not a profile's.
pub const AUTO_ARCHIVE: &str = "auto_archive";
/// A site's own ads choice: the key is this prefix and the site's pattern, the value `"allow"` or
/// `"block"`.
pub const ADS_SITE: &str = "ads_site:";
/// Whether a playing video pops out into picture-in-picture when the user switches away (the
/// "auto-picture-in-picture" content setting's default): `"allow"` or `"block"`.
pub const AUTO_PIP: &str = "auto_pip";
/// A site's own auto-PiP choice: the key is this prefix and the site's pattern, the value
/// `"allow"` or `"block"`.
pub const AUTO_PIP_SITE: &str = "auto_pip_site:";

/// The scope (the `profile` field) of the browser's own settings, which every profile shares:
/// one record for the whole browser, so a profile that wasn't loaded when the setting changed
/// never brings back an older value of its own.
pub const BROWSER: &str = "";

/// Whether `key` is one of the browser's settings ([`BROWSER`]'s scope) rather than a profile's.
pub fn browser_wide(key: &str) -> bool {
    key == AUTO_ARCHIVE
}

/// Whether a setting this device no longer has may be deleted from the records: a site's ads or
/// auto-PiP choice, not the search engine, the ads or auto-PiP setting or auto-archive. Those
/// always have a value; when this device has none of its own (a policy or an extension sets it),
/// the group's stays.
pub fn removable(key: &str) -> bool {
    ![SEARCH_ENGINE, ADS, AUTO_PIP, AUTO_ARCHIVE].contains(&key)
}

/// What changed here since the settings last went up or came down ([`keyed::changed`]), without
/// the settings that can't be removed ([`removable`]) among those gone.
pub fn changed(known: &Settings, local: &Settings) -> Changed {
    let mut changed = keyed::changed(known, local);
    changed.gone.retain(|key| removable(key));
    changed
}

/// A profile's settings, by key ([`keyed`]'s rules, as for every kind kept by key).
pub type Settings = keyed::Items;

/// The record id of `profile`'s setting `key`.
pub fn record_id(crypto: &dyn Crypto, profile: &str, key: &str) -> String {
    keyed::record_id(crypto, &Kind::Setting, profile, key)
}

/// `profile`'s settings as the mirror's nodes, in key order.
pub fn to_nodes(crypto: &dyn Crypto, profile: &str, settings: &Settings) -> Vec<LocalNode> {
    keyed::to_nodes(crypto, &Kind::Setting, profile, settings)
}

/// The settings the mirror's target for one profile describes. A record without a key or a
/// value is left out.
pub fn from_nodes(nodes: &[LocalNode]) -> Settings {
    keyed::from_nodes(&Kind::Setting, nodes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::crypto::fake::FakeCrypto;
    use serde_json::{json, Value};

    fn settings(pairs: &[(&str, Value)]) -> Settings {
        pairs
            .iter()
            .map(|(k, v)| (k.to_string(), v.clone()))
            .collect()
    }

    #[test]
    fn a_settings_id_comes_from_its_profile_and_key() {
        let c = FakeCrypto::default();
        let id = record_id(&c, "p", ADS);
        assert!(id.starts_with("set-"));
        assert_eq!(id.len(), 4 + 32);
        assert_eq!(id, record_id(&c, "p", ADS));
        assert_ne!(id, record_id(&c, "q", ADS));
        assert_ne!(id, record_id(&c, "p", SEARCH_ENGINE));
    }

    #[test]
    fn settings_are_nodes_and_back() {
        let c = FakeCrypto::default();
        let s = settings(&[
            (ADS, json!("block")),
            ("ads_site:[*.]example.com", json!("allow")),
            (
                SEARCH_ENGINE,
                json!({"name": "DuckDuckGo", "prepopulate_id": 92}),
            ),
        ]);
        let nodes = to_nodes(&c, "p", &s);
        assert_eq!(nodes.len(), 3);
        assert_eq!(nodes[0].kind, Kind::Setting);
        assert_eq!(nodes[0].id, record_id(&c, "p", ADS));
        assert_eq!(nodes[0].fields["profile"], json!("p"));
        assert_eq!(nodes[0].parent, None);
        assert_eq!(from_nodes(&nodes), s);
    }

    #[test]
    fn records_without_a_key_or_value_and_other_kinds_are_left_out() {
        let c = FakeCrypto::default();
        let mut nodes = to_nodes(
            &c,
            "p",
            &settings(&[(ADS, json!("allow")), ("x", json!(1))]),
        );
        nodes[0].fields.remove("key");
        nodes[1].fields.insert("value".into(), Value::Null);
        let mut other = nodes[1].clone();
        other.kind = Kind::Bookmark;
        other.fields.insert("value".into(), json!(2));
        nodes.push(other);
        assert!(from_nodes(&nodes).is_empty());
    }

    #[test]
    fn meeting_the_group_takes_its_settings_and_sends_the_others() {
        let local = settings(&[
            (SEARCH_ENGINE, json!({"prepopulate_id": 1})),
            (ADS, json!("block")),
            ("ads_site:a", json!("allow")),
        ]);
        let target = settings(&[
            (SEARCH_ENGINE, json!({"prepopulate_id": 92})),
            (ADS, json!("block")),
            ("ads_site:b", json!("block")),
        ]);
        assert_eq!(
            plan(&local, &target, true),
            Plan {
                apply: settings(&[
                    (SEARCH_ENGINE, json!({"prepopulate_id": 92})),
                    ("ads_site:b", json!("block")),
                ]),
                remove: vec![],
                upload: settings(&[("ads_site:a", json!("allow"))]),
            }
        );
    }

    #[test]
    fn after_that_the_records_change_and_remove_settings() {
        let local = settings(&[(ADS, json!("block")), ("ads_site:a", json!("allow"))]);
        let target = settings(&[(ADS, json!("allow")), ("ads_site:b", json!("block"))]);
        assert_eq!(
            plan(&local, &target, false),
            Plan {
                apply: settings(&[(ADS, json!("allow")), ("ads_site:b", json!("block"))]),
                remove: vec!["ads_site:a".into()],
                upload: Settings::new(),
            }
        );
        assert_eq!(plan(&target, &target, false), Plan::default());
        assert_eq!(plan(&target, &target, true), Plan::default());
    }

    #[test]
    fn only_what_changed_here_goes_up() {
        let known = settings(&[
            (SEARCH_ENGINE, json!({"prepopulate_id": 1})),
            (ADS, json!("block")),
            ("ads_site:a", json!("allow")),
        ]);
        let local = settings(&[
            (SEARCH_ENGINE, json!({"prepopulate_id": 1})),
            (ADS, json!("allow")),
            ("ads_site:b", json!("block")),
        ]);
        assert_eq!(
            changed(&known, &local),
            Changed {
                set: settings(&[(ADS, json!("allow")), ("ads_site:b", json!("block"))]),
                gone: vec!["ads_site:a".into()],
            }
        );
        assert_eq!(changed(&local, &local), Changed::default());
        assert_eq!(
            changed(&Settings::new(), &local).set,
            local,
            "with nothing known, everything goes up"
        );
    }

    #[test]
    fn a_profiles_own_settings_never_go_as_gone() {
        // A policy or an extension took the search engine or the ads setting over here, so this
        // device has none of its own: the group's value stays, for the devices that still have
        // one. Only a site's ads choice can be removed.
        let known = settings(&[
            (SEARCH_ENGINE, json!({"prepopulate_id": 1})),
            (ADS, json!("block")),
            (AUTO_ARCHIVE, json!(1)),
            ("ads_site:a", json!("allow")),
        ]);
        assert_eq!(
            changed(&known, &Settings::new()),
            Changed {
                set: Settings::new(),
                gone: vec!["ads_site:a".into()],
            }
        );
        assert!(!removable(SEARCH_ENGINE));
        assert!(!removable(ADS));
        assert!(!removable(AUTO_ARCHIVE));
        assert!(removable("ads_site:[*.]example.com"));
    }

    #[test]
    fn auto_pip_is_a_profiles_setting_and_only_its_sites_can_go() {
        // The auto-PiP setting always has a value, as the ads one does; a site's auto-PiP choice
        // removed here goes from the records too.
        let known = settings(&[
            (AUTO_PIP, json!("allow")),
            ("auto_pip_site:[*.]example.com", json!("block")),
        ]);
        assert_eq!(
            changed(&known, &Settings::new()),
            Changed {
                set: Settings::new(),
                gone: vec!["auto_pip_site:[*.]example.com".into()],
            }
        );
        assert!(!removable(AUTO_PIP));
        assert!(removable(&format!("{AUTO_PIP_SITE}[*.]example.com")));
        assert!(!browser_wide(AUTO_PIP));
        assert!(!browser_wide("auto_pip_site:a"));
        // Another device blocking a site, and turning the setting off, come here.
        let local = settings(&[(AUTO_PIP, json!("allow"))]);
        let target = settings(&[
            (AUTO_PIP, json!("block")),
            ("auto_pip_site:[*.]example.com", json!("block")),
        ]);
        assert_eq!(plan(&local, &target, false).apply, target);
    }

    #[test]
    fn the_browsers_settings_are_one_record_for_every_profile() {
        let c = FakeCrypto::default();
        let s = settings(&[(AUTO_ARCHIVE, json!(2))]);
        let nodes = to_nodes(&c, BROWSER, &s);
        assert_eq!(nodes[0].id, record_id(&c, BROWSER, AUTO_ARCHIVE));
        assert_eq!(nodes[0].fields["profile"], json!(BROWSER));
        assert_ne!(nodes[0].id, record_id(&c, "p", AUTO_ARCHIVE));
        assert!(browser_wide(AUTO_ARCHIVE));
        assert!(!browser_wide(ADS));
        assert!(!browser_wide(SEARCH_ENGINE));
        assert!(!browser_wide("ads_site:a"));
    }

    #[test]
    fn settings_round_trip_through_json() {
        let s = settings(&[(ADS, json!("allow")), (SEARCH_ENGINE, json!({"name": "X"}))]);
        assert_eq!(from_json(&to_json(&s)), Some(s));
        assert_eq!(
            from_json(r#"{"a": null, "b": 1}"#),
            Some(settings(&[("b", json!(1))]))
        );
        assert_eq!(from_json("[]"), None);
        assert_eq!(from_json("not json"), None);
    }
}

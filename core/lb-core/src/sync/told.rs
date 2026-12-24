// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What a device's user knows of the group's ways in (docs/design.md §8.7, docs/ux.md "Device
//! unlock"): its recovery phrase and its devices. A phrase made, or a device let in, on another
//! device is news until the user answered its notice here, since whoever has a stolen device could
//! have done it there. Each device keeps its own ([`Told`]) and never syncs it: the device that
//! made the phrase could write the answer too.
//!
//! Where one came from ([`Came`]) is what the device that made it says of itself: a hint for the
//! user, by which nothing is decided.

use std::collections::BTreeSet;

use serde_json::{json, Value};

use super::engine::DeviceInfo;

/// What a device restored from the recovery phrase writes as who let it in: no device's id.
pub const LET_IN_BY_PHRASE: &str = "recovery";

/// The phrase and the devices this device's user knows of, or those made and let in here.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Told {
    /// The phrase's public key, base64url; `None` for none.
    pub phrase: Option<String>,
    /// The other devices' ids. An id has one public key for good here (`Engine::public_key_of`).
    pub devices: BTreeSet<String>,
}

impl Told {
    pub fn save(&self) -> Value {
        json!({"phrase": self.phrase, "devices": self.devices})
    }

    /// `None` when `saved` isn't what [`Told::save`] gives.
    pub fn load(saved: &Value) -> Option<Told> {
        let devices = saved["devices"].as_array()?.iter();
        Some(Told {
            phrase: match &saved["phrase"] {
                Value::Null => None,
                key => Some(key.as_str()?.to_string()),
            },
            devices: devices
                .map(|id| Some(id.as_str()?.to_string()))
                .collect::<Option<_>>()?,
        })
    }
}

/// Who made a phrase, or let a device in.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub enum Maker {
    /// Its record doesn't say, or names a device whose name isn't known.
    #[default]
    Unknown,
    ThisDevice,
    /// Another device: its name, cleaned as a typed one is, since its record can say anything, and
    /// whether it is still in the group, to be removed.
    Device {
        name: String,
        here: bool,
    },
    /// A device that was restored from the recovery phrase.
    Phrase,
}

/// Where a phrase or a device came from, and when.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Came {
    pub by: Maker,
    /// Wall-clock milliseconds, by the clock of the device that says so.
    pub at: Option<u64>,
}

/// The group's recovery phrase, as Settings → Sync and its notice show it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct PhraseInfo {
    /// Its public key, base64url: which phrase it is.
    pub key: String,
    pub came: Came,
}

/// What this device's user hasn't been told of yet.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct News {
    pub phrase: Option<PhraseInfo>,
    /// In the order they came, those that don't say when last.
    pub devices: Vec<DeviceInfo>,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn what_was_told_is_saved() {
        let told = Told {
            phrase: Some("key".to_string()),
            devices: ["a".to_string(), "b".to_string()].into(),
        };
        for told in [told, Told::default()] {
            assert_eq!(Told::load(&told.save()), Some(told));
        }
    }

    #[test]
    fn broken_state_is_refused() {
        for broken in [
            json!({}),
            json!({"phrase": null}),
            json!({"phrase": 1, "devices": []}),
            json!({"phrase": null, "devices": [1]}),
            json!("told"),
        ] {
            assert_eq!(Told::load(&broken), None, "{broken}");
        }
    }
}

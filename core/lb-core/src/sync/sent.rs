// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Send to device (docs/design.md §8.3, docs/ux.md §15): a page sent to another device of the
//! group is a `sent_tab` record addressed to it, whatever either device's switches. The record
//! carries the page's link and title, the sender's name, the space it was sent from and the
//! tab's sync id; the device it is for opens it (or brings up the tab, if it mirrors it already)
//! and deletes the record. A record for a device no longer in the group is deleted by whichever
//! device takes its own next.

use serde_json::{json, Value};

use super::engine::Engine;
use super::records::{Kind, Record};

/// The device a sent tab is for, by its id.
pub const TO: &str = "to";
/// The sending device's name, as it was when it sent the page.
pub const FROM: &str = "from";
pub const URL: &str = "url";
pub const TITLE: &str = "title";
/// The id of the space it was sent from.
pub const SPACE: &str = "space";
/// The sync id of the tab it was sent from ("" for none).
pub const TAB: &str = "tab";

/// A page to send: what a tab shows, and where it is.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Page {
    pub url: String,
    pub title: String,
    pub space: String,
    pub tab: String,
}

/// A page sent to this device: its record's id, the sender's name and the page.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Received {
    pub id: String,
    pub from: String,
    pub page: Page,
}

/// Sends `page` to the group's device `to` as the record `id` (a new random id). False, and
/// nothing written, when `to` is this device or not one of the group's, or the page has no link.
pub fn send(engine: &mut Engine, id: &str, to: &str, page: &Page, now: u64) -> bool {
    let devices = engine.devices(now);
    let Some(from) = devices
        .iter()
        .find(|d| d.this_device)
        .map(|d| d.name.clone())
    else {
        return false;
    };
    if page.url.is_empty() || !devices.iter().any(|d| d.id == to && !d.this_device) {
        return false;
    }
    for (field, value) in [
        (TO, json!(to)),
        (FROM, json!(from)),
        (URL, json!(page.url)),
        (TITLE, json!(page.title)),
        (SPACE, json!(page.space)),
        (TAB, json!(page.tab)),
    ] {
        engine.edit(id, Kind::SentTab, field, value, now);
    }
    true
}

/// The pages sent to this device, oldest first, taking them: their records are deleted, as are
/// those for a device no longer in the group and any without a link.
pub fn take(engine: &mut Engine, now: u64) -> Vec<Received> {
    let devices = engine.devices(now);
    let me = engine.device().to_string();
    let mut taken: Vec<(Option<u64>, Received)> = Vec::new();
    let mut gone: Vec<String> = Vec::new();
    for record in engine.records().live().filter(|r| r.kind == Kind::SentTab) {
        let to = record.text(TO).unwrap_or_default();
        let url = record.text(URL).unwrap_or_default();
        if to == me && !url.is_empty() {
            let sent = record.fields.get(URL).map(|f| f.stamp.millis);
            taken.push((sent, received(record)));
        }
        // A device not read of yet is only known to be gone once the whole group was read.
        let no_receiver = engine.has_read_all() && !devices.iter().any(|d| d.id == to);
        if to == me || url.is_empty() || no_receiver {
            gone.push(record.id.clone());
        }
    }
    for id in gone {
        engine.delete(&id, Kind::SentTab, now);
    }
    taken.sort_by(|a, b| (a.0, &a.1.id).cmp(&(b.0, &b.1.id)));
    taken.into_iter().map(|(_, r)| r).collect()
}

fn received(record: &Record) -> Received {
    let text = |field| {
        record
            .value(field)
            .and_then(Value::as_str)
            .unwrap_or_default()
            .to_string()
    };
    Received {
        id: record.id.clone(),
        from: text(FROM),
        page: Page {
            url: text(URL),
            title: text(TITLE),
            space: text(SPACE),
            tab: text(TAB),
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::crypto::fake::FakeCrypto;
    use crate::sync::keys::{DeviceKey, EpochKeys};

    const T0: u64 = 1_700_000_000_000;

    /// Device `me` of a group with the devices `others` (id, name); every device's record
    /// written here, as if each had synced.
    fn group(me: &str, others: &[(&str, &str)]) -> Engine {
        let c = FakeCrypto::default();
        let mut e = Engine::new(
            me,
            DeviceKey::generate(&c),
            EpochKeys::derive(&c, 1, [7; 32]),
        );
        e.register(&format!("{me} name"), "macos", "", T0);
        for (id, name) in others {
            e.edit(id, Kind::Device, "name", json!(name), T0);
            e.edit(id, Kind::Device, "platform", json!("android"), T0);
        }
        e
    }

    fn page(url: &str) -> Page {
        Page {
            url: url.into(),
            title: format!("{url} title"),
            space: "s1".into(),
            tab: "t1".into(),
        }
    }

    /// The same records, as device `me` sees them (the store took them there).
    fn seen_by(sender: &Engine, me: &str) -> Engine {
        let c = FakeCrypto::default();
        let mut e = Engine::new(
            me,
            DeviceKey::generate(&c),
            EpochKeys::derive(&c, 1, [7; 32]),
        );
        // In the order they were written, so this device's clock keeps it.
        let mut records: Vec<&Record> = sender.records().live().collect();
        records.sort_by_key(|r| r.newest_stamp().cloned());
        for r in records {
            for (field, f) in &r.fields {
                e.edit(
                    &r.id,
                    r.kind.clone(),
                    field,
                    f.value.clone(),
                    f.stamp.millis,
                );
            }
        }
        e
    }

    #[test]
    fn a_page_sent_to_a_device_arrives_there_once_with_the_senders_name() {
        let mut mac = group("mac", &[("phone", "Pixel")]);
        assert!(send(
            &mut mac,
            "sent-1",
            "phone",
            &page("https://a.test/"),
            T0 + 1
        ));
        assert!(
            take(&mut mac, T0 + 2).is_empty(),
            "the sender doesn't take it"
        );

        let mut phone = seen_by(&mac, "phone");
        let got = take(&mut phone, T0 + 3);
        assert_eq!(
            got,
            vec![Received {
                id: "sent-1".into(),
                from: "mac name".into(),
                page: page("https://a.test/"),
            }]
        );
        assert!(phone.records().get("sent-1").unwrap().is_deleted());
        assert!(take(&mut phone, T0 + 4).is_empty(), "taken once");
    }

    #[test]
    fn a_device_takes_only_its_own_pages_oldest_first() {
        let mut mac = group("mac", &[("phone", "Pixel"), ("tablet", "Tab")]);
        // In the order sent, not the ids'.
        send(&mut mac, "b", "phone", &page("https://1.test/"), T0 + 10);
        send(&mut mac, "d", "tablet", &page("https://t.test/"), T0 + 15);
        send(&mut mac, "c", "phone", &page("https://2.test/"), T0 + 20);
        send(&mut mac, "a", "phone", &page("https://3.test/"), T0 + 30);

        let mut phone = seen_by(&mac, "phone");
        let urls: Vec<String> = take(&mut phone, T0 + 40)
            .into_iter()
            .map(|r| r.page.url)
            .collect();
        assert_eq!(
            urls,
            ["https://1.test/", "https://2.test/", "https://3.test/"]
        );
        assert!(
            !phone.records().get("d").unwrap().is_deleted(),
            "the tablet's stays"
        );
    }

    #[test]
    fn nothing_is_sent_to_this_device_an_unknown_one_or_without_a_link() {
        let mut mac = group("mac", &[("phone", "Pixel")]);
        assert!(!send(&mut mac, "x", "mac", &page("https://a.test/"), T0));
        assert!(!send(&mut mac, "x", "gone", &page("https://a.test/"), T0));
        assert!(!send(&mut mac, "x", "phone", &page(""), T0));
        assert!(mac.records().get("x").is_none());
    }

    #[test]
    fn a_device_not_in_a_group_sends_nothing() {
        let c = FakeCrypto::default();
        let mut e = Engine::new(
            "me",
            DeviceKey::generate(&c),
            EpochKeys::derive(&c, 1, [7; 32]),
        );
        assert!(!send(&mut e, "x", "phone", &page("https://a.test/"), T0));
    }

    #[test]
    fn pages_for_a_device_that_left_and_ones_without_a_link_are_deleted() {
        let mut mac = group("mac", &[("phone", "Pixel"), ("old", "Old")]);
        send(&mut mac, "for-old", "old", &page("https://a.test/"), T0);
        mac.edit("broken", Kind::SentTab, TO, json!("phone"), T0);
        mac.delete("old", Kind::Device, T0 + 1);

        let mut phone = seen_by(&mac, "phone");
        phone.delete("old", Kind::Device, T0 + 1);
        assert!(take(&mut phone, T0 + 2).is_empty());
        assert!(phone.records().get("for-old").unwrap().is_deleted());
        assert!(phone.records().get("broken").unwrap().is_deleted());
    }

    #[test]
    fn a_record_with_missing_fields_reads_them_as_empty() {
        let mut phone = group("phone", &[("mac", "Mac")]);
        phone.edit("bare", Kind::SentTab, TO, json!("phone"), T0);
        phone.edit("bare", Kind::SentTab, URL, json!("https://a.test/"), T0);
        let got = take(&mut phone, T0 + 1);
        assert_eq!(got.len(), 1);
        assert_eq!(got[0].from, "");
        assert_eq!(
            got[0].page,
            Page {
                url: "https://a.test/".into(),
                ..Page::default()
            }
        );
    }

    #[test]
    fn a_page_without_a_link_is_cleared_away_by_any_device() {
        let mut mac = group("mac", &[("phone", "Pixel")]);
        mac.edit("odd", Kind::SentTab, TO, json!("phone"), T0);
        assert!(take(&mut mac, T0 + 1).is_empty());
        assert!(mac.records().get("odd").unwrap().is_deleted());
    }
}

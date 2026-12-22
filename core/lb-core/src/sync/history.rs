// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! History, for a profile whose devices sync it (on until turned off; docs/design.md §8.3, §8.9):
//! visits of the last 30 days. Each visit is a record kept by key ([`super::keyed`]), its key
//! the visit's time and link ([`key`]) and its value `{"url", "title", "time"}`. A visit is never
//! edited, so history merges as a union; one deleted on a device is deleted on the others. Its
//! title is the page's when it went up: a browser keeps one title per page, and a page that
//! changes it (an unread count) would send each of its visits again.
//!
//! Visits older than 30 days are dropped: they never come to a device, and each device drops
//! their records by itself (`RecordSet::prune`), deleting none, so one whose clock runs ahead
//! never takes a visit from the others. A visit a device has is removed there for being gone from
//! the records only if it is a day younger than that: its record may go a little sooner than it.

use serde_json::{json, Value};

use super::keyed::{self, Items};

/// How many days of history sync.
pub const DAYS: i64 = 30;
const DAY_MS: i64 = 24 * 60 * 60 * 1000;

/// A visit's key: its time (milliseconds since the Unix epoch) and its link.
pub fn key(url: &str, time_ms: i64) -> String {
    format!("{time_ms} {url}")
}

/// The visit's time in a [`key`]; `None` for anything else.
pub fn time_of(key: &str) -> Option<i64> {
    key.split_once(' ')?.0.parse().ok()
}

/// A visit's value.
pub fn value(url: &str, title: &str, time_ms: i64) -> Value {
    json!({"url": url, "title": title, "time": time_ms})
}

/// The earliest time of a visit that syncs at `now_ms`.
pub fn window_start(now_ms: i64) -> i64 {
    now_ms - DAYS * DAY_MS
}

fn within(key: &str, from_ms: i64) -> bool {
    time_of(key).is_some_and(|t| t >= from_ms)
}

/// What makes `local` (the visits here) and `target` (the records') agree at `now_ms`, as
/// [`keyed::plan`] does for every kind kept by key: only visits in the window.
pub fn plan(local: &Items, target: &Items, meeting: bool, now_ms: i64) -> keyed::Plan {
    let start = window_start(now_ms);
    let in_window = |items: &Items| -> Items {
        items
            .iter()
            .filter(|(key, _)| within(key, start))
            .map(|(k, v)| (k.clone(), v.clone()))
            .collect()
    };
    let mut plan = keyed::plan(&in_window(local), &in_window(target), meeting);
    plan.remove.retain(|key| within(key, start + DAY_MS));
    plan.apply.retain(|key, _| !local.contains_key(key));
    plan
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::sync::records::Kind;

    const NOW: i64 = 1_800_000_000_000;

    fn visits(times: &[(&str, i64)]) -> Items {
        times
            .iter()
            .map(|(url, t)| (key(url, *t), value(url, "T", *t)))
            .collect()
    }

    #[test]
    fn a_visit_is_known_by_its_time_and_link() {
        let k = key("https://a/b c", 1_234);
        assert_eq!(k, "1234 https://a/b c");
        assert_eq!(time_of(&k), Some(1_234));
        assert_eq!(time_of("nope"), None);
        assert_eq!(time_of("x https://a/"), None);
        assert_eq!(
            value("https://a/", "A", 5),
            json!({"url": "https://a/", "title": "A", "time": 5})
        );
        assert_eq!(window_start(NOW), NOW - 30 * DAY_MS);
    }

    #[test]
    fn visits_merge_as_a_union_when_sync_starts() {
        let local = visits(&[("https://a/", NOW - 1_000), ("https://b/", NOW - 2_000)]);
        let target = visits(&[("https://a/", NOW - 1_000), ("https://c/", NOW - 3_000)]);
        let p = plan(&local, &target, true, NOW);
        assert_eq!(p.apply, visits(&[("https://c/", NOW - 3_000)]));
        assert_eq!(p.upload, visits(&[("https://b/", NOW - 2_000)]));
        assert!(p.remove.is_empty());
    }

    #[test]
    fn a_page_that_changes_its_title_sends_and_sets_no_visit_again() {
        let k = key("https://mail/", NOW - 1_000);
        let with = |title: &str| Items::from([(k.clone(), value("https://mail/", title, NOW))]);
        let (was, is) = (with("Inbox (3)"), with("Inbox (4)"));
        for meeting in [true, false] {
            assert_eq!(plan(&is, &was, meeting, NOW), keyed::Plan::default());
        }
        let changed = |kind: Kind| {
            keyed::changed_awaiting(&kind, &was, &is, &is, &Items::new(), NOW as u64).set
        };
        assert!(changed(Kind::HistoryVisit).is_empty());
        assert_eq!(changed(Kind::ArchivedTab), is);
    }

    #[test]
    fn a_visit_deleted_elsewhere_goes_here() {
        let local = visits(&[
            ("https://a/", NOW - DAY_MS),
            ("https://b/", NOW - 2 * DAY_MS),
        ]);
        let target = visits(&[("https://a/", NOW - DAY_MS)]);
        let p = plan(&local, &target, false, NOW);
        assert_eq!(p.remove, vec![key("https://b/", NOW - 2 * DAY_MS)]);
        assert!(p.apply.is_empty());
        assert!(p.upload.is_empty());
    }

    #[test]
    fn old_visits_are_dropped_and_never_taken_from_a_device_with_a_slower_clock() {
        let old = NOW - 31 * DAY_MS;
        let edge = NOW - 29 * DAY_MS - DAY_MS / 2; // in the window, its last day
        let local = visits(&[("https://edge/", edge), ("https://old/", old)]);
        let target = visits(&[("https://older/", old - 1), ("https://new/", NOW - 5)]);
        let p = plan(&local, &target, false, NOW);
        // The old record comes nowhere: every device drops it itself.
        assert_eq!(p.apply, visits(&[("https://new/", NOW - 5)]));
        // The visit at the edge stays: its record may have gone on a device a little ahead.
        // The old one here isn't this plan's: it is out of the window.
        assert!(p.remove.is_empty(), "{:?}", p.remove);
        // When sync starts, only what is in the window goes up.
        let p = plan(&local, &Items::new(), true, NOW);
        assert_eq!(p.upload, visits(&[("https://edge/", edge)]));
        // A record without a time in its key isn't a visit that syncs.
        let mut odd = Items::new();
        odd.insert("x".into(), json!(1));
        assert_eq!(plan(&Items::new(), &odd, false, NOW), Default::default());
    }
}

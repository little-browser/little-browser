// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Hybrid logical clock stamps (docs/design.md §8.3). A stamp is wall-clock milliseconds, a
//! counter and the device id; stamps compare in that order, so the device id breaks ties. The
//! shell passes the wall clock in: the core never reads the time itself.

/// One day in milliseconds: how far a device's stamps may run ahead of its own wall clock, but for
/// an edit to a field already stamped later (`Engine::stamp_after`).
pub const MAX_AHEAD_MILLIS: u64 = 24 * 60 * 60 * 1000;

/// When a field was last written, and by which device. Ordered by `millis`, then `counter`, then
/// `device`.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Stamp {
    pub millis: u64,
    pub counter: u32,
    pub device: String,
}

impl Stamp {
    pub fn new(millis: u64, counter: u32, device: &str) -> Self {
        Stamp {
            millis,
            counter,
            device: device.to_string(),
        }
    }

    /// The first stamp of `device` after this one. There is none after the last, which only a
    /// device that breaks the rules writes: then one that doesn't beat it.
    pub fn next(&self, device: &str) -> Self {
        match self.counter.checked_add(1) {
            Some(counter) => Stamp::new(self.millis, counter, device),
            None => Stamp::new(self.millis.saturating_add(1), 0, device),
        }
    }
}

/// True when `stamp` is further ahead of `wall_millis` than any device's clock may move its
/// stamps: the device that wrote it has a wrong clock, and sync settings say so.
pub fn is_ahead(stamp: &Stamp, wall_millis: u64) -> bool {
    stamp.millis > wall_millis.saturating_add(MAX_AHEAD_MILLIS)
}

/// One device's clock. Every stamp it gives is later than every stamp it gave or saw before, as
/// long as that stays within a day of its wall clock; it gives one further ahead only for an edit
/// to a field already stamped so (`Engine::stamp_after`).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Clock {
    device: String,
    millis: u64,
    counter: u32,
}

impl Clock {
    /// A clock for `device` that has given and seen no stamps yet.
    pub fn new(device: &str) -> Self {
        Clock {
            device: device.to_string(),
            millis: 0,
            counter: 0,
        }
    }

    /// A clock that continues after `last`, the latest stamp this device gave or saw (from its
    /// saved state).
    pub fn resume(device: &str, last: &Stamp) -> Self {
        Clock {
            device: device.to_string(),
            millis: last.millis,
            counter: last.counter,
        }
    }

    pub fn device(&self) -> &str {
        &self.device
    }

    /// The latest stamp this clock gave or saw, to save and [`Clock::resume`] from.
    pub fn last(&self) -> Stamp {
        Stamp::new(self.millis, self.counter, &self.device)
    }

    /// A stamp for a local change at `wall_millis`. A clock more than a day ahead of it (its wall
    /// clock ran ahead and was set right since) comes back to a day ahead, so its stamps don't
    /// beat every other device's edits for days.
    pub fn now(&mut self, wall_millis: u64) -> Stamp {
        let limit = wall_millis.saturating_add(MAX_AHEAD_MILLIS);
        if self.millis > limit {
            self.millis = limit;
            self.counter = 0;
        } else if wall_millis > self.millis {
            self.millis = wall_millis;
            self.counter = 0;
        } else if self.counter == u32::MAX {
            self.millis += 1;
            self.counter = 0;
        } else {
            self.counter += 1;
        }
        Stamp::new(self.millis, self.counter, &self.device)
    }

    /// Takes in a stamp from another device, so later local stamps beat it. A stamp more than a
    /// day ahead of `wall_millis` moves the clock only to a day ahead.
    pub fn observe(&mut self, stamp: &Stamp, wall_millis: u64) {
        let limit = wall_millis.saturating_add(MAX_AHEAD_MILLIS);
        let (millis, counter) = if stamp.millis > limit {
            (limit, 0)
        } else {
            (stamp.millis, stamp.counter)
        };
        if (millis, counter) > (self.millis, self.counter) {
            self.millis = millis;
            self.counter = counter;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = MAX_AHEAD_MILLIS;

    #[test]
    fn stamps_order_by_time_then_counter_then_device() {
        assert!(Stamp::new(2, 0, "a") > Stamp::new(1, 9, "z"));
        assert!(Stamp::new(1, 2, "a") > Stamp::new(1, 1, "z"));
        assert!(Stamp::new(1, 1, "b") > Stamp::new(1, 1, "a"));
    }

    #[test]
    fn the_next_stamp_beats_every_one_but_the_last_there_is() {
        let stamp = Stamp::new(5, 2, "z");
        assert_eq!(stamp.next("a"), Stamp::new(5, 3, "a"));
        assert!(stamp.next("a") > stamp);
        let full = Stamp::new(5, u32::MAX, "z");
        assert_eq!(full.next("a"), Stamp::new(6, 0, "a"));
        let last = Stamp::new(u64::MAX, u32::MAX, "z");
        assert!(last.next("a") < last);
    }

    #[test]
    fn now_follows_the_wall_clock() {
        let mut c = Clock::new("d");
        assert_eq!(c.now(100), Stamp::new(100, 0, "d"));
        assert_eq!(c.now(200), Stamp::new(200, 0, "d"));
        assert_eq!(c.device(), "d");
    }

    #[test]
    fn now_counts_when_the_wall_clock_stands_still_or_goes_back() {
        let mut c = Clock::new("d");
        c.now(100);
        assert_eq!(c.now(100), Stamp::new(100, 1, "d"));
        assert_eq!(c.now(50), Stamp::new(100, 2, "d"));
    }

    #[test]
    fn a_full_counter_moves_to_the_next_millisecond() {
        let mut c = Clock::resume("d", &Stamp::new(100, u32::MAX, "d"));
        assert_eq!(c.now(100), Stamp::new(101, 0, "d"));
    }

    #[test]
    fn resume_continues_after_the_saved_stamp() {
        let mut c = Clock::resume("d", &Stamp::new(500, 3, "d"));
        assert_eq!(c.now(400), Stamp::new(500, 4, "d"));
        assert_eq!(c.last(), Stamp::new(500, 4, "d"));
        assert_eq!(Clock::resume("d", &c.last()), c);
    }

    #[test]
    fn observed_stamps_are_beaten_by_later_local_ones() {
        let mut c = Clock::new("a");
        c.now(100);
        let theirs = Stamp::new(300, 5, "b");
        c.observe(&theirs, 100);
        let ours = c.now(100);
        assert!(ours > theirs);
        assert_eq!(ours, Stamp::new(300, 6, "a"));
    }

    #[test]
    fn observing_an_older_stamp_changes_nothing() {
        let mut c = Clock::new("a");
        c.now(500);
        c.observe(&Stamp::new(100, 9, "b"), 500);
        assert_eq!(c.now(500), Stamp::new(500, 1, "a"));
    }

    #[test]
    fn a_stamp_far_ahead_moves_the_clock_only_a_day_ahead() {
        let mut c = Clock::new("a");
        c.observe(&Stamp::new(10 * DAY, 0, "b"), 1000);
        assert_eq!(c.now(1000), Stamp::new(1000 + DAY, 1, "a"));
    }

    #[test]
    fn stamps_come_back_within_a_day_once_the_wall_clock_is_fixed() {
        // The wall clock ran ten days ahead, then was set right.
        let mut c = Clock::new("a");
        c.now(10 * DAY);
        let fixed = 1000;
        assert_eq!(c.now(fixed), Stamp::new(fixed + DAY, 0, "a"));
        assert_eq!(c.now(fixed), Stamp::new(fixed + DAY, 1, "a"));
        // Resumed from a saved stamp far ahead, the same.
        let mut r = Clock::resume("a", &Stamp::new(10 * DAY, 7, "a"));
        assert_eq!(r.now(fixed), Stamp::new(fixed + DAY, 0, "a"));
        // Within a day ahead, stamps keep going up.
        let mut ok = Clock::resume("a", &Stamp::new(fixed + 5, 2, "a"));
        assert_eq!(ok.now(fixed), Stamp::new(fixed + 5, 3, "a"));
    }

    #[test]
    fn is_ahead_is_more_than_a_day_past_the_wall_clock() {
        assert!(!is_ahead(&Stamp::new(1000 + DAY, 0, "b"), 1000));
        assert!(is_ahead(&Stamp::new(1001 + DAY, 0, "b"), 1000));
        assert!(!is_ahead(&Stamp::new(u64::MAX, 0, "b"), u64::MAX - 1));
    }
}

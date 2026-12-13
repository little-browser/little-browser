// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! When a device checks the route again (docs/design.md §8.8). Besides this rhythm it checks on
//! opening and on coming to the front, which the shell does without asking. A check is one
//! cheap look at the route (the sync store's `head`); the file list is fetched only when it
//! moved.

const MINUTE: u64 = 60 * 1000;
/// Between checks while the browser is in use.
pub const IN_USE_MILLIS: u64 = 2 * MINUTE;
/// Between checks while it is idle or in the background, and while the route can't be reached.
pub const IDLE_MILLIS: u64 = 30 * MINUTE;
/// Between checks while welcoming a device this one just added.
pub const WELCOMING_MILLIS: u64 = 5 * 1000;
/// How long welcoming lasts: the new device reads its welcome within seconds, then uploads its
/// own records, the device among them, on its first check.
pub const WELCOME_FOR_MILLIS: u64 = MINUTE;

/// Whether someone is using the browser.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Activity {
    InUse,
    /// Idle, or in the background.
    Idle,
    /// This device just let a new one in (for [`WELCOME_FOR_MILLIS`]): it checks often, so the
    /// new device shows in its list as soon as it has synced, not at the next rhythm's check.
    Welcoming,
}

/// The activity at `now` (Unix milliseconds), given whether someone is using the browser and
/// when this device last let a new one in.
pub fn activity(in_use: bool, added_at: Option<u64>, now: u64) -> Activity {
    match added_at {
        Some(at) if now.saturating_sub(at) < WELCOME_FOR_MILLIS && now >= at => Activity::Welcoming,
        _ if in_use => Activity::InUse,
        _ => Activity::Idle,
    }
}

/// How the last check went.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Outcome {
    /// It went through and uploaded nothing.
    Checked,
    /// This device uploaded something: check again right away, for what others sent meanwhile.
    Uploaded,
    /// The route couldn't be reached: keep the data and wait the idle time.
    Unreachable,
    /// The route was reached, but the store has no room for this device's changes even after
    /// deleting what could go: keep them and wait the idle time, by when more may go.
    Full,
    /// The route asked to wait this many seconds (a limit, a busy store).
    RetryAfter(u64),
}

/// Milliseconds until the next check.
pub fn next_check(activity: Activity, outcome: Outcome) -> u64 {
    let rhythm = match activity {
        Activity::InUse => IN_USE_MILLIS,
        Activity::Idle => IDLE_MILLIS,
        Activity::Welcoming => WELCOMING_MILLIS,
    };
    match outcome {
        Outcome::Checked => rhythm,
        Outcome::Uploaded => 0,
        Outcome::Unreachable | Outcome::Full => IDLE_MILLIS,
        Outcome::RetryAfter(seconds) => rhythm.max(seconds.saturating_mul(1000)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_device_just_added_is_welcomed_with_quick_checks_for_a_minute() {
        let at = 1_000_000;
        assert_eq!(activity(true, Some(at), at), Activity::Welcoming);
        assert_eq!(activity(false, Some(at), at + 59_999), Activity::Welcoming);
        assert_eq!(activity(true, Some(at), at + MINUTE), Activity::InUse);
        assert_eq!(activity(false, Some(at), at + MINUTE), Activity::Idle);
        assert_eq!(activity(true, None, at), Activity::InUse);
        // A clock set back doesn't welcome forever.
        assert_eq!(activity(true, Some(at), at - 1), Activity::InUse);
        assert_eq!(next_check(Activity::Welcoming, Outcome::Checked), 5 * 1000);
        assert_eq!(next_check(Activity::Welcoming, Outcome::Uploaded), 0);
        // Unreachable, or asked to wait: welcoming doesn't hurry it.
        assert_eq!(
            next_check(Activity::Welcoming, Outcome::Unreachable),
            IDLE_MILLIS
        );
        assert_eq!(
            next_check(Activity::Welcoming, Outcome::RetryAfter(60)),
            MINUTE
        );
    }

    #[test]
    fn the_rhythm_follows_use() {
        assert_eq!(next_check(Activity::InUse, Outcome::Checked), 2 * MINUTE);
        assert_eq!(next_check(Activity::Idle, Outcome::Checked), 30 * MINUTE);
    }

    #[test]
    fn an_upload_checks_again_at_once() {
        assert_eq!(next_check(Activity::InUse, Outcome::Uploaded), 0);
        assert_eq!(next_check(Activity::Idle, Outcome::Uploaded), 0);
    }

    #[test]
    fn an_unreachable_route_waits_the_idle_time_even_in_use() {
        assert_eq!(
            next_check(Activity::InUse, Outcome::Unreachable),
            IDLE_MILLIS
        );
    }

    #[test]
    fn a_full_group_waits_the_idle_time_even_in_use() {
        assert_eq!(next_check(Activity::InUse, Outcome::Full), IDLE_MILLIS);
        assert_eq!(next_check(Activity::Welcoming, Outcome::Full), IDLE_MILLIS);
    }

    #[test]
    fn retry_after_is_kept_but_never_shortens_the_rhythm() {
        assert_eq!(
            next_check(Activity::InUse, Outcome::RetryAfter(600)),
            10 * MINUTE
        );
        assert_eq!(
            next_check(Activity::InUse, Outcome::RetryAfter(5)),
            IN_USE_MILLIS
        );
        assert_eq!(
            next_check(Activity::Idle, Outcome::RetryAfter(5)),
            IDLE_MILLIS
        );
        assert_eq!(
            next_check(Activity::Idle, Outcome::RetryAfter(u64::MAX)),
            u64::MAX
        );
    }
}

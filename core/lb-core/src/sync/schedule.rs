// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! When a device checks the route again (docs/design.md §8.8). Besides this rhythm it checks on
//! opening, which the shell does without asking, and on coming to the front ([`check_on_front`]). A check is one
//! cheap look at the route (the sync store's `head`); the file list is fetched only when it
//! moved.

const MINUTE: u64 = 60 * 1000;
/// Between checks while the browser is in use.
pub const IN_USE_MILLIS: u64 = 2 * MINUTE;
/// Between checks while it is idle or in the background, and while the route can't be reached
/// once [`UNREACHABLE_RETRY_MILLIS`] are used up.
pub const IDLE_MILLIS: u64 = 30 * MINUTE;
/// After a check that couldn't reach the route, the waits before trying again, one per failed
/// check in a row: a phone that lost its signal for a moment, or a store that dropped one
/// request, syncs again within seconds, not half an hour later. Past the last, [`IDLE_MILLIS`].
pub const UNREACHABLE_RETRY_MILLIS: [u64; 3] = [15 * 1000, MINUTE, 5 * MINUTE];
/// Between checks while welcoming a device this one just added.
pub const WELCOMING_MILLIS: u64 = 5 * 1000;
/// How long welcoming lasts: the new device reads its welcome within seconds, then uploads its
/// own records, the device among them, on its first check.
pub const WELCOME_FOR_MILLIS: u64 = MINUTE;

/// How long after a check ends coming to the front doesn't check again: switching between
/// windows, or in and out of the app, doesn't send a request each time.
pub const FRONT_AFTER_MILLIS: u64 = 30 * 1000;

/// Whether coming to the front checks now, `since_last` milliseconds after the last check ended
/// (None: none has since the browser opened): not while a check runs (`checking`, the opening
/// one or a long one), which already brings what other devices sent.
pub fn check_on_front(checking: bool, since_last: Option<u64>) -> bool {
    !checking && since_last.is_none_or(|ms| ms >= FRONT_AFTER_MILLIS)
}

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
    /// The route couldn't be reached: keep the data and try again soon, then less and less often
    /// ([`UNREACHABLE_RETRY_MILLIS`]).
    Unreachable,
    /// The route was reached, but the store has no room for this device's changes even after
    /// deleting what could go: keep them and wait the idle time, by when more may go.
    Full,
    /// The route asked to wait this many seconds (a limit, a busy store).
    RetryAfter(u64),
}

/// Milliseconds until the next check. `misses` is how many checks in a row before this one
/// couldn't reach the route.
pub fn next_check(activity: Activity, outcome: Outcome, misses: u32) -> u64 {
    let rhythm = match activity {
        Activity::InUse => IN_USE_MILLIS,
        Activity::Idle => IDLE_MILLIS,
        Activity::Welcoming => WELCOMING_MILLIS,
    };
    match outcome {
        Outcome::Checked => rhythm,
        Outcome::Uploaded => 0,
        Outcome::Unreachable => usize::try_from(misses)
            .ok()
            .and_then(|i| UNREACHABLE_RETRY_MILLIS.get(i))
            .copied()
            .unwrap_or(IDLE_MILLIS),
        Outcome::Full => IDLE_MILLIS,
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
        assert_eq!(
            next_check(Activity::Welcoming, Outcome::Checked, 0),
            5 * 1000
        );
        assert_eq!(next_check(Activity::Welcoming, Outcome::Uploaded, 0), 0);
        // Unreachable, or asked to wait: welcoming doesn't hurry it.
        assert_eq!(
            next_check(Activity::Welcoming, Outcome::Unreachable, 3),
            IDLE_MILLIS
        );
        assert_eq!(
            next_check(Activity::Welcoming, Outcome::RetryAfter(60), 0),
            MINUTE
        );
    }

    #[test]
    fn the_rhythm_follows_use() {
        assert_eq!(next_check(Activity::InUse, Outcome::Checked, 0), 2 * MINUTE);
        assert_eq!(next_check(Activity::Idle, Outcome::Checked, 0), 30 * MINUTE);
    }

    #[test]
    fn an_upload_checks_again_at_once() {
        assert_eq!(next_check(Activity::InUse, Outcome::Uploaded, 0), 0);
        assert_eq!(next_check(Activity::Idle, Outcome::Uploaded, 0), 0);
    }

    #[test]
    fn an_unreachable_route_is_tried_again_soon_then_less_and_less_often() {
        for activity in [Activity::InUse, Activity::Idle, Activity::Welcoming] {
            assert_eq!(next_check(activity, Outcome::Unreachable, 0), 15 * 1000);
            assert_eq!(next_check(activity, Outcome::Unreachable, 1), MINUTE);
            assert_eq!(next_check(activity, Outcome::Unreachable, 2), 5 * MINUTE);
            // Then the idle time, even in use: a store that is down isn't asked every minute.
            assert_eq!(next_check(activity, Outcome::Unreachable, 3), IDLE_MILLIS);
            assert_eq!(next_check(activity, Outcome::Unreachable, 40), IDLE_MILLIS);
            assert_eq!(
                next_check(activity, Outcome::Unreachable, u32::MAX),
                IDLE_MILLIS
            );
        }
    }

    #[test]
    fn misses_change_only_an_unreachable_wait() {
        assert_eq!(
            next_check(Activity::InUse, Outcome::Checked, 2),
            IN_USE_MILLIS
        );
        assert_eq!(next_check(Activity::InUse, Outcome::Full, 0), IDLE_MILLIS);
    }

    #[test]
    fn coming_to_the_front_checks_unless_one_just_ended() {
        assert!(check_on_front(false, None));
        assert!(!check_on_front(false, Some(0)));
        assert!(!check_on_front(false, Some(FRONT_AFTER_MILLIS - 1)));
        assert!(check_on_front(false, Some(FRONT_AFTER_MILLIS)));
        assert!(check_on_front(false, Some(u64::MAX)));
        // A check running, the opening one or a long one: no second one queued behind it.
        assert!(!check_on_front(true, None));
        assert!(!check_on_front(true, Some(u64::MAX)));
    }

    #[test]
    fn a_full_group_waits_the_idle_time_even_in_use() {
        assert_eq!(next_check(Activity::InUse, Outcome::Full, 0), IDLE_MILLIS);
        assert_eq!(
            next_check(Activity::Welcoming, Outcome::Full, 0),
            IDLE_MILLIS
        );
    }

    #[test]
    fn retry_after_is_kept_but_never_shortens_the_rhythm() {
        assert_eq!(
            next_check(Activity::InUse, Outcome::RetryAfter(600), 0),
            10 * MINUTE
        );
        assert_eq!(
            next_check(Activity::InUse, Outcome::RetryAfter(5), 0),
            IN_USE_MILLIS
        );
        assert_eq!(
            next_check(Activity::Idle, Outcome::RetryAfter(5), 0),
            IDLE_MILLIS
        );
        assert_eq!(
            next_check(Activity::Idle, Outcome::RetryAfter(u64::MAX), 0),
            u64::MAX
        );
    }
}

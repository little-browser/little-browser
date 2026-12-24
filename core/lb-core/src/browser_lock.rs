// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! When the browser is locked behind the device's own unlock (docs/ux.md "Device unlock",
//! docs/design.md §7.14): the choices each platform's setting has, and whether the browser locks
//! now. A shell says when its user went away and shows the lock screen; what counts as away is the
//! platform's.

const MINUTE_MS: u64 = 60_000;

/// The setting. The values are the shells' (the pref's).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum LockAfter {
    /// The browser never locks.
    #[default]
    Never = 0,
    /// As soon as the user is away.
    RightAway = 1,
    OneMinute = 2,
    FiveMinutes = 3,
    FifteenMinutes = 4,
    OneHour = 5,
    /// Only when the browser starts.
    OnlyStart = 6,
}

use LockAfter::*;

impl LockAfter {
    /// The choice other than [`Never`] that the first-run question offers.
    pub const OFFERED: LockAfter = FiveMinutes;

    /// The choices, in the order Settings lists them. A phone's app is away once it is left, and
    /// the system ends it when it likes, so "only when it starts" would lock at random there; on a
    /// computer nobody is away "right away".
    pub fn choices(phone: bool) -> Vec<LockAfter> {
        let times = [OneMinute, FiveMinutes, FifteenMinutes, OneHour];
        let mut all = vec![Never];
        all.extend(phone.then_some(RightAway));
        all.extend(times);
        all.extend((!phone).then_some(OnlyStart));
        all
    }

    /// The choice with `value`. One this version doesn't know was a lock of some kind: it stays
    /// one.
    pub fn from_value(value: i64) -> LockAfter {
        [
            Never,
            RightAway,
            OneMinute,
            FiveMinutes,
            FifteenMinutes,
            OneHour,
            OnlyStart,
        ]
        .into_iter()
        .find(|c| *c as i64 == value)
        .unwrap_or(Self::OFFERED)
    }

    /// How long the user may be away before the browser locks; `None` when being away never
    /// locks it.
    pub fn away_ms(self) -> Option<u64> {
        match self {
            Never | OnlyStart => None,
            RightAway => Some(0),
            OneMinute => Some(MINUTE_MS),
            FiveMinutes => Some(5 * MINUTE_MS),
            FifteenMinutes => Some(15 * MINUTE_MS),
            OneHour => Some(60 * MINUTE_MS),
        }
    }
}

/// What decides whether the browser is locked.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct State {
    pub setting: LockAfter,
    /// The device can ask for its unlock: it has a password or screen lock. Without one the
    /// browser stays open, as nothing could open it again. Taking a device's lock off needs that
    /// lock, so this lets nobody in.
    pub can_ask: bool,
    /// The user unlocked the browser since it started, or since it last locked.
    pub unlocked: bool,
    /// How long the user has been away, on a clock that runs on through sleep and nobody can set;
    /// `None` while they are here.
    pub away_ms: Option<u64>,
}

/// Whether the browser is locked now. The shell keeps that as `unlocked` no more: a locked browser
/// stays locked once its user is back, until they unlock it.
pub fn is_locked(state: &State) -> bool {
    if state.setting == Never || !state.can_ask {
        return false;
    }
    let too_long = |away: u64| state.setting.away_ms().is_some_and(|max| away >= max);
    !state.unlocked || state.away_ms.is_some_and(too_long)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(setting: LockAfter) -> State {
        State {
            setting,
            can_ask: true,
            unlocked: true,
            away_ms: None,
        }
    }

    #[test]
    fn each_platform_has_its_choices() {
        let both = [OneMinute, FiveMinutes, FifteenMinutes, OneHour];
        let phone = LockAfter::choices(true);
        assert_eq!(phone[..2], [Never, RightAway]);
        assert_eq!(phone[2..], both);
        let computer = LockAfter::choices(false);
        assert_eq!(computer[0], Never);
        assert_eq!(computer[1..5], both);
        assert_eq!(computer[5..], [OnlyStart]);
        for choices in [phone, computer] {
            assert!(choices.contains(&LockAfter::OFFERED));
        }
    }

    #[test]
    fn a_choice_keeps_its_value() {
        for (value, choice) in [
            (0, Never),
            (1, RightAway),
            (2, OneMinute),
            (3, FiveMinutes),
            (4, FifteenMinutes),
            (5, OneHour),
            (6, OnlyStart),
        ] {
            assert_eq!(choice as i64, value);
            assert_eq!(LockAfter::from_value(value), choice);
        }
        assert_eq!(LockAfter::default(), Never);
        // A newer version's choice isn't taken for "never".
        for unknown in [-1, 7, i64::MAX] {
            assert_eq!(LockAfter::from_value(unknown), LockAfter::OFFERED);
        }
    }

    #[test]
    fn it_locks_once_the_user_was_away_for_long_enough() {
        for (setting, minutes) in [
            (RightAway, 0),
            (OneMinute, 1),
            (FiveMinutes, 5),
            (FifteenMinutes, 15),
            (OneHour, 60),
        ] {
            let ms = minutes * 60_000;
            let away = |ms| State {
                away_ms: Some(ms),
                ..on(setting)
            };
            assert!(!is_locked(&on(setting)), "{setting:?}: here");
            assert!(is_locked(&away(ms)), "{setting:?}");
            assert!(is_locked(&away(u64::MAX)), "{setting:?}");
            if ms > 0 {
                assert!(!is_locked(&away(ms - 1)), "{setting:?}: just before");
            }
        }
        for setting in [Never, OnlyStart] {
            let away_ms = Some(u64::MAX);
            assert!(
                !is_locked(&State {
                    away_ms,
                    ..on(setting)
                }),
                "{setting:?}"
            );
        }
    }

    #[test]
    fn every_choice_but_never_locks_at_the_start() {
        for value in 0..=6 {
            let setting = LockAfter::from_value(value);
            let started = State {
                unlocked: false,
                ..on(setting)
            };
            assert_eq!(is_locked(&started), setting != Never, "{setting:?}");
        }
    }

    #[test]
    fn a_device_with_no_lock_of_its_own_leaves_the_browser_open() {
        let state = State {
            can_ask: false,
            unlocked: false,
            away_ms: Some(u64::MAX),
            ..on(FiveMinutes)
        };
        assert!(!is_locked(&state));
        // It locks again once there is one.
        let can_ask = true;
        assert!(is_locked(&State { can_ask, ..state }));
    }
}

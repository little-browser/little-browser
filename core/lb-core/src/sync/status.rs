// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! What the status card at the top of Settings → Sync says (docs/ux.md §15): whether sync is up
//! to date, syncing or stuck, a line saying what it is doing, and a bar while a check runs. Each
//! platform draws it in its own controls and words; this decides which.

use super::driver::{Progress, Stage};

/// How the last check of the group ended.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Note {
    /// It went through (or there was none yet).
    Through,
    /// It didn't reach the sync store.
    Unreachable,
    /// The store had no room for this device's changes: they wait here.
    Full,
}

/// The card's look: its icon and headline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Look {
    /// "Up to date", with a tick.
    UpToDate,
    /// "Syncing…", with a spinner.
    Syncing,
    /// What's wrong as the headline, with a warning sign.
    Problem,
}

/// The line under the headline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Line {
    /// "Last synced 5 minutes ago" ("… just now").
    LastSynced,
    /// "Not synced yet": the first check is about to run.
    NotSyncedYet,
    /// "Checking for changes".
    Connecting,
    /// "Getting changes from your other devices · 12 of 40".
    Receiving,
    /// "Sending this device's changes".
    Sending,
    /// "Finishing".
    Finishing,
    /// The servers can't be reached; changes wait here.
    Unreachable,
    /// The group's data has run out of room on the servers; changes wait here.
    Full,
}

/// The bar under the headline.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bar {
    None,
    /// A bar that moves, for a stage with no count.
    Moving,
    /// A bar filled this many percent.
    Filled(u8),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status {
    pub look: Look,
    pub line: Line,
    pub bar: Bar,
    /// The first sync since joining, restoring or turning sync on, while it runs: the card also
    /// says browsing can go on meanwhile ("You can keep browsing; it carries on in the
    /// background.").
    pub first: bool,
    /// With [`Line::Receiving`]: the files read, and how many there are.
    pub done: u32,
    pub total: u32,
}

/// The card for a check at `progress`, on a device that has (`has_read`) or hasn't read the
/// group's files yet since it joined it, has synced at least once (`synced`), and whose last check
/// ended as `note`. A running check wins over how the last one ended: it may get through.
pub fn status(progress: Progress, has_read: bool, synced: bool, note: Note) -> Status {
    let syncing = |line: Line, bar: Bar| Status {
        look: Look::Syncing,
        line,
        bar,
        first: !has_read,
        done: 0,
        total: 0,
    };
    let still = |look: Look, line: Line| Status {
        look,
        line,
        bar: Bar::None,
        first: false,
        done: 0,
        total: 0,
    };
    match progress.stage {
        Stage::Connecting => syncing(Line::Connecting, Bar::Moving),
        Stage::Receiving => {
            let total = progress.total.max(1);
            let done = progress.done.min(total);
            let percent = u8::try_from(u64::from(done) * 100 / u64::from(total)).unwrap_or(100);
            Status {
                done,
                total: progress.total,
                ..syncing(Line::Receiving, Bar::Filled(percent))
            }
        }
        Stage::Sending => syncing(Line::Sending, Bar::Moving),
        Stage::Finishing => syncing(Line::Finishing, Bar::Moving),
        Stage::Idle => match note {
            Note::Unreachable => still(Look::Problem, Line::Unreachable),
            Note::Full => still(Look::Problem, Line::Full),
            Note::Through if synced => still(Look::UpToDate, Line::LastSynced),
            // Turned on, joined or opened moments ago: the first check is on its way.
            Note::Through => Status {
                first: !has_read,
                ..syncing(Line::NotSyncedYet, Bar::Moving)
            },
        },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(stage: Stage, done: u32, total: u32) -> Progress {
        Progress { stage, done, total }
    }

    #[test]
    fn a_running_check_says_what_it_does() {
        let s = status(at(Stage::Connecting, 0, 0), true, true, Note::Through);
        assert_eq!(
            (s.look, s.line, s.bar),
            (Look::Syncing, Line::Connecting, Bar::Moving)
        );
        let s = status(at(Stage::Sending, 0, 0), true, true, Note::Through);
        assert_eq!(
            (s.look, s.line, s.bar),
            (Look::Syncing, Line::Sending, Bar::Moving)
        );
        let s = status(at(Stage::Finishing, 0, 0), true, true, Note::Through);
        assert_eq!(
            (s.look, s.line, s.bar),
            (Look::Syncing, Line::Finishing, Bar::Moving)
        );
        assert!(!s.first);
    }

    #[test]
    fn receiving_counts_the_files_and_fills_the_bar() {
        let s = status(at(Stage::Receiving, 12, 40), true, true, Note::Through);
        assert_eq!(s.line, Line::Receiving);
        assert_eq!((s.done, s.total), (12, 40));
        assert_eq!(s.bar, Bar::Filled(30));
        assert_eq!(
            status(at(Stage::Receiving, 0, 3), true, true, Note::Through).bar,
            Bar::Filled(0)
        );
        // A count past the total, or none, never overflows the bar.
        assert_eq!(
            status(at(Stage::Receiving, 9, 3), true, true, Note::Through).bar,
            Bar::Filled(100)
        );
        let none = status(at(Stage::Receiving, 0, 0), true, true, Note::Through);
        assert_eq!((none.bar, none.done, none.total), (Bar::Filled(0), 0, 0));
        let huge = status(
            at(Stage::Receiving, u32::MAX - 1, u32::MAX),
            true,
            true,
            Note::Through,
        );
        assert_eq!(huge.bar, Bar::Filled(99));
    }

    #[test]
    fn the_first_sync_says_browsing_can_go_on() {
        let s = status(at(Stage::Receiving, 1, 63), false, false, Note::Through);
        assert!(s.first);
        assert_eq!(s.look, Look::Syncing);
        // Once read, a later check isn't the first.
        assert!(!status(at(Stage::Receiving, 1, 63), true, true, Note::Through).first);
    }

    #[test]
    fn a_running_check_wins_over_how_the_last_one_ended() {
        let s = status(at(Stage::Connecting, 0, 0), true, true, Note::Unreachable);
        assert_eq!(s.look, Look::Syncing);
        let s = status(at(Stage::Sending, 0, 0), true, true, Note::Full);
        assert_eq!(s.look, Look::Syncing);
    }

    #[test]
    fn between_checks_it_says_how_the_last_one_ended() {
        let s = status(Progress::default(), true, true, Note::Through);
        assert_eq!(
            (s.look, s.line, s.bar),
            (Look::UpToDate, Line::LastSynced, Bar::None)
        );
        let s = status(Progress::default(), true, true, Note::Unreachable);
        assert_eq!(
            (s.look, s.line, s.bar),
            (Look::Problem, Line::Unreachable, Bar::None)
        );
        // Even before it ever synced: the servers couldn't be reached.
        let s = status(Progress::default(), false, false, Note::Unreachable);
        assert_eq!(
            (s.look, s.line, s.first),
            (Look::Problem, Line::Unreachable, false)
        );
        let s = status(Progress::default(), true, true, Note::Full);
        assert_eq!((s.look, s.line), (Look::Problem, Line::Full));
    }

    #[test]
    fn never_synced_waits_for_the_first_check() {
        let s = status(Progress::default(), false, false, Note::Through);
        assert_eq!(
            (s.look, s.line, s.bar, s.first),
            (Look::Syncing, Line::NotSyncedYet, Bar::Moving, true)
        );
        // A device that read the group but never finished a check (it was cut short).
        let s = status(Progress::default(), true, false, Note::Through);
        assert_eq!((s.line, s.first), (Line::NotSyncedYet, false));
    }
}

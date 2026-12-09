// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! When a question about a setting is asked (docs/ux.md §12): a setting the user should choose
//! rather than silently get, such as how long unused tabs stay ([`crate::archive`]).
//!
//! Each question is asked once, on the first window that can show it, and recorded as asked
//! whatever the answer. It is never tied to the first run: a release that adds a setting asks it
//! on the first window after the update too, so a browser that was already set up gets the same
//! question as a new one. [`State`] has no first-run field for that reason. A shell keeps each
//! question's "asked" flag in its own pref and asks through [`should_ask`].

/// What decides whether a setting's question is asked now.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// The window is private (or guest): its choices aren't kept, so nothing is asked there.
    pub off_the_record: bool,
    /// The question was asked before, on this device, whatever the answer was.
    pub asked: bool,
}

/// Whether to ask the question now: once, in a normal window, on a new install or after the
/// update that added the setting alike.
pub fn should_ask(state: &State) -> bool {
    !state.off_the_record && !state.asked
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn asked_when_never_asked_whether_the_browser_is_new_or_updated() {
        // A new install and an update that brings the setting both reach this state: nothing
        // recorded for the question yet.
        assert!(should_ask(&State::default()));
    }

    #[test]
    fn asked_only_once() {
        assert!(!should_ask(&State {
            asked: true,
            ..State::default()
        }));
    }

    #[test]
    fn not_asked_in_a_private_window() {
        assert!(!should_ask(&State {
            off_the_record: true,
            ..State::default()
        }));
        assert!(!should_ask(&State {
            off_the_record: true,
            asked: true,
        }));
    }
}

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

//! Adding a device (docs/ux.md §15, "Adding a device"): a device of the group shows two codes at
//! once, a QR code for a phone's camera ([`super::pairing`]) and 8 digits for a computer's user
//! to type ([`super::typed`]). They are two separate offers, each with its own pairing slot; the
//! digits are a one-guess password, never the QR code's key, so neither code weakens the other.
//!
//! This module decides what the two do together, sans-IO: the shell runs both offers and hands
//! each event to [`next`] with the [`State`] it returned last.
//!
//! - The first new device to answer a code is the one asked about ("Add ‹device› to sync?"), and
//!   the other code stops, so only one device can come in.
//! - The answered code's ending ends adding: added, or why not.
//! - A code that fails or runs out before any device answered ends adding too, and the other
//!   code stops with it: the user shows new codes, both at once again.
//! - An event from a code that was already stopped changes nothing.

/// One of the two codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Code {
    Qr,
    Typed,
}

impl Code {
    fn other(self) -> Code {
        match self {
            Code::Qr => Code::Typed,
            Code::Typed => Code::Qr,
        }
    }
}

/// How a code's offer ended.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Outcome {
    /// The device that answered it is in the group.
    Added,
    /// The digits were typed wrong on the other computer: that code is spent.
    WrongCode,
    /// Its 10 minutes ran out, or the device that answered went away.
    Expired,
    /// The sync store couldn't be reached.
    Unreachable,
    /// The sync store refused, or sync isn't on here.
    Refused,
}

/// Something that happened to one of the codes.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Event {
    /// A new device answered the code: it scanned it, or its user typed it.
    Hello(Code),
    /// The code's offer ended.
    Ended(Code, Outcome),
}

/// Where adding stands between events.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct State {
    /// The code a device answered first, once one did.
    pub answered: Option<Code>,
    /// Adding ended; every later event is ignored.
    pub ended: bool,
}

/// What the shell does after an event.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Actions {
    /// Stop this code's offer (its slot goes, so it can't be answered any more).
    pub stop: Option<Code>,
    /// Ask "Add ‹device› to sync?" about the device that just answered.
    pub ask: bool,
    /// Adding ended this way: show the devices, or say why and offer new codes.
    pub end: Option<Outcome>,
    /// The state to pass with the next event.
    pub state: State,
}

/// What `event` does, adding being at `state`.
pub fn next(state: State, event: Event) -> Actions {
    let mut out = Actions {
        state,
        ..Actions::default()
    };
    if state.ended {
        return out;
    }
    match (event, state.answered) {
        (Event::Hello(code), None) => {
            out.ask = true;
            out.stop = Some(code.other());
            out.state.answered = Some(code);
        }
        // Another device answering the stopped code: it can't come in.
        (Event::Hello(code), Some(answered)) if code != answered => {
            out.stop = Some(code);
        }
        (Event::Hello(_), Some(_)) => {}
        (Event::Ended(code, outcome), None) => {
            out.stop = Some(code.other());
            out.end = Some(outcome);
            out.state.ended = true;
        }
        (Event::Ended(code, outcome), Some(answered)) if code == answered => {
            out.end = Some(outcome);
            out.state.ended = true;
        }
        // The stopped code's own ending.
        (Event::Ended(_, _), Some(_)) => {}
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(events: &[Event]) -> Vec<Actions> {
        let mut state = State::default();
        events
            .iter()
            .map(|&e| {
                let a = next(state, e);
                state = a.state;
                a
            })
            .collect()
    }

    #[test]
    fn a_device_that_scans_the_qr_code_is_asked_about_and_the_digits_stop() {
        let a = run(&[
            Event::Hello(Code::Qr),
            Event::Ended(Code::Qr, Outcome::Added),
        ]);
        assert!(a[0].ask);
        assert_eq!(a[0].stop, Some(Code::Typed));
        assert_eq!(a[0].end, None);
        assert_eq!(a[1].end, Some(Outcome::Added));
        assert_eq!(a[1].stop, None);
    }

    #[test]
    fn a_computer_that_types_the_digits_is_asked_about_and_the_qr_code_stops() {
        let a = run(&[
            Event::Hello(Code::Typed),
            Event::Ended(Code::Typed, Outcome::Added),
        ]);
        assert!(a[0].ask);
        assert_eq!(a[0].stop, Some(Code::Qr));
        assert_eq!(a[1].end, Some(Outcome::Added));
    }

    #[test]
    fn only_the_first_device_to_answer_is_asked_about() {
        let a = run(&[Event::Hello(Code::Typed), Event::Hello(Code::Qr)]);
        assert!(a[0].ask);
        assert!(!a[1].ask);
        assert_eq!(a[1].stop, Some(Code::Qr));
        assert_eq!(a[1].state.answered, Some(Code::Typed));
    }

    #[test]
    fn digits_typed_wrong_end_adding_and_stop_the_qr_code() {
        let a = run(&[Event::Ended(Code::Typed, Outcome::WrongCode)]);
        assert_eq!(a[0].end, Some(Outcome::WrongCode));
        assert_eq!(a[0].stop, Some(Code::Qr));
        assert!(!a[0].ask);
    }

    #[test]
    fn codes_that_run_out_end_adding_once() {
        let a = run(&[
            Event::Ended(Code::Qr, Outcome::Expired),
            Event::Ended(Code::Typed, Outcome::Expired),
            Event::Hello(Code::Typed),
        ]);
        assert_eq!(a[0].end, Some(Outcome::Expired));
        assert_eq!(a[0].stop, Some(Code::Typed));
        assert_eq!(
            a[1],
            Actions {
                state: a[0].state,
                ..Actions::default()
            }
        );
        assert!(!a[2].ask);
    }

    #[test]
    fn the_stopped_codes_ending_changes_nothing() {
        let a = run(&[
            Event::Hello(Code::Qr),
            Event::Ended(Code::Typed, Outcome::Expired),
            Event::Ended(Code::Qr, Outcome::Unreachable),
        ]);
        assert_eq!(a[1].end, None);
        assert_eq!(a[1].stop, None);
        assert_eq!(a[2].end, Some(Outcome::Unreachable));
    }

    #[test]
    fn a_store_that_refuses_ends_adding_before_anything_shows() {
        let a = run(&[Event::Ended(Code::Typed, Outcome::Refused)]);
        assert_eq!(a[0].end, Some(Outcome::Refused));
        assert_eq!(a[0].stop, Some(Code::Qr));
    }
}

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_TABS_PINNED_CLOSE_H_
#define LB_BROWSER_TABS_PINNED_CLOSE_H_

namespace lb {

// A tab as seen when something asks to close it.
struct PinnedCloseState {
  bool user_gesture = true;  // the user closed it (not Chromium, an extension or a window close)
  bool closing_all = false;  // the whole window is closing
  bool pinned = true;
  bool split = false;   // in a split view
  bool asleep = false;  // its page isn't loaded
  // Closed already, while it was awake: its sleep hasn't run yet, or ran so lately that this close
  // can only be the rest of that one (the second click of a double click on its "✕", which is "−"
  // by then).
  bool closed_already = false;
  // Its page has a beforeunload handler. Many pages register one and never ask, so this alone
  // doesn't mean the page holds unsaved input.
  bool asks_before_leaving = false;
  bool had_user_edits = false;  // the user has typed into the page (forms or contenteditable)
  // Its page was asked first (kSleepAskingFirst) and may be left: the close goes on, with the tab
  // as it is by now.
  bool page_agreed = false;
};

enum class PinnedCloseOutcome {
  kClose,             // closes as usual
  kSleep,             // stays in place and unloads
  kSleepAskingFirst,  // stays in place; its page is asked before it is left, then it sleeps
  kAlreadySleeping,   // it sleeps already, or is about to: nothing more to do
};

// Whether the page may hold unsaved input: it asks before it is left and the user has typed
// into it (as Chromium's memory saver checks before it discards a tab).
bool MayHoldUnsavedInput(const PinnedCloseState& state);

// What closing a tab does (docs/ux.md §6, Pinned). The user closing an awake pinned tab puts it
// to sleep, however often it is closed; one that may hold unsaved input is asked first, and once
// it agrees this decides again, with `page_agreed`. Anything else closes as usual.
PinnedCloseOutcome DecidePinnedClose(const PinnedCloseState& state);

}  // namespace lb

#endif  // LB_BROWSER_TABS_PINNED_CLOSE_H_

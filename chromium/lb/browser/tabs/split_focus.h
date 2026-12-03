// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_TABS_SPLIT_FOCUS_H_
#define LB_BROWSER_TABS_SPLIT_FOCUS_H_

namespace lb {

// A window's split view shows two pages; when the one that isn't the active tab's gets focus
// (a click in it), its tab becomes the active one (Chromium's
// MultiContentsViewDelegateImpl::WebContentsFocused). Windows sharing a space move a page from
// one window to another (docs/desktop-ui.md, "Shared spaces"), and the window it left can still
// report its focus once the page's tab is the other window's, in a split view of that window's:
// that focus isn't this window's, so nothing happens (Chromium would look the split view up in
// this window's tab strip, find none, and crash).

// The focused page's tab, as the window that reports the focus sees it.
struct SplitFocus {
  // The tab is in this window's tab strip.
  bool in_window = false;
  // The tab is in a split view.
  bool split = false;
  // The tab is this window's active tab already.
  bool active = false;
  // This window's active tab is in the same split view as the tab.
  bool active_in_same_split = false;
};

// Whether the focused page's tab becomes this window's active tab.
bool ActivatesOnSplitFocus(const SplitFocus& focus);

}  // namespace lb

#endif  // LB_BROWSER_TABS_SPLIT_FOCUS_H_

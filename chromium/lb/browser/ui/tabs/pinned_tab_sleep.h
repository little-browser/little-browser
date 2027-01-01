// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_TABS_PINNED_TAB_SLEEP_H_
#define LB_BROWSER_UI_TABS_PINNED_TAB_SLEEP_H_

#include <cstdint>
#include <vector>

class TabStripModel;

namespace content {
class WebContents;
}  // namespace content

namespace tabs {
class TabInterface;
}  // namespace tabs

namespace lb {

// A pinned tab the user closes goes to sleep instead of closing: it keeps its place and its page
// unloads until it is clicked again. Called by TabStripModel::CloseTabs for each tab it is asked
// to close (patches/lb/pinned-tab-sleep.patch). Returns true when `tab` stays; the sleep itself
// runs right after the close call returns, since the model can't change while it closes tabs.
// Closing a pinned tab that is already asleep removes it; so do closing the window, closes that
// aren't the user's, and closing a pinned tab in a split view. The rule is lb::DecidePinnedClose
// (lb/browser/tabs/pinned_close.h).
//
// A page that may hold unsaved input (typed into, with a beforeunload handler) is asked first, as
// before a close; SleepOnceAsked takes its answer. Of the tabs closed together, such pages are
// asked one after another, then those that may be left sleep together with the others: the tab
// shown instead of the shown one is never one of them. A tab that something else closes (sync, an
// extension) while its page is being asked also stays until then, and closes once it is left.
bool SleepInsteadOfClose(const TabStripModel& model,
                         const tabs::TabInterface& tab,
                         uint32_t close_types);

// The page in `contents` has answered whether it may be left (UnloadController::BeforeUnloadFired;
// `proceed`: it may, or the user chose to leave). Returns true when it was asked for its pinned
// tab to sleep, and the tab sleeps: it must not close. `closing_window`: the window is closing, so
// the answer is for that.
bool SleepOnceAsked(content::WebContents* contents, bool proceed, bool closing_window);

// Whether `tab` is closing for good: it goes once its page is left, which may ask first, or run
// what it does as it goes. Not a pinned one that is to sleep.
bool IsClosing(const tabs::TabInterface& tab);

// Puts the awake ones of pinned `tabs` of `model` to sleep, as the user closing them together
// does, for a pinned group's Close (docs/ux.md §6.1). A split view comes apart as one of its tabs
// goes to sleep, which can't be shown in one.
void SleepPinnedTabs(TabStripModel& model, const std::vector<tabs::TabInterface*>& tabs);

// Whether `tab`'s page isn't loaded: put to sleep (discarded), or not loaded yet since a restart
// or a space switch. A sleeping pinned tab's row is faded with a "−" button (TabView).
bool IsAsleep(const tabs::TabInterface& tab);

// When `tab` is the one `model` shows, shows the tab a sleeping pinned tab would leave the window
// on instead (the one used last, preferring awake tabs outside collapsed groups), or a new tab if
// there is none: before its page leaves for another window (lb::SidebarController's shared
// spaces). Returns whether `tab` is no longer the one shown.
bool ShowAnotherTabInstead(TabStripModel& model, const tabs::TabInterface* tab);

}  // namespace lb

#endif  // LB_BROWSER_UI_TABS_PINNED_TAB_SLEEP_H_

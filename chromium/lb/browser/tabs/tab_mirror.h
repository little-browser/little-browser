// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_TABS_TAB_MIRROR_H_
#define LB_BROWSER_TABS_TAB_MIRROR_H_

#include <cstddef>
#include <cstdint>
#include <map>
#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "lb/browser/tabs/pinned_groups.h"
#include "lb/browser/tabs/tab_names.h"
#include "url/gurl.h"

namespace lb {

// Windows that show the same space show the same tabs (docs/ux.md §5): one list of pinned tabs and
// today tabs, in one order, with the same names, links, groups and split views. Each window has a
// tab of its own for each of them (a Chromium tab is in one window); the tabs that stand for one
// share a mirror id. Its page is open in at most one window at a time; the others show it asleep.
// A new tab that has shown no page yet is each window's own until it does.

// A split view a tab is in, as the windows share it: the two tabs with the same key.
struct MirroredSplit {
  std::string key;
  int layout = 0;  // split_tabs::SplitTabLayout
  double ratio = 0.5;

  bool operator==(const MirroredSplit&) const = default;
};

// A tab as the windows showing its space share it.
struct MirroredTab {
  uint64_t id = 0;
  bool pinned = false;
  TabCustom custom;
  // Its group: a pinned group for a pinned tab, a tab group (Chromium's) for a today tab; the id is
  // the same in every window.
  std::optional<PinnedGroup> group;
  std::optional<MirroredSplit> split;

  bool operator==(const MirroredTab&) const = default;
};

// What one window changed since the windows last agreed (`shared`): read from where its tabs
// (`window`) differ from that. It is made of what the window did (tabs it added, removed and
// moved, and what it changed of each), not of its whole list, so changes two windows made at about
// the same time (each before it saw the other's) both stay.
struct MirrorChange {
  // Tabs the window no longer has.
  std::vector<uint64_t> removed;
  // Tabs new in the window, in its order, each with the tab before it there (0: first).
  std::vector<std::pair<uint64_t, uint64_t>> added;
  // The window's order of the tabs it kept, when it moved some of them.
  std::optional<std::vector<uint64_t>> order;
  // The tabs it pinned or unpinned, renamed or gave another link, put in or out of a group or a
  // split view, with the new ones.
  std::map<uint64_t, bool> pinned;
  std::map<uint64_t, TabCustom> custom;
  std::map<uint64_t, std::optional<PinnedGroup>> group;
  std::map<uint64_t, std::optional<MirroredSplit>> split;

  bool empty() const {
    return removed.empty() && added.empty() && !order && pinned.empty() && custom.empty() &&
           group.empty() && split.empty();
  }
};
MirrorChange DiffMirror(const std::vector<MirroredTab>& shared,
                        const std::vector<MirroredTab>& window);

// `state` (the shared list, or another window's tabs) with `change` made to it: the removed tabs
// go, the tabs `state` has of those the window kept take the window's order among themselves (any
// others stay where they are), the added ones go after the tab before them in the window (a tab
// already in `state` isn't added twice) with their data from `window`, the changed window's tabs,
// and the changed pinned states, names, links, groups and split views are taken. Pinned tabs then
// come first, in their order, as a tab strip keeps them. Everything else is `state`'s, so a window
// that is merely behind never undoes another's change.
std::vector<MirroredTab> ApplyMirrorChange(std::vector<MirroredTab> state,
                                           const MirrorChange& change,
                                           const std::vector<MirroredTab>& window);

// A window shows a tab that holds only a sleeping copy, while another window has its page open:
// whether the page comes over now. It does unless the other window shows the page and is the
// window in use while this one isn't (Chromium showed the copy by itself, after a close, say):
// then it comes over once this window is used.
bool ShouldPullPage(bool window_active, bool shown_there, bool there_active);

// How a window's tabs (`ids`, in order, with whether each one's page is open: `open`) become
// `wanted`'s: the tabs to close, by index into `ids`, and for each of `wanted`, the index into
// `ids` of the tab that stays for it, or nullopt for a new tab. A tab whose id isn't wanted closes,
// and so does every tab but one with the same id: the one whose page is open stays, else the
// first.
struct MirrorPlan {
  std::vector<size_t> close;
  std::vector<std::optional<size_t>> slots;

  bool operator==(const MirrorPlan&) const = default;
};
MirrorPlan PlanMirror(const std::vector<uint64_t>& ids,
                      const std::vector<bool>& open,
                      const std::vector<uint64_t>& wanted);

// A window joins a space another window shows: which of its own tabs (`own`, by their links: a
// pinned tab's link, else the page it shows) stand for which of that window's (`theirs`), as after
// a restart, where both windows come back with their own copies. Each of `own` takes the first of
// `theirs` with its link that no earlier one took; nullopt for none (a tab of its own, which the
// other windows then get too).
std::vector<std::optional<size_t>> MatchTabsByLink(const std::vector<GURL>& own,
                                                   const std::vector<GURL>& theirs);

}  // namespace lb

#endif  // LB_BROWSER_TABS_TAB_MIRROR_H_

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_PINNED_RECORDS_H_
#define LB_BROWSER_SYNC_PINNED_RECORDS_H_

#include <optional>
#include <string>
#include <string_view>
#include <vector>

#include "base/time/time.h"
#include "lb/browser/spaces/space_model.h"
#include "lb/browser/sync/sync_data.h"
#include "url/gurl.h"

namespace lb {

// A space's saved pinned tabs and pinned groups, and its today tabs and today groups, as the tabs
// sync reports and back (docs/design.md §8.3, lb-core's sync/tabs.rs), the same on every Chromium
// platform. Each tab is known by its sync id (TabCustom::sync_id), saved with it; lb-core gives
// one to a tab without (tabs::ids). A pinned tab's record has its link, its title at the link
// and its name; a today tab's has its address as its link and when it was last used (to the
// hour); a group's record has its title and colour. What a tab shows now, whether it sleeps, which
// tab is active, split views and whether a group is collapsed stay on each device (a group new to
// one comes collapsed, unless it holds the active tab), and so does a tab on the welcome page (the
// desktop's own page) or a blank one: it has no record, and a record of one opens nothing. A synced
// tab that goes to a blank page keeps its record, with the link it had. Unit tested in
// pinned_records_unittest.cc.

// The link a pinned tab is synced by: its pinned link, else its address.
GURL PinnedLinkOf(const SavedTab& tab);

// The pinned tabs that sync among `tabs`, a space's saved tabs, in pinned::tabs_to_json's format,
// each with its sync id (empty for none yet): what sync reports (SyncService::MirrorTabs).
std::string PinnedTabsJson(const std::vector<SavedTab>& tabs);

// Whether a today tab showing `url` syncs: not the welcome page, the desktop's own, which stays on
// its device; so it has no sync id, and a window applying the records leaves it as it is.
bool SyncsTodayTabAt(const GURL& url);

// The today tabs that sync among `tabs`, in pinned::tabs_to_json's format, each with
// its sync id (empty for none yet) and last use: what sync reports.
std::string TodayTabsJson(const std::vector<SavedTab>& tabs);

// `tabs` with the sync ids that sync gave the tabs it was sent (`answer` to `sent`, their
// report): each tab that is still the one sent, by its id then, or without one by its link. The
// next report gives the others theirs. A blank tab the group doesn't know loses its id.
std::vector<SavedTab> WithSyncIds(std::vector<SavedTab> tabs,
                                  const SyncSpaceTabs& sent,
                                  const SyncSpaceTabs& answer);

// The sync ids of the pinned (or today) tabs among `tabs` that have one.
std::vector<std::string> SyncIdsOf(const std::vector<SavedTab>& tabs, bool pinned);

// `tabs` made the ones `target` describes (the records' tabs of the space, each part in
// pinned::tabs_to_json's format), in its order, pinned tabs first. A tab that was already here (its
// sync id, whether pinned or not, or, saved before it had one, its link: lb-core's tabs::matching)
// keeps what stays on this device: the page it shows, whether its group is collapsed, its split
// view while its tabs stay neighbours, a pinned tab's own title for its link, and the later of its
// own last use and the record's. A new one comes asleep at its link; one gone from the records
// closes. A tab that doesn't sync, or has no id yet, stays after the synced ones of its part; in a
// part the records are `replacing`, one without an id closes too. If the active tab went, the first
// tab is. A part whose target isn't a list ("" for one that doesn't sync here) stays as it is, and
// a record of the other part doesn't open a tab this one has.
std::vector<SavedTab> WithSyncedTabs(const std::vector<SavedTab>& tabs,
                                     const SyncSpaceTabs& target,
                                     SyncTabParts replacing = {});

// Whether a synced group shows collapsed in a window: as it is on this device (`collapsed_here`),
// or, new here, collapsed, as imported groups come, so tabs from another device don't fill the
// sidebar; but never while it holds the shown tab, which it would hide. Both WithSyncedTabs and
// the windows that apply the records (which know the tab Chromium shows after the sync's closes)
// go by it.
bool SyncedGroupCollapsed(std::optional<bool> collapsed_here, bool holds_shown_tab);

// The later of a tab's own last use and the one its record has (TodayTabsJson's):
// what auto-archive goes by, so a tab another device uses isn't taken.
base::Time LaterUse(base::Time own, base::Time synced);

// For each synced pinned (or today) tab (`wanted_ids` and `wanted_links`, in order), the index of
// the one it is among a window's pinned (or today) tabs (`live_ids`, empty for none yet, and
// `live_links`: a pinned tab's pinned link), or -1 for a tab to add: the tab with its id, so a link
// edited elsewhere keeps the tab, else one with its link that no synced tab is by id (without an id
// yet, or one sync replaced), which takes the record's id (lb-core's tabs::matching). A live pinned
// tab that none of them is closes; a today tab only if it has an id.
std::vector<int> MatchSyncedTabs(const std::vector<std::string>& live_ids,
                                const std::vector<GURL>& live_links,
                                const std::vector<std::string>& wanted_ids,
                                const std::vector<GURL>& wanted_links);

}  // namespace lb

#endif  // LB_BROWSER_SYNC_PINNED_RECORDS_H_

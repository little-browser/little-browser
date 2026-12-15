// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_PINNED_RECORDS_H_
#define LB_BROWSER_SYNC_PINNED_RECORDS_H_

#include <map>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

#include "base/time/time.h"
#include "lb/browser/spaces/space_model.h"
#include "url/gurl.h"

namespace lb {

// A space's saved pinned tabs and pinned groups, and its today tabs and today groups, as sync
// records and back (docs/design.md §8.3, lb-core's sync/pinned.rs and sync/today.rs), the same on
// every Chromium platform. A pinned tab's record has its link, its title at the link and its
// name; a today tab's has its address as its link and when it was last used; a group's record
// has its title and colour. What a tab shows now, whether it sleeps, which tab is active, split
// views and whether a group is collapsed stay on each device (a group new to one comes collapsed,
// unless it holds the active tab), and so does a tab on the welcome page (the desktop's own
// page): it has no record, and a record of one opens nothing. Unit tested in
// pinned_records_unittest.cc.

// The link a pinned tab is synced by: its pinned link, else its address.
GURL PinnedLinkOf(const SavedTab& tab);

// The mirror's nodes (lb-core's mirror::nodes_to_json format) for the pinned tabs among `tabs`,
// the saved tabs of space `space_id`, each with its record id: what goes up.
std::string PinnedNodesJson(std::string_view space_id, const std::vector<SavedTab>& tabs);

// `tabs` with their pinned tabs made the ones `target_nodes_json` (the mirror's target for the
// space) describes, in its order, before the today tabs, which stay as they are. A pinned tab
// that was already here (the same link, as often before it: lb-core's pinned::matching) keeps
// what stays on this device; a new one comes asleep at its link. `tabs` unchanged when the
// target isn't a list of nodes.
std::vector<SavedTab> WithSyncedPinnedTabs(const std::vector<SavedTab>& tabs,
                                           std::string_view target_nodes_json);

// For each of `wanted` (synced pinned tabs' links, in order), the index of the one among `live`
// (a window's pinned tabs' links) that it is, or -1 for a tab to add. A live tab that none of
// them is closes.
std::vector<int> MatchPinnedTabs(const std::vector<GURL>& live, const std::vector<GURL>& wanted);

// The mirror's nodes for the today tabs among `tabs`, the saved tabs of space `space_id`, each
// under its own id (TabCustom::sync_id; one without isn't synced yet): what goes up.
std::string TodayNodesJson(std::string_view space_id, const std::vector<SavedTab>& tabs);

// `tabs` with each today tab without a sync id, or with an earlier tab's (a copy), given a new
// one (lb-core's today::needs_new_ids), so it syncs.
std::vector<SavedTab> WithTodaySyncIds(std::vector<SavedTab> tabs);

// `tabs` with their today tabs made the ones `target_nodes_json` (the mirror's target for the
// space) describes, in its order, after the pinned tabs, which stay as they are: each in its
// group, a new one asleep at its link, one gone from the records closed. A tab that was already
// here (its sync id) keeps what stays on this device (the page it shows, whether its group is
// collapsed, its split view while its tabs stay neighbours) and the later of its own last use
// and the record's. A today tab without a sync id yet stays, after the synced ones; if the
// active tab went, the first tab is. `tabs` unchanged when the target isn't a list of nodes.
std::vector<SavedTab> WithSyncedTodayTabs(const std::vector<SavedTab>& tabs,
                                          std::string_view target_nodes_json);

// Whether a synced group shows collapsed in a window: as it is on this device (`collapsed_here`),
// or, new here, collapsed, as imported groups come, so tabs from another device don't fill the
// sidebar; but never while it holds the shown tab, which it would hide. Both WithSynced*Tabs and
// the windows that apply the records (which know the tab Chromium shows after the sync's closes)
// go by it.
bool SyncedGroupCollapsed(std::optional<bool> collapsed_here, bool holds_shown_tab);

// The later of a tab's own last use and the one its record has (TodayNodesJson's, to the hour):
// what auto-archive goes by, so a tab another device uses isn't taken.
base::Time LaterUse(base::Time own, base::Time synced);

// The records to delete when the spaces' nodes (space id to PinnedNodesJson's or TodayNodesJson's
// nodes) go from `before` to `now`: record id to kind, for those no space has any more. A tab or
// group that moved to another space keeps its record (deleting it would make it a tombstone that
// the other space's copy can't come back from); a space missing from `now` has none.
std::map<std::string, std::string> GoneRecords(const std::map<std::string, std::string>& before,
                                               const std::map<std::string, std::string>& now);

// For each of `wanted` (the sync ids of synced today tabs, in order), the index of the tab with
// that id among `live` (a window's today tabs), or -1 for a tab to add. A live tab that none of
// them is closes.
std::vector<int> MatchTodayTabs(const std::vector<std::string>& live,
                                const std::vector<std::string>& wanted);

}  // namespace lb

#endif  // LB_BROWSER_SYNC_PINNED_RECORDS_H_

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SPACES_ARCHIVE_RULES_H_
#define LB_BROWSER_SPACES_ARCHIVE_RULES_H_

#include <string_view>
#include <vector>

#include "lb/browser/spaces/archive_store.h"
#include "lb/browser/spaces/space_model.h"

namespace lb {

// Auto-archive's (docs/ux.md §6) choices on Chromium's types, for the windows, sync and the
// deletion of a profile, as plain rules: whose an archived tab is (lb-core's archive.rs), and which
// tabs are in use. `spaces` are all the spaces, each with its profile (ReadSpacesWithProfiles).
// Unit tested in archive_rules_unittest.cc.

// Whether a window in profile `profile` (a directory name) lists, and finds, archived tab `tab`
// (the Archived tabs list, the command bar): its own profile's (IsArchivedTabOf), and one whose
// profile nothing tells (an older version archived it, and its space is gone). Another profile's
// is that profile's alone. One whose space is gone restores into the shown space.
bool ListsArchivedTab(const ArchivedTab& tab,
                      const std::vector<Space>& spaces,
                      std::string_view profile);

// The archived tabs ListsArchivedTab lists, in the archive's order.
std::vector<ArchivedTab> ArchiveOfProfile(std::vector<ArchivedTab> archive,
                                          const std::vector<Space>& spaces,
                                          std::string_view profile);

// Whether archived tab `tab` is profile `profile`'s, so that it syncs with it and goes when it is
// deleted: by its space's profile, or once its space isn't here, by the one it was kept with
// (ArchivedTab::profile). A tab with neither is no profile's.
bool IsArchivedTabOf(const ArchivedTab& tab,
                     const std::vector<Space>& spaces,
                     std::string_view profile);

// Whether profile `profile` takes `tab`, which its sync records bring: not a tab whose space here
// is another profile's, nor one `archive` has as another profile's. Those records are out of date.
bool TakesSyncedTab(const ArchivedTab& tab,
                    const std::vector<ArchivedTab>& archive,
                    const std::vector<Space>& spaces,
                    std::string_view profile);

// A today tab as a window sees it when auto-archive passes.
struct TodayTabState {
  bool shown = false;           // the window's active tab
  bool in_shown_split = false;  // in a split view with the shown tab
  bool audible = false;         // playing audio
  // Its page has a beforeunload handler: closing it could ask "Leave site?" and keep the tab
  // open while it is already in the archive, asking again at every pass.
  bool asks_before_leaving = false;
};

// Whether auto-archive leaves `tab` alone (TodayTabUse::in_use): shown, beside the shown tab,
// playing audio, or with a page that may ask before it is left.
bool TodayTabInUse(const TodayTabState& tab);

}  // namespace lb

#endif  // LB_BROWSER_SPACES_ARCHIVE_RULES_H_

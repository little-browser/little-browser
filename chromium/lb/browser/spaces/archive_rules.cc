// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/spaces/archive_rules.h"

#include <algorithm>
#include <utility>

#include "lb/browser/command_bar/command_matching.h"

namespace lb {

bool ListsArchivedTab(const ArchivedTab& tab,
                      const std::vector<Space>& spaces,
                      std::string_view profile) {
  const auto space = std::ranges::find(spaces, tab.space, &Space::id);
  return space == spaces.end() || ListsSpaceTabs(profile, space->profile);
}

std::vector<ArchivedTab> ArchiveOfProfile(std::vector<ArchivedTab> archive,
                                          const std::vector<Space>& spaces,
                                          std::string_view profile) {
  std::erase_if(archive, [&](const ArchivedTab& tab) {
    return !ListsArchivedTab(tab, spaces, profile);
  });
  return archive;
}

bool TodayTabInUse(const TodayTabState& tab) {
  return tab.shown || tab.in_shown_split || tab.audible || tab.asks_before_leaving;
}

}  // namespace lb

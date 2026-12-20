// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/spaces/archive_rules.h"

#include <algorithm>
#include <string>
#include <utility>

#include "lb/core_bridge/tabs.rs.h"

namespace lb {

namespace {

// The profile of the space with `id`; empty when it isn't one of `spaces`.
std::string ProfileOfSpace(const std::vector<Space>& spaces, std::string_view id) {
  const auto space = std::ranges::find(spaces, id, &Space::id);
  return space == spaces.end() ? std::string() : space->profile;
}

}  // namespace

bool ListsArchivedTab(const ArchivedTab& tab,
                      const std::vector<Space>& spaces,
                      std::string_view profile) {
  return core::archive_is_listed(tab.profile, ProfileOfSpace(spaces, tab.space),
                                 std::string(profile));
}

std::vector<ArchivedTab> ArchiveOfProfile(std::vector<ArchivedTab> archive,
                                          const std::vector<Space>& spaces,
                                          std::string_view profile) {
  std::erase_if(archive, [&](const ArchivedTab& tab) {
    return !ListsArchivedTab(tab, spaces, profile);
  });
  return archive;
}

bool IsArchivedTabOf(const ArchivedTab& tab,
                     const std::vector<Space>& spaces,
                     std::string_view profile) {
  return core::archive_is_of(tab.profile, ProfileOfSpace(spaces, tab.space), std::string(profile));
}

bool TakesSyncedTab(const ArchivedTab& tab,
                    const std::vector<ArchivedTab>& archive,
                    const std::vector<Space>& spaces,
                    std::string_view profile) {
  const auto here = std::ranges::find(archive, tab.id, &ArchivedTab::id);
  return core::archive_takes_synced(ProfileOfSpace(spaces, tab.space), here != archive.end(),
                                    here == archive.end() ? std::string() : here->profile,
                                    std::string(profile));
}

bool TodayTabInUse(const TodayTabState& tab) {
  return tab.shown || tab.in_shown_split || tab.audible || tab.asks_before_leaving;
}

}  // namespace lb

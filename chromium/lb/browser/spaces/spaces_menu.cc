// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/spaces/spaces_menu.h"

#include "base/strings/utf_string_conversions.h"
#include "chrome/common/chrome_constants.h"
#include "url/gurl.h"

namespace lb {

std::u16string SpaceMenuLabel(const Space& space) {
  std::u16string label = base::UTF8ToUTF16(space.icon + "  " + space.name);
  if (space.profile != chrome::kInitialProfile && !space.profile_name.empty()) {
    label += u" (" + space.profile_name + u")";
  }
  return label;
}

std::vector<SpacesMenuEntry> SpacesMenuEntries(const std::vector<Space>& spaces,
                                               size_t active,
                                               bool is_private) {
  using Kind = SpacesMenuEntry::Kind;
  std::vector<SpacesMenuEntry> entries;
  for (size_t i = 0; i < spaces.size(); ++i) {
    SpacesMenuEntry entry;
    entry.space = spaces[i].id;
    entry.label = SpaceMenuLabel(spaces[i]);
    entry.checked = i == active;
    entry.number = i < 9 ? static_cast<int>(i) + 1 : 0;
    entries.push_back(std::move(entry));
  }
  if (is_private) {
    return entries;
  }
  entries.push_back({.kind = Kind::kSeparator});
  entries.push_back({.kind = Kind::kArchivedTabs, .label = kArchivedTabsMenuItem});
  entries.push_back({.kind = Kind::kNewSpace, .label = kNewSpaceMenuItem});
  entries.push_back({.kind = Kind::kManageSpaces, .label = kManageSpacesMenuItem});
  return entries;
}

std::vector<SavedTab> NewSpaceTabs() {
  SavedTab welcome;
  welcome.url = GURL(kWelcomePageUrl);
  welcome.active = true;
  return {welcome};
}

std::optional<size_t> SpaceIndex(const std::vector<Space>& spaces, std::string_view id) {
  for (size_t i = 0; i < spaces.size(); ++i) {
    if (spaces[i].id == id) {
      return i;
    }
  }
  return std::nullopt;
}

}  // namespace lb

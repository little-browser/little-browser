// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SPACES_SPACES_MENU_H_
#define LB_BROWSER_SPACES_SPACES_MENU_H_

#include <cstddef>
#include <optional>
#include <string>
#include <string_view>
#include <vector>

#include "lb/browser/spaces/space_model.h"

namespace lb {

// The Spaces menu (docs/ux.md §5): the macOS menu bar's Spaces menu, in place of Chromium's
// Profiles menu, and the ⋮ menu's Spaces submenu, in place of its Profile submenu. Profiles are
// managed in Settings.

inline constexpr char16_t kSpacesMenuTitle[] = u"Spaces";
inline constexpr char16_t kArchivedTabsMenuItem[] = u"Archived Tabs…";
inline constexpr char16_t kNewSpaceMenuItem[] = u"New Space…";
inline constexpr char16_t kManageSpacesMenuItem[] = u"Manage Spaces…";

struct SpacesMenuEntry {
  enum class Kind { kSpace, kSeparator, kArchivedTabs, kNewSpace, kManageSpaces };
  Kind kind = Kind::kSpace;
  std::string space;  // kSpace: its id, found again when chosen (the spaces may change meanwhile)
  std::u16string label;
  bool checked = false;  // kSpace: the space the window shows
  int number = 0;        // kSpace: its 1…9 key (space_keys.h's modifiers), 0 for none
  bool operator==(const SpacesMenuEntry&) const = default;
};

// How a menu names `space` (with its profile's name filled in): its icon and name, and its
// profile's name outside the default profile, so that two spaces of the same name in two profiles
// can be told apart. The Spaces menu and Move Tab to Space ▸ use it.
std::u16string SpaceMenuLabel(const Space& space);

// The menu for a window showing space `active` of `spaces` (with their profile names filled in):
// every space in order, its icon and name (and its profile's name, outside the default profile),
// the shown one ticked and the first nine with their keys; then Archived Tabs… (docs/ux.md §6),
// New Space… and Manage Spaces….
// A private window has its one space and nothing to change about it.
std::vector<SpacesMenuEntry> SpacesMenuEntries(const std::vector<Space>& spaces,
                                               size_t active,
                                               bool is_private);

// The tabs New Space… starts a space with: the welcome page, as the browser's first window does
// (docs/ux.md §5), shown. Desktop only: Android's new space opens on its home.
std::vector<SavedTab> NewSpaceTabs();

// The index of the space with `id` in `spaces`: where a menu's chosen space is now; none if it is
// gone.
std::optional<size_t> SpaceIndex(const std::vector<Space>& spaces, std::string_view id);

}  // namespace lb

#endif  // LB_BROWSER_SPACES_SPACES_MENU_H_

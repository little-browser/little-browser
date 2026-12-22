// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SPACES_SPACE_STORE_H_
#define LB_BROWSER_SPACES_SPACE_STORE_H_

#include <map>
#include <optional>
#include <set>
#include <string>
#include <string_view>
#include <vector>

#include "base/values.h"
#include "lb/browser/spaces/space_model.h"

class PrefService;

namespace lb {

// The spaces and their saved tabs in Local State (lb.spaces, lb.space_tabs), read and written the
// same way on every platform: the desktop's sidebar and Android's shell (SpaceStore.java) share
// them. `local_state` has lb_prefs.h's Local State prefs registered. Unit tested in
// space_store_unittest.cc.

// The spaces, in order, skipping malformed entries. A space without a profile gets
// `fallback_profile`; profile_name is left empty.
std::vector<Space> ReadSpaces(const PrefService& local_state, std::string_view fallback_profile);

// The spaces, in order, each with its profile's directory: one saved without a profile is the
// first profile's ("Default", Chromium's chrome::kInitialProfile), as wherever spaces are shown.
// What sync reads, so such a space syncs like the others.
std::vector<Space> ReadSpacesWithProfiles(const PrefService& local_state);

// Adds `space` after the others.
void AppendSpace(PrefService& local_state, const Space& space);

// Sets one saved field ("name", "icon", "hue", "profile") of the space with `id`; nothing if there
// is no such space.
void SetSpaceField(PrefService& local_state, std::string_view id, std::string_view key,
                   base::Value value);

// Moves the space with `id` to `index` in the spaces' order (ReadSpaces's), the others keeping
// theirs; an index past the end moves it to the end. Nothing if there is no such space. The order
// is the footer's, the menus' and Ctrl+1…9's (docs/ux.md §5).
void MoveSpace(PrefService& local_state, std::string_view id, size_t index);

// Removes the space with `id` and its saved tabs. Its archived tabs stay, with its profile
// (ArchivedTab::profile).
void RemoveSpace(PrefService& local_state, std::string_view id);

// Gives the space with `id` the id `new_id`, its saved tabs and its archived tabs going with it,
// in its place in the order (when it meets another device's space, docs/design.md §8.3).
// Nothing, and false, if there is no such space or `new_id` is empty or another space's.
bool RenameSpace(PrefService& local_state, std::string_view id, std::string_view new_id);

// A profile's last active space (its prefs' lb.active_space) follows the space with `id` to
// `new_id` (RenameSpace): true when it was that space. `profile_prefs` has lb_prefs.h's profile
// prefs registered.
bool FollowRenamedSpace(PrefService& profile_prefs, std::string_view id, std::string_view new_id);

// Removes every space of profile `dir` (as RemoveSpace), when that profile is deleted, and its
// archived tabs, also those of spaces deleted before it (IsArchivedTabOf).
void RemoveSpacesOfProfile(PrefService& local_state, std::string_view dir);

// The saved tabs of the space with `id`, in order; none if it has none saved.
std::vector<SavedTab> ReadSpaceTabs(const PrefService& local_state, std::string_view id);

// Saves `tabs` as the tabs of the space with `id`. An unchanged list isn't written again, so
// observers of Local State aren't woken for nothing, and nor is a space that doesn't exist (a
// removed space's closing window): returns whether it was written.
bool WriteSpaceTabs(PrefService& local_state, std::string_view id,
                    const std::vector<SavedTab>& tabs);

// Sync changed the saved tabs of the space with `id` (they were `before`) while no window has it:
// remembers so, and which tabs went. A window that later comes back on the space with the tabs of
// an older session takes it once, and shows what sync changed instead of saving over it; null when
// sync changed nothing.
void NoteSyncedUnshown(PrefService& local_state, std::string_view id,
                       const std::vector<SavedTab>& before);
std::optional<std::set<std::string>> TakeSyncedUnshown(PrefService& local_state,
                                                       std::string_view id);

// Android: the tabs a window saved for its space with `id`, by Chromium's tab id, with their sync
// ids, written with its saved tabs. Chromium restores the window's tabs by those ids, so a restored
// tab is known whatever page it shows, and one no saved tab is any more was closed meanwhile.
void WriteWindowTabs(PrefService& local_state, std::string_view id,
                     const std::map<int, std::string>& tabs);
std::map<int, std::string> ReadWindowTabs(const PrefService& local_state, std::string_view id);

// Adds `tabs` to the saved tabs of the space with `id`, as MergeSavedTabs does.
void AddSpaceTabs(PrefService& local_state, std::string_view id,
                  const std::vector<SavedTab>& tabs);

// Adds `tabs`, moved into the space with `id` from elsewhere (Move Tab to Space, a page sent to a
// window that isn't up), to its saved tabs as MoveIntoSavedTabs does: the first is the tab it
// opens on.
void MoveIntoSpaceTabs(PrefService& local_state, std::string_view id,
                       const std::vector<SavedTab>& tabs);

}  // namespace lb

#endif  // LB_BROWSER_SPACES_SPACE_STORE_H_

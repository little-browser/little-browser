// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_PINNED_SYNC_H_
#define LB_BROWSER_SYNC_PINNED_SYNC_H_

#include <string>

namespace lb {

// What a platform's shell does for pinned tab sync: its windows hold the shown spaces' tabs, and
// write them to the saved tabs a moment after they change.
class PinnedSyncShell {
 public:
  virtual ~PinnedSyncShell() = default;
  // Writes now the saved tabs of every space whose save is pending, so sync works on what the
  // windows show.
  virtual void SaveShownSpaces() = 0;
  // Sync changed the pinned tabs among space `space_id`'s saved tabs: a window that shows the
  // space, or keeps its tabs, takes them (its pinned tabs become those, in their order).
  virtual void ShowSyncedPinnedTabs(const std::string& space_id) = 0;
  // Sync changed the today tabs among space `space_id`'s saved tabs: a window that shows the
  // space, or keeps its tabs, takes them (its today tabs and groups become those, in their
  // order).
  virtual void ShowSyncedTodayTabs(const std::string& space_id) = 0;
  // Space `space_id` took the id `new_id` (space_sync.h, meeting the group's spaces): a window
  // showing it shows it under its new id, its tabs unchanged.
  virtual void FollowSpace(const std::string& space_id, const std::string& new_id) = 0;
};

// The shell, set by the platform before sync starts (null: none). Not owned.
void SetPinnedSyncShell(PinnedSyncShell* shell);

// The shell's SaveShownSpaces and FollowSpace, for space sync; nothing without a shell.
void SaveShownSpacesForSync();
void FollowSpaceForSync(const std::string& space_id, const std::string& new_id);

// Pinned tabs and pinned groups, and today tabs and today groups, follow sync (docs/design.md
// section 8.3; docs/ux.md section 15): each space's saved pinned tabs (Local State
// lb.space_tabs) are mirrored into pinned_tab and pinned_group records while Spaces and pinned
// tabs syncs, and its today tabs into today_tab and today_group records while Open tabs and
// groups does, whose `space` is the space's id (pinned_records.h), and the records are applied
// back, so every device has the same tabs and groups in each space. What a
// tab shows now, whether it sleeps, the active tab, split views and whether a group is collapsed
// stay on each device. A saved today tab without a sync id gets one before it goes up.
//
// A space whose pinned or today tabs changed goes up a second later (adds, moves, edits; a tab
// or group gone here is deleted). Before records are applied, the shell saves what its windows
// show.
//
// Starts with sync (sync_service.cc). UI thread only.
void StartPinnedSync();

}  // namespace lb

#endif  // LB_BROWSER_SYNC_PINNED_SYNC_H_

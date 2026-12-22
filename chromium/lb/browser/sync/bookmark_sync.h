// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_BOOKMARK_SYNC_H_
#define LB_BROWSER_SYNC_BOOKMARK_SYNC_H_

namespace lb {

// Bookmarks follow sync (docs/design.md section 8.3, 8.9): each profile's bookmark model is
// mirrored into bookmark and bookmark-folder records, with the profile's sync id
// (sync_profiles.h) in their `profile` field, and records from other devices are applied back to
// it. Chromium's model stays the source of truth: the bookmarks bar on desktop and the mobile
// bookmarks on Android are the top level; a bookmark's record id is the node's UUID.
//
// - A local change exports the profile's tree a second later: what differs from the tree last
//   exported or applied (lb-core's Engine::mirror_local) goes up, a node gone since as a delete, so
//   a device that just doesn't have another device's bookmarks yet never deletes them.
// - Records from other devices are applied as the tree lb-core's mirror describes, without
//   echoing back.
//
// Starts with sync (sync_service.cc), for every loaded profile and each one loaded later. UI
// thread only.
void StartBookmarkSync();

// The bookmarks and folders that sync in this device's loaded profiles (whether it has its own,
// before it joins a group).
int CountSyncedBookmarks();

}  // namespace lb

#endif  // LB_BROWSER_SYNC_BOOKMARK_SYNC_H_

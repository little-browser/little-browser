// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_PROFILE_SYNC_H_
#define LB_BROWSER_SYNC_PROFILE_SYNC_H_

#include <string>

class ProfileAttributesEntry;

namespace lb {

// The browser's profiles mirrored into records and back (docs/design.md §8.3; the rules are
// lb-core's sync/profiles.rs). Each profile is a record with its name, under its sync id
// (sync_profiles.h).
//
// Once this device has read the group (after joining it or starting it, and at every start
// after), its profiles meet the group's: one the group doesn't know takes the id of the group's
// profile with its name, so every device's "Personal" is one profile. Only then do the other
// mirrors (bookmarks, spaces, pinned tabs) run (SyncService::ready()), so their records name the
// group's profiles. From then on a profile made, renamed or deleted on one device is on the
// others; one this device can't delete (the shell says) goes up again as a new profile.

// What the platform does with its profiles for sync: on macOS the sidebar's, on Android the
// phone shell's through JNI.
class ProfileSyncShell {
 public:
  virtual ~ProfileSyncShell() = default;
  // Makes a profile named `name` and returns its directory ("Profile 3") at once, its entry in
  // Chromium's ProfileAttributesStorage made; empty if it can't.
  virtual std::string CreateProfile(const std::u16string& name) = 0;
  // Deletes the profile in directory `dir` with its spaces and windows, as Settings does; false
  // if it can't be deleted here (the last one, or Android's first).
  virtual bool DeleteProfile(const std::string& dir) = 0;
};

// The shell; null until it starts, and for tests.
void SetProfileSyncShell(ProfileSyncShell* shell);

// The name a profile has in its record: its own, or "Personal" for the first profile while it
// has Chromium's default name.
std::u16string SyncedProfileName(const ProfileAttributesEntry& entry);

// Starts mirroring (StartSync). Safe to call more than once.
void StartProfileSync();

}  // namespace lb

#endif  // LB_BROWSER_SYNC_PROFILE_SYNC_H_

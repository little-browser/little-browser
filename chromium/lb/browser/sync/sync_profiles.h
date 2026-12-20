// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SYNC_PROFILES_H_
#define LB_BROWSER_SYNC_SYNC_PROFILES_H_

#include <optional>
#include <string>
#include <string_view>

#include "base/memory/raw_ref.h"

class PrefService;

namespace lb {

// Each profile's id in sync records (its own record's, and bookmarks' and spaces' `profile`
// field), kept in Local State `lb.sync_profiles` by the profile's directory name ("Default",
// "Profile 1"), so it is known without loading the profile. Profile sync (profile_sync.h) gives a
// profile the group's id for it. Unit tested in sync_profiles_unittest.cc.

// The id of the profile in directory `dir`, made on first use.
std::string SyncProfileId(PrefService& local_state, std::string_view dir);

// The same without making one: nullopt for a profile that has none, as a deleted one.
std::optional<std::string> FindSyncProfileId(const PrefService& local_state, std::string_view dir);

// Gives the profile in directory `dir` the sync id `id`.
void SetSyncProfileId(PrefService& local_state, std::string_view dir, std::string_view id);

// Gives the profile in directory `dir` a new sync id, and returns it.
std::string NewSyncProfileId(PrefService& local_state, std::string_view dir);

// Forgets the sync id of the profile in directory `dir` (it was deleted).
void ForgetSyncProfileId(PrefService& local_state, std::string_view dir);

// The profile in directory `dir` was made by sync, from another device's: it was set up there.
void MarkProfileMadeBySync(PrefService& local_state, std::string_view dir);
bool ProfileMadeBySync(const PrefService& local_state, std::string_view dir);

// Whether a profile whose creation failed leaves the list: not one sync made. Taking that away
// would delete the group's record of it, and the profile on every other device; it is made when it
// is next opened instead.
bool DropsProfileNotCreated(const PrefService& local_state, std::string_view dir);

// Whether sync answers a first-run question for the profile in `dir`, so it isn't asked: one sync
// made, with Settings syncing (its search engine comes from the other device), or with Extensions
// syncing (its password manager does).
bool SyncAnswersSearchChoice(const PrefService& local_state, std::string_view dir);
bool SyncAnswersPasswordManagerChoice(const PrefService& local_state, std::string_view dir);

// The directory of the profile with sync id `id`; nullopt for a profile this browser doesn't
// have (another device's).
std::optional<std::string> ProfileDirForSyncId(const PrefService& local_state, std::string_view id);

// The sync id a mirror of the profile in directory `dir` reads and writes records under, made on
// first use. It changes when the profile takes the group's, and ends when the profile is deleted,
// which a loaded profile's mirror, or one Chromium loads in order to delete, outlives.
class SyncScope {
 public:
  SyncScope(PrefService& local_state, std::string dir);
  SyncScope(const SyncScope&) = delete;
  SyncScope& operator=(const SyncScope&) = delete;
  ~SyncScope();

  // As last taken.
  const std::string& id() const { return id_; }
  // Takes the profile's id if it has another now, and says whether it did. Not a deleted one's.
  bool Take();
  // The profile was deleted: its mirror does nothing any more, so nothing of it goes up again
  // under a new id, or comes back here from the records.
  bool gone() const;
  // Whether `id()` is still the profile's: else records asked for under it aren't its any more.
  bool current() const;

 private:
  const raw_ref<PrefService> local_state_;
  const std::string dir_;
  std::string id_;
};

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SYNC_PROFILES_H_

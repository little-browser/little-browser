// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SYNC_PROFILES_H_
#define LB_BROWSER_SYNC_SYNC_PROFILES_H_

#include <optional>
#include <string>
#include <string_view>

class PrefService;

namespace lb {

// Each profile's id in sync records (its own record's, and bookmarks' and spaces' `profile`
// field), kept in Local State `lb.sync_profiles` by the profile's directory name ("Default",
// "Profile 1"), so it is known without loading the profile. Profile sync (profile_sync.h) gives a
// profile the group's id for it. Unit tested in sync_profiles_unittest.cc.

// The id of the profile in directory `dir`, made on first use.
std::string SyncProfileId(PrefService& local_state, std::string_view dir);

// Gives the profile in directory `dir` the sync id `id`.
void SetSyncProfileId(PrefService& local_state, std::string_view dir, std::string_view id);

// Gives the profile in directory `dir` a new sync id, and returns it.
std::string NewSyncProfileId(PrefService& local_state, std::string_view dir);

// Forgets the sync id of the profile in directory `dir` (it was deleted).
void ForgetSyncProfileId(PrefService& local_state, std::string_view dir);

// The profile in directory `dir` was made by sync, from another device's: it was set up there.
void MarkProfileMadeBySync(PrefService& local_state, std::string_view dir);
bool ProfileMadeBySync(const PrefService& local_state, std::string_view dir);

// Whether sync answers a first-run question for the profile in `dir`, so it isn't asked: one sync
// made, with Settings syncing (its search engine comes from the other device), or with Extensions
// syncing (its password manager does).
bool SyncAnswersSearchChoice(const PrefService& local_state, std::string_view dir);
bool SyncAnswersPasswordManagerChoice(const PrefService& local_state, std::string_view dir);

// The directory of the profile with sync id `id`; nullopt for a profile this browser doesn't
// have (another device's).
std::optional<std::string> ProfileDirForSyncId(const PrefService& local_state, std::string_view id);

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SYNC_PROFILES_H_

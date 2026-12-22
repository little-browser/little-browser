// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SYNC_DATA_H_
#define LB_BROWSER_SYNC_SYNC_DATA_H_

#include <array>
#include <cstdint>
#include <optional>
#include <string>
#include <string_view>

#include "base/time/time.h"
#include "build/build_config.h"

class PrefService;

namespace lb {

// The kinds of data this device syncs or not, each with a switch in Settings → Sync (docs/ux.md
// section 15, docs/design.md section 8.9). Every kind is on until turned off. Profiles always
// sync: every other kind is kept by profile. The values are Android's (Sync.java's DATA_*).
enum class SyncData {
  kBookmarks = 0,
  kSpaces = 1,    // spaces, their pinned tabs and pinned groups
  kOpenTabs = 2,  // today tabs and groups, and archived tabs
  kSettings = 3,
  kAddresses = 4,   // autofill addresses
  kHistory = 5,     // the last 30 days
  kExtensions = 6,  // the list of Chrome Web Store extensions; desktop only
};

// The kinds this platform has, in the order Settings shows them. Android has no extensions.
#if BUILDFLAG(IS_ANDROID)
inline constexpr std::array<SyncData, 6> kSyncData = {
    SyncData::kBookmarks, SyncData::kSpaces,    SyncData::kOpenTabs,
    SyncData::kSettings,  SyncData::kAddresses, SyncData::kHistory};
#else
inline constexpr std::array<SyncData, 7> kSyncData = {
    SyncData::kBookmarks, SyncData::kSpaces,  SyncData::kOpenTabs,  SyncData::kSettings,
    SyncData::kAddresses, SyncData::kHistory, SyncData::kExtensions};
#endif

// The two parts of a space's tabs, each with its own switch: the pinned tabs (kSpaces) and the
// today tabs (kOpenTabs).
struct SyncTabParts {
  bool pinned = false;
  bool today = false;
  friend bool operator==(const SyncTabParts&, const SyncTabParts&) = default;
};

// A space's tabs, each part in lb-core's pinned::tabs_to_json format: "" for a part that doesn't
// sync here.
struct SyncSpaceTabs {
  std::string pinned;
  std::string today;
  friend bool operator==(const SyncSpaceTabs&, const SyncSpaceTabs&) = default;
};

// Its name in Local State.
std::string_view SyncDataName(SyncData data);
// The kind with the value `value` (from Android), if there is one.
std::optional<SyncData> SyncDataFromValue(int value);

// Whether this device syncs `data`, and turning it on or off. A kind turned off stays as it is on
// this device and in the group; turned on again, this device's copy goes up and meets the group's
// (sync_start.h).
bool SyncsData(const PrefService& local_state, SyncData data);
void SetSyncsData(PrefService& local_state, SyncData data, bool on);

// When this device last synced: the end of its last check that reached its route. Null before the
// first, and once sync is off.
base::Time LastSynced(const PrefService& local_state);
void SetLastSynced(PrefService& local_state, base::Time when);
// What forgetting the group (turning sync off, or forgetting after this device was removed) clears
// in Local State: when it last synced, and what joining to replace this device's copy left. The
// switches stay.
void ForgetSyncGroup(PrefService& local_state);
// Whether each mirror's next first sync takes the group's copy in place of this device's
// (SyncService::SendsOwnCopy): after joining to replace this device's copy, and once back after
// over a year away; not after joining to keep it.
void SetReplacingOwnCopy(PrefService& local_state, bool replacing);
// Whether what `prefs` (Local State, or a profile's preferences) had saved was lost: its file was
// missing or couldn't be read as the browser started, and Chromium began a new one. The bases of
// the mirrors over them (docs/design.md §8.3) are of what it had: against them, everything would
// look deleted or changed here. So too for a new browser or profile, which has no bases.
bool PrefsLost(const PrefService& prefs);
// What this device's row in the list of devices says about when it last synced: the later of its
// read marker's time (`marker_ms`, renewed at most every 10 minutes) and `last_synced`.
std::optional<int64_t> ThisDeviceLastSyncedMs(std::optional<int64_t> marker_ms,
                                              base::Time last_synced);

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SYNC_DATA_H_

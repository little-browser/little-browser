// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_data.h"

#include <algorithm>
#include <optional>
#include <string_view>

#include "base/values.h"
#include "components/prefs/pref_service.h"
#include "components/prefs/scoped_user_pref_update.h"
#include "lb/browser/prefs/lb_prefs.h"

namespace lb {

std::string_view SyncDataName(SyncData data) {
  switch (data) {
    case SyncData::kBookmarks:
      return "bookmarks";
    case SyncData::kSpaces:
      return "spaces";
    case SyncData::kOpenTabs:
      return "open_tabs";
    case SyncData::kSettings:
      return "settings";
    case SyncData::kAddresses:
      return "addresses";
    case SyncData::kHistory:
      return "history";
    case SyncData::kExtensions:
      return "extensions";
  }
  return "";
}

std::optional<SyncData> SyncDataFromValue(int value) {
  for (SyncData data : kSyncData) {
    if (static_cast<int>(data) == value) {
      return data;
    }
  }
  return std::nullopt;
}

bool SyncsData(const PrefService& local_state, SyncData data) {
  if (!std::ranges::contains(kSyncData, data)) {
    return false;  // not on this platform
  }
  // Every kind syncs until it is turned off.
  return !std::ranges::contains(local_state.GetList(kSyncOffPref), base::Value(SyncDataName(data)));
}

void SetSyncsData(PrefService& local_state, SyncData data, bool on) {
  ScopedListPrefUpdate off(&local_state, kSyncOffPref);
  const base::Value name(SyncDataName(data));
  off->EraseValue(name);
  if (!on) {
    off->Append(name.Clone());
  }
}

base::Time LastSynced(const PrefService& local_state) {
  return local_state.GetTime(kSyncLastSyncedPref);
}

void SetLastSynced(PrefService& local_state, base::Time when) {
  if (when.is_null()) {
    local_state.ClearPref(kSyncLastSyncedPref);
  } else {
    local_state.SetTime(kSyncLastSyncedPref, when);
  }
}

void ForgetSyncGroup(PrefService& local_state) {
  SetLastSynced(local_state, base::Time());
  local_state.ClearPref(kSyncReplacingPref);
}

void SetReplacingOwnCopy(PrefService& local_state, bool replacing) {
  if (replacing) {
    local_state.SetString(kSyncReplacingPref, "{}");
  } else {
    local_state.ClearPref(kSyncReplacingPref);
  }
}

bool PrefsLost(const PrefService& prefs) {
  const PrefService::PrefInitializationStatus status = prefs.GetInitializationStatus();
  return status == PrefService::INITIALIZATION_STATUS_CREATED_NEW_PREF_STORE ||
         status == PrefService::INITIALIZATION_STATUS_ERROR;
}

std::optional<int64_t> ThisDeviceLastSyncedMs(std::optional<int64_t> marker_ms,
                                              base::Time last_synced) {
  if (last_synced.is_null()) {
    return marker_ms;
  }
  const int64_t ms = last_synced.InMillisecondsSinceUnixEpoch();
  return marker_ms && *marker_ms > ms ? marker_ms : std::optional<int64_t>(ms);
}

}  // namespace lb

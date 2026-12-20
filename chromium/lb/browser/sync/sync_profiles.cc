// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_profiles.h"

#include <algorithm>
#include <optional>
#include <string>
#include <string_view>
#include <utility>

#include "base/rand_util.h"
#include "base/strings/string_number_conversions.h"
#include "base/values.h"
#include "components/prefs/pref_service.h"
#include "components/prefs/scoped_user_pref_update.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/sync/sync_data.h"

namespace lb {

std::string SyncProfileId(PrefService& local_state, std::string_view dir) {
  std::optional<std::string> id = FindSyncProfileId(local_state, dir);
  return id ? *std::move(id) : NewSyncProfileId(local_state, dir);
}

std::optional<std::string> FindSyncProfileId(const PrefService& local_state, std::string_view dir) {
  const std::string* id = local_state.GetDict(kSyncProfilesPref).FindString(dir);
  return id ? std::make_optional(*id) : std::nullopt;
}

void SetSyncProfileId(PrefService& local_state, std::string_view dir, std::string_view id) {
  ScopedDictPrefUpdate(&local_state, kSyncProfilesPref)->Set(dir, id);
}

std::string NewSyncProfileId(PrefService& local_state, std::string_view dir) {
  const std::string id = base::HexEncodeLower(base::RandBytesAsVector(16));
  SetSyncProfileId(local_state, dir, id);
  return id;
}

void ForgetSyncProfileId(PrefService& local_state, std::string_view dir) {
  ScopedDictPrefUpdate(&local_state, kSyncProfilesPref)->Remove(dir);
  ScopedListPrefUpdate(&local_state, kSyncMadeProfilesPref)->EraseValue(base::Value(dir));
}

void MarkProfileMadeBySync(PrefService& local_state, std::string_view dir) {
  if (!ProfileMadeBySync(local_state, dir)) {
    ScopedListPrefUpdate(&local_state, kSyncMadeProfilesPref)->Append(dir);
  }
}

bool ProfileMadeBySync(const PrefService& local_state, std::string_view dir) {
  return std::ranges::contains(local_state.GetList(kSyncMadeProfilesPref), base::Value(dir));
}

bool DropsProfileNotCreated(const PrefService& local_state, std::string_view dir) {
  return !ProfileMadeBySync(local_state, dir);
}

bool SyncAnswersSearchChoice(const PrefService& local_state, std::string_view dir) {
  return ProfileMadeBySync(local_state, dir) && SyncsData(local_state, SyncData::kSettings);
}

bool SyncAnswersPasswordManagerChoice(const PrefService& local_state, std::string_view dir) {
  return ProfileMadeBySync(local_state, dir) && SyncsData(local_state, SyncData::kExtensions);
}

std::optional<std::string> ProfileDirForSyncId(const PrefService& local_state,
                                               std::string_view id) {
  for (const auto [dir, value] : local_state.GetDict(kSyncProfilesPref)) {
    if (value.is_string() && value.GetString() == id) {
      return dir;
    }
  }
  return std::nullopt;
}

SyncScope::SyncScope(PrefService& local_state, std::string dir)
    : local_state_(local_state), dir_(std::move(dir)), id_(SyncProfileId(local_state, dir_)) {}

SyncScope::~SyncScope() = default;

bool SyncScope::Take() {
  std::optional<std::string> id = FindSyncProfileId(*local_state_, dir_);
  if (!id || *id == id_) {
    return false;
  }
  id_ = *std::move(id);
  return true;
}

bool SyncScope::gone() const {
  return !FindSyncProfileId(*local_state_, dir_);
}

bool SyncScope::current() const {
  return FindSyncProfileId(*local_state_, dir_) == id_;
}

}  // namespace lb

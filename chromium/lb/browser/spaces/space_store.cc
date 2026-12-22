// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/spaces/space_store.h"

#include <algorithm>
#include <map>
#include <optional>
#include <set>
#include <string>
#include <utility>

#include "base/strings/string_number_conversions.h"
#include "components/prefs/pref_service.h"
#include "components/prefs/scoped_user_pref_update.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/spaces/archive_rules.h"
#include "lb/browser/spaces/archive_store.h"

namespace lb {

namespace {

bool HasId(const base::Value& entry, std::string_view id) {
  const std::string* value = entry.is_dict() ? entry.GetDict().FindString("id") : nullptr;
  return value && *value == id;
}

// Whether `entry` is a space ReadSpaces reads, with an id.
bool IsSpace(const base::Value& entry) {
  return entry.is_dict() && SpaceFromDict(entry.GetDict(), "").has_value();
}

bool Exists(const PrefService& local_state, std::string_view id) {
  return std::ranges::any_of(local_state.GetList(kSpacesPref), [&](const base::Value& entry) {
    return IsSpace(entry) && HasId(entry, id);
  });
}

// Runs `change` on each archived tab of the space with `id`.
void ChangeArchivedTabs(PrefService& local_state,
                        std::string_view id,
                        base::FunctionRef<void(ArchivedTab&)> change) {
  std::vector<ArchivedTab> archive = ReadArchive(local_state, base::Time());
  bool changed = false;
  for (ArchivedTab& tab : archive) {
    if (tab.space == id) {
      change(tab);
      changed = true;
    }
  }
  if (changed) {
    WriteArchive(local_state, archive);
  }
}

base::ListValue ToRecords(const std::vector<SavedTab>& tabs) {
  base::ListValue records;
  for (const SavedTab& tab : tabs) {
    records.Append(SavedTabToDict(tab));
  }
  return records;
}

}  // namespace

std::vector<Space> ReadSpaces(const PrefService& local_state, std::string_view fallback_profile) {
  std::vector<Space> spaces;
  for (const base::Value& value : local_state.GetList(kSpacesPref)) {
    std::optional<Space> space =
        value.is_dict() ? SpaceFromDict(value.GetDict(), fallback_profile) : std::nullopt;
    if (space) {
      spaces.push_back(std::move(*space));
    }
  }
  return spaces;
}

std::vector<Space> ReadSpacesWithProfiles(const PrefService& local_state) {
  return ReadSpaces(local_state, "Default");  // chrome::kInitialProfile
}

void AppendSpace(PrefService& local_state, const Space& space) {
  ScopedListPrefUpdate(local_state, kSpacesPref)->Append(SpaceToDict(space));
}

void SetSpaceField(PrefService& local_state, std::string_view id, std::string_view key,
                   base::Value value) {
  ScopedListPrefUpdate update(local_state, kSpacesPref);
  for (base::Value& entry : *update) {
    if (HasId(entry, id)) {
      entry.GetDict().Set(key, std::move(value));
      return;
    }
  }
}

void MoveSpace(PrefService& local_state, std::string_view id, size_t index) {
  const base::ListValue& list = local_state.GetList(kSpacesPref);
  // The spaces' places in the list, which may hold entries ReadSpaces skips.
  std::vector<size_t> places;
  std::optional<size_t> from;
  for (size_t i = 0; i < list.size(); ++i) {
    if (IsSpace(list[i])) {
      if (HasId(list[i], id)) {
        from = places.size();
      }
      places.push_back(i);
    }
  }
  if (!from) {
    return;
  }
  index = std::min(index, places.size() - 1);
  if (index == *from) {
    return;
  }
  ScopedListPrefUpdate update(local_state, kSpacesPref);
  base::Value moved = (*update)[places[*from]].Clone();
  update->erase(update->begin() + places[*from]);
  // Moving up, it goes where the space at `index` was, before it; moving down, after it, which
  // the erase moved one place up: the same place in the list either way.
  update->Insert(update->begin() + places[index], std::move(moved));
}

void RemoveSpace(PrefService& local_state, std::string_view id) {
  const std::vector<Space> spaces = ReadSpacesWithProfiles(local_state);
  const auto space = std::ranges::find(spaces, id, &Space::id);
  ScopedDictPrefUpdate(local_state, kSpaceTabsPref)->Remove(id);
  ScopedDictPrefUpdate(local_state, kSyncedUnshownPref)->Remove(id);
  ScopedDictPrefUpdate(local_state, kWindowTabsPref)->Remove(id);
  ScopedListPrefUpdate(local_state, kSpacesPref)->EraseIf([&](const base::Value& entry) {
    return HasId(entry, id);
  });
  // Its archived tabs stay, and are still its profile's. Last, so that who lists them then (the
  // Archived tabs list) finds the space gone.
  if (space != spaces.end()) {
    ChangeArchivedTabs(local_state, id,
                       [&](ArchivedTab& tab) { tab.profile = space->profile; });
  }
}

bool RenameSpace(PrefService& local_state, std::string_view id, std::string_view new_id) {
  if (new_id.empty() || !Exists(local_state, id) || Exists(local_state, new_id)) {
    return false;
  }
  {
    for (const char* pref : {kSpaceTabsPref, kSyncedUnshownPref, kWindowTabsPref}) {
      ScopedDictPrefUpdate spaces(local_state, pref);
      if (std::optional<base::Value> saved = spaces->Extract(id)) {
        spaces->Set(new_id, std::move(*saved));
      }
    }
  }
  {
    ScopedListPrefUpdate spaces(local_state, kSpacesPref);
    for (base::Value& entry : *spaces) {
      if (IsSpace(entry) && HasId(entry, id)) {
        entry.GetDict().Set("id", new_id);
      }
    }
  }
  // Its archived tabs are still its: they sync, show in search and restore into it.
  ChangeArchivedTabs(local_state, id,
                     [&](ArchivedTab& tab) { tab.space = std::string(new_id); });
  return true;
}

bool FollowRenamedSpace(PrefService& profile_prefs, std::string_view id, std::string_view new_id) {
  if (new_id.empty() || profile_prefs.GetString(kActiveSpacePref) != id) {
    return false;
  }
  profile_prefs.SetString(kActiveSpacePref, new_id);
  return true;
}

void RemoveSpacesOfProfile(PrefService& local_state, std::string_view dir) {
  const std::vector<Space> spaces = ReadSpacesWithProfiles(local_state);
  std::vector<ArchivedTab> archive = ReadArchive(local_state, base::Time());
  if (std::erase_if(archive,
                    [&](const ArchivedTab& tab) { return IsArchivedTabOf(tab, spaces, dir); })) {
    WriteArchive(local_state, archive);
  }
  for (const Space& space : spaces) {
    if (space.profile == dir) {
      RemoveSpace(local_state, space.id);
    }
  }
}

std::vector<SavedTab> ReadSpaceTabs(const PrefService& local_state, std::string_view id) {
  const base::ListValue* saved = local_state.GetDict(kSpaceTabsPref).FindList(id);
  return saved ? SavedTabsFromList(*saved) : std::vector<SavedTab>();
}

bool WriteSpaceTabs(PrefService& local_state, std::string_view id,
                    const std::vector<SavedTab>& tabs) {
  // A removed space's window may still save as it closes; that would keep its tabs forever.
  if (!Exists(local_state, id)) {
    return false;
  }
  base::ListValue records = ToRecords(tabs);
  if (const base::ListValue* old = local_state.GetDict(kSpaceTabsPref).FindList(id);
      old && *old == records) {
    return false;
  }
  ScopedDictPrefUpdate(local_state, kSpaceTabsPref)->Set(id, std::move(records));
  return true;
}

void NoteSyncedUnshown(PrefService& local_state, std::string_view id,
                       const std::vector<SavedTab>& before) {
  std::set<std::string> closed;
  if (const base::ListValue* noted =
          local_state.GetDict(kSyncedUnshownPref).FindList(id)) {
    for (const base::Value& entry : *noted) {
      closed.insert(entry.is_string() ? entry.GetString() : std::string());
    }
  }
  for (const SavedTab& tab : before) {
    closed.insert(tab.custom.sync_id);
  }
  for (const SavedTab& tab : ReadSpaceTabs(local_state, id)) {
    closed.erase(tab.custom.sync_id);
  }
  closed.erase(std::string());
  base::ListValue list;
  for (const std::string& tab : closed) {
    list.Append(tab);
  }
  ScopedDictPrefUpdate(local_state, kSyncedUnshownPref)->Set(id, std::move(list));
}

std::optional<std::set<std::string>> TakeSyncedUnshown(PrefService& local_state,
                                                       std::string_view id) {
  const base::ListValue* noted = local_state.GetDict(kSyncedUnshownPref).FindList(id);
  if (!noted) {
    return std::nullopt;
  }
  std::set<std::string> closed;
  for (const base::Value& entry : *noted) {
    if (entry.is_string()) {
      closed.insert(entry.GetString());
    }
  }
  ScopedDictPrefUpdate(local_state, kSyncedUnshownPref)->Remove(id);
  return closed;
}

void WriteWindowTabs(PrefService& local_state, std::string_view id,
                     const std::map<int, std::string>& tabs) {
  if (!Exists(local_state, id)) {
    return;
  }
  base::DictValue dict;
  for (const auto& [tab, sync_id] : tabs) {
    dict.Set(base::NumberToString(tab), sync_id);
  }
  const base::DictValue* old = local_state.GetDict(kWindowTabsPref).FindDict(id);
  if (!old || *old != dict) {
    ScopedDictPrefUpdate(local_state, kWindowTabsPref)->Set(id, std::move(dict));
  }
}

std::map<int, std::string> ReadWindowTabs(const PrefService& local_state, std::string_view id) {
  std::map<int, std::string> tabs;
  if (const base::DictValue* dict = local_state.GetDict(kWindowTabsPref).FindDict(id)) {
    for (const auto [key, value] : *dict) {
      int tab = 0;
      if (base::StringToInt(key, &tab) && value.is_string() && !value.GetString().empty()) {
        tabs[tab] = value.GetString();
      }
    }
  }
  return tabs;
}

void AddSpaceTabs(PrefService& local_state, std::string_view id,
                  const std::vector<SavedTab>& tabs) {
  WriteSpaceTabs(local_state, id, MergeSavedTabs(ReadSpaceTabs(local_state, id), tabs));
}

void MoveIntoSpaceTabs(PrefService& local_state, std::string_view id,
                       const std::vector<SavedTab>& tabs) {
  WriteSpaceTabs(local_state, id, MoveIntoSavedTabs(ReadSpaceTabs(local_state, id), tabs));
}

}  // namespace lb

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/spaces/space_store.h"

#include <algorithm>
#include <optional>
#include <string>
#include <utility>

#include "components/prefs/pref_service.h"
#include "components/prefs/scoped_user_pref_update.h"
#include "lb/browser/prefs/lb_prefs.h"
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
  ScopedDictPrefUpdate(local_state, kSpaceTabsPref)->Remove(id);
  ScopedListPrefUpdate(local_state, kSpacesPref)->EraseIf([&](const base::Value& entry) {
    return HasId(entry, id);
  });
}

bool RenameSpace(PrefService& local_state, std::string_view id, std::string_view new_id) {
  if (new_id.empty() || !Exists(local_state, id) || Exists(local_state, new_id)) {
    return false;
  }
  {
    ScopedDictPrefUpdate tabs(local_state, kSpaceTabsPref);
    if (std::optional<base::Value> saved = tabs->Extract(id)) {
      tabs->Set(new_id, std::move(*saved));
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
  std::vector<ArchivedTab> archive = ReadArchive(local_state, base::Time());
  bool archived = false;
  for (ArchivedTab& tab : archive) {
    if (tab.space == id) {
      tab.space = std::string(new_id);
      archived = true;
    }
  }
  if (archived) {
    WriteArchive(local_state, archive);
  }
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
  // A space saved without a profile is the first one's, which is never deleted.
  for (const Space& space : ReadSpaces(local_state, "")) {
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

void AddSpaceTabs(PrefService& local_state, std::string_view id,
                  const std::vector<SavedTab>& tabs) {
  WriteSpaceTabs(local_state, id, MergeSavedTabs(ReadSpaceTabs(local_state, id), tabs));
}

void MoveIntoSpaceTabs(PrefService& local_state, std::string_view id,
                       const std::vector<SavedTab>& tabs) {
  WriteSpaceTabs(local_state, id, MoveIntoSavedTabs(ReadSpaceTabs(local_state, id), tabs));
}

}  // namespace lb

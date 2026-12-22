// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/spaces/archive_store.h"

#include <algorithm>
#include <map>
#include <optional>
#include <utility>

#include "base/functional/function_ref.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/strings/utf_string_conversions.h"
#include "base/token.h"
#include "base/uuid.h"
#include "components/prefs/pref_service.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/spaces/archive_rules.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/core_bridge/tabs.rs.h"

namespace lb {

namespace {

int64_t Ms(base::Time time) {
  return time.is_null() ? 0 : time.InMillisecondsSinceUnixEpoch();
}

core::ArchivedTab ToCore(const ArchivedTab& tab) {
  return core::ArchivedTab{tab.id,
                           tab.url.spec(),
                           base::UTF16ToUTF8(tab.title),
                           base::UTF16ToUTF8(tab.name),
                           tab.space,
                           tab.group_id,
                           base::UTF16ToUTF8(tab.group_title),
                           tab.group_color,
                           Ms(tab.archived),
                           tab.profile};
}

ArchivedTab FromCore(const core::ArchivedTab& tab) {
  return ArchivedTab{std::string(tab.id),
                     GURL(std::string(tab.url)),
                     base::UTF8ToUTF16(std::string(tab.title)),
                     base::UTF8ToUTF16(std::string(tab.name)),
                     std::string(tab.space),
                     std::string(tab.group_id),
                     base::UTF8ToUTF16(std::string(tab.group_title)),
                     tab.group_color,
                     base::Time::FromMillisecondsSinceUnixEpoch(tab.archived_ms),
                     std::string(tab.profile)};
}

rust::Vec<core::ArchivedTab> ToCore(const std::vector<ArchivedTab>& archive) {
  rust::Vec<core::ArchivedTab> tabs;
  tabs.reserve(archive.size());
  for (const ArchivedTab& tab : archive) {
    tabs.push_back(ToCore(tab));
  }
  return tabs;
}

std::vector<ArchivedTab> FromCore(const rust::Vec<core::ArchivedTab>& archive) {
  std::vector<ArchivedTab> tabs;
  tabs.reserve(archive.size());
  for (const core::ArchivedTab& tab : archive) {
    ArchivedTab read = FromCore(tab);
    if (read.url.is_valid()) {
      tabs.push_back(std::move(read));
    }
  }
  return tabs;
}

// The local time zone's offset from UTC at `now`, in milliseconds.
int64_t UtcOffsetMs(base::Time now) {
  base::Time::Exploded local;
  now.LocalExplode(&local);
  base::Time as_utc;
  if (!base::Time::FromUTCExploded(local, &as_utc)) {
    return 0;
  }
  return (as_utc - now).InMilliseconds();
}

}  // namespace

AutoArchive GetAutoArchive(const PrefService& local_state) {
  return static_cast<AutoArchive>(core::archive_setting(local_state.GetInteger(kAutoArchivePref)));
}

void SetAutoArchive(PrefService& local_state, AutoArchive setting) {
  local_state.SetInteger(kAutoArchivePref, static_cast<int>(setting));
}

bool ShouldAskAutoArchive(const PrefService& local_state, bool off_the_record) {
  return core::ask_setting_question(off_the_record, local_state.GetBoolean(kAutoArchiveAskedPref));
}

void MarkAutoArchiveAsked(PrefService& local_state) {
  local_state.SetBoolean(kAutoArchiveAskedPref, true);
}

AutoArchive AutoArchiveInEffect(const PrefService& local_state) {
  return ShouldAskAutoArchive(local_state, /*off_the_record=*/false) ? AutoArchive::kNever
                                                                    : GetAutoArchive(local_state);
}

std::u16string ArchivedTab::DisplayTitle() const {
  if (!name.empty()) {
    return name;
  }
  return title.empty() ? base::UTF8ToUTF16(url.spec()) : title;
}

std::vector<ArchivedTab> ReadArchive(const PrefService& local_state, base::Time now) {
  const std::optional<std::string> json = base::WriteJson(local_state.GetList(kArchivePref));
  return FromCore(core::archive_read(json ? *json : std::string("[]"), Ms(now)));
}

void WriteArchive(PrefService& local_state, const std::vector<ArchivedTab>& archive) {
  const std::string json(core::archive_write(ToCore(archive)));
  std::optional<base::Value> list = base::JSONReader::Read(json, base::JSON_PARSE_RFC);
  if (!list || !list->is_list()) {
    return;
  }
  if (local_state.GetList(kArchivePref) != list->GetList()) {
    local_state.SetList(kArchivePref, std::move(*list).TakeList());
  }
}

void AddToArchive(PrefService& local_state,
                  const std::vector<ArchivedTab>& tabs,
                  base::Time now) {
  if (tabs.empty()) {
    return;
  }
  std::vector<ArchivedTab> archive = tabs;
  for (ArchivedTab& tab : ReadArchive(local_state, now)) {
    const bool again = std::ranges::any_of(tabs, [&](const ArchivedTab& t) { return t.id == tab.id; });
    if (!again) {
      archive.push_back(std::move(tab));
    }
  }
  WriteArchive(local_state, archive);
}

void RemoveFromArchive(PrefService& local_state, const std::vector<std::string>& ids) {
  std::vector<ArchivedTab> archive = ReadArchive(local_state, base::Time());
  std::erase_if(archive, [&](const ArchivedTab& tab) { return std::ranges::contains(ids, tab.id); });
  WriteArchive(local_state, archive);
}

void ClearArchive(PrefService& local_state) {
  local_state.SetList(kArchivePref, base::ListValue());
}

base::DictValue ArchiveItems(const std::vector<ArchivedTab>& archive) {
  std::optional<base::Value> items = base::JSONReader::Read(
      std::string(core::archive_items(ToCore(archive))), base::JSON_PARSE_RFC);
  if (!items || !items->is_dict()) {
    return base::DictValue();
  }
  return std::move(*items).TakeDict();
}

std::vector<ArchivedTab> ArchiveFromItems(const base::DictValue& items) {
  const std::optional<std::string> json = base::WriteJson(items);
  return FromCore(core::archive_from_items(json ? *json : std::string("{}")));
}

namespace {

// Profile `profile`'s tabs of `archive`.
std::vector<ArchivedTab> TabsOf(std::vector<ArchivedTab> archive,
                                const std::vector<Space>& spaces,
                                const std::string& profile) {
  std::erase_if(archive,
                [&](const ArchivedTab& tab) { return !IsArchivedTabOf(tab, spaces, profile); });
  return archive;
}

}  // namespace

base::DictValue ArchiveItemsOf(const PrefService& local_state, const std::string& profile,
                               base::Time now) {
  return ArchiveItems(
      TabsOf(ReadArchive(local_state, now), ReadSpacesWithProfiles(local_state), profile));
}

void SetArchiveItems(PrefService& local_state, const std::string& profile,
                     const base::DictValue& items, base::Time now) {
  const std::vector<ArchivedTab> archive = ReadArchive(local_state, now);
  const std::vector<Space> spaces = ReadSpacesWithProfiles(local_state);
  base::DictValue taken;
  for (const ArchivedTab& tab : ArchiveFromItems(items)) {
    if (TakesSyncedTab(tab, archive, spaces, profile)) {
      taken.Set(tab.id, items.Find(tab.id)->Clone());
    }
  }
  const std::vector<ArchivedTab> mine = TabsOf(archive, spaces, profile);
  const std::optional<std::string> json = base::WriteJson(taken);
  const std::vector<ArchivedTab> set = FromCore(
      core::archive_with_items(ToCore(mine), json ? *json : std::string("{}"), profile));
  if (set != mine) {
    AddToArchive(local_state, set, now);
  }
}

std::vector<ArchiveRow> ArchiveRows(const std::vector<ArchivedTab>& archive, base::Time now) {
  std::vector<ArchiveRow> rows;
  for (const core::ArchiveRow& row : core::archive_rows(ToCore(archive), Ms(now), UtcOffsetMs(now))) {
    ArchiveRow& added = rows.emplace_back();
    for (int64_t index : row.tabs) {
      added.tabs.push_back(static_cast<size_t>(index));
    }
    added.days_ago = static_cast<int>(row.days_ago);
  }
  return rows;
}

namespace {

rust::Vec<core::ArchiveTodayTab> RustTodayTabs(const std::vector<TodayTabUse>& tabs) {
  rust::Vec<core::ArchiveTodayTab> rust_tabs;
  for (const TodayTabUse& tab : tabs) {
    rust_tabs.push_back(core::ArchiveTodayTab{tab.group_id, Ms(tab.last_used), tab.in_use});
  }
  return rust_tabs;
}

}  // namespace

std::vector<bool> TodayTabsToArchive(const std::vector<TodayTabUse>& tabs,
                                     base::Time now,
                                     AutoArchive setting) {
  const rust::Vec<bool> go =
      core::archive_to_archive(RustTodayTabs(tabs), Ms(now), static_cast<int>(setting));
  return std::vector<bool>(go.begin(), go.end());
}

std::vector<bool> TodayTabsToArchiveNow(const std::vector<TodayTabUse>& tabs) {
  const rust::Vec<bool> go = core::archive_now(RustTodayTabs(tabs));
  return std::vector<bool>(go.begin(), go.end());
}

ArchivedTab ArchivedTabOf(const SavedTab& tab, const std::string& space,
                          const std::string& profile, base::Time now) {
  ArchivedTab archived;
  archived.id = tab.custom.sync_id.empty() ? base::Token::CreateRandom().ToString()
                                           : tab.custom.sync_id;
  archived.url = tab.url;
  archived.title = tab.title;
  archived.name = tab.custom.name;
  archived.space = space;
  archived.group_id = tab.group_id;
  archived.group_title = tab.group_title;
  archived.group_color = tab.group_color;
  archived.archived = now;
  archived.profile = profile;
  return archived;
}

std::vector<SavedTab> RestoredTabsOf(const std::vector<ArchivedTab>& tabs) {
  std::map<std::string, std::string> groups;  // archived group id to the new one
  std::vector<SavedTab> restored;
  for (const ArchivedTab& tab : tabs) {
    SavedTab& saved = restored.emplace_back();
    saved.url = tab.url;
    saved.title = tab.title;
    if (!tab.group_id.empty()) {
      auto [it, added] = groups.try_emplace(tab.group_id);
      if (added) {
        it->second = base::Token::CreateRandom().ToString();
      }
      saved.group_id = it->second;
    }
    saved.group_title = tab.group_title;
    saved.group_color = tab.group_color;
    saved.custom.name = tab.name;
    saved.custom.sync_id = base::Uuid::GenerateRandomV4().AsLowercaseString();
  }
  return restored;
}

SavedTab RestoredTabOf(const ArchivedTab& tab) {
  return RestoredTabsOf({tab}).front();
}

namespace {

// Archives the today tabs of space `space_id`'s saved tabs that `rule` picks; returns how many.
size_t ArchiveSavedTabsBy(
    PrefService& local_state,
    const std::string& space_id,
    base::Time now,
    base::FunctionRef<std::vector<bool>(const std::vector<TodayTabUse>&)> rule) {
  std::vector<SavedTab> tabs = ReadSpaceTabs(local_state, space_id);
  const std::vector<Space> spaces = ReadSpacesWithProfiles(local_state);
  const auto space = std::ranges::find(spaces, space_id, &Space::id);
  const std::string profile = space == spaces.end() ? std::string() : space->profile;
  std::vector<TodayTabUse> today;
  std::vector<size_t> today_at;
  for (size_t i = 0; i < tabs.size(); ++i) {
    // A blank tab stays, and keeps no group from going: as in a window.
    if (tabs[i].pinned || IsBlankTabUrl(tabs[i].url)) {
      continue;
    }
    if (tabs[i].last_used.is_null()) {
      tabs[i].last_used = now;
    }
    today.push_back({tabs[i].group_id, tabs[i].last_used, false});
    today_at.push_back(i);
  }
  const std::vector<bool> go = rule(today);
  std::vector<ArchivedTab> archived;
  std::vector<bool> remove(tabs.size(), false);
  for (size_t i = 0; i < go.size(); ++i) {
    if (go[i]) {
      archived.push_back(ArchivedTabOf(tabs[today_at[i]], space_id, profile, now));
      remove[today_at[i]] = true;
    }
  }
  std::vector<SavedTab> kept;
  for (size_t i = 0; i < tabs.size(); ++i) {
    if (!remove[i]) {
      kept.push_back(std::move(tabs[i]));
    }
  }
  // The space's active tab, if it went, is the first one left.
  if (!kept.empty() && std::ranges::none_of(kept, &SavedTab::active)) {
    kept.front().active = true;
  }
  WriteSpaceTabs(local_state, space_id, kept);
  AddToArchive(local_state, archived, now);
  return archived.size();
}

}  // namespace

size_t ArchiveSavedTabs(PrefService& local_state, const std::string& space_id, base::Time now) {
  return ArchiveSavedTabsBy(
      local_state, space_id, now, [&](const std::vector<TodayTabUse>& today) {
        return TodayTabsToArchive(today, now, AutoArchiveInEffect(local_state));
      });
}

size_t ArchiveSavedTabsNow(PrefService& local_state, const std::string& space_id, base::Time now) {
  return ArchiveSavedTabsBy(local_state, space_id, now, TodayTabsToArchiveNow);
}

}  // namespace lb

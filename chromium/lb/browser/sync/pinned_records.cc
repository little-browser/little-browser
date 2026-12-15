// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/pinned_records.h"

#include <algorithm>
#include <iterator>
#include <map>
#include <optional>
#include <set>
#include <utility>

#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/strings/utf_string_conversions.h"
#include "base/token.h"
#include "base/values.h"
#include "lb/browser/rust_strings.h"
#include "lb/core_bridge/sync.rs.h"

namespace lb {
namespace {

// The record ids and kinds of mirror nodes.
std::map<std::string, std::string> IdsOf(const std::string& nodes_json) {
  std::map<std::string, std::string> ids;
  std::optional<base::Value> nodes = base::JSONReader::Read(nodes_json, base::JSON_PARSE_RFC);
  if (!nodes || !nodes->is_list()) {
    return ids;
  }
  for (const base::Value& node : nodes->GetList()) {
    const base::DictValue* dict = node.GetIfDict();
    const std::string* id = dict ? dict->FindString("id") : nullptr;
    const std::string* kind = dict ? dict->FindString("kind") : nullptr;
    if (id && kind) {
      ids.emplace(*id, *kind);
    }
  }
  return ids;
}

std::vector<std::string> Specs(const std::vector<GURL>& urls) {
  std::vector<std::string> specs;
  specs.reserve(urls.size());
  for (const GURL& url : urls) {
    specs.push_back(url.spec());
  }
  return specs;
}

// A tab as lb-core's pinned::tabs_to_json has it.
base::DictValue TabJson(const GURL& link, const std::u16string& title, const SavedTab& tab) {
  base::DictValue json;
  json.Set("id", tab.custom.sync_id);  // a today tab's own; a pinned tab's comes from lb-core
  json.Set("link", link.spec());
  json.Set("title", title);
  json.Set("name", tab.custom.name);
  if (tab.group_id.empty()) {
    json.Set("group", base::Value());
  } else {
    json.Set("group", base::DictValue()
                          .Set("id", tab.group_id)
                          .Set("title", tab.group_title)
                          .Set("color", tab.group_color));
  }
  return json;
}

double Ms(base::Time time) {
  return time.is_null() ? 0 : time.InMillisecondsSinceUnixEpoch();
}

// A synced tab, from lb-core's pinned::tabs_to_json format.
struct Wanted {
  std::string id;
  GURL link;
  std::u16string title;
  std::u16string name;
  std::string group_id;
  std::u16string group_title;
  int group_color = 0;
  base::Time used;
};

std::optional<std::vector<Wanted>> ReadWanted(const std::string& tabs_json) {
  const std::optional<base::Value> value = base::JSONReader::Read(tabs_json, base::JSON_PARSE_RFC);
  if (!value || !value->is_list()) {
    return std::nullopt;
  }
  std::vector<Wanted> wanted;
  for (const base::Value& item : value->GetList()) {
    const base::DictValue& dict = item.GetDict();
    const std::string* link = dict.FindString("link");
    const std::string* title = dict.FindString("title");
    const std::string* name = dict.FindString("name");
    GURL url(link ? *link : std::string());
    if (!url.is_valid() || IsWelcomePageUrl(url)) {
      continue;
    }
    const std::string* id = dict.FindString("id");
    Wanted w{id ? *id : std::string(), std::move(url),
             base::UTF8ToUTF16(title ? *title : std::string()),
             base::UTF8ToUTF16(name ? *name : std::string())};
    if (const base::DictValue* group = dict.FindDict("group")) {
      const std::string* group_id = group->FindString("id");
      const std::string* group_title = group->FindString("title");
      w.group_id = group_id ? *group_id : std::string();
      w.group_title = base::UTF8ToUTF16(group_title ? *group_title : std::string());
      w.group_color = group->FindInt("color").value_or(0);
    }
    if (const std::optional<double> used = dict.FindDouble("used"); used && *used > 0) {
      w.used = base::Time::FromMillisecondsSinceUnixEpoch(*used);
    }
    wanted.push_back(std::move(w));
  }
  return wanted;
}

bool IsTargetList(std::string_view target_nodes_json) {
  const std::optional<base::Value> nodes =
      base::JSONReader::Read(target_nodes_json, base::JSON_PARSE_RFC);
  return nodes && nodes->is_list();
}

// A today tab that syncs: not the welcome page, the desktop's own, which stays on its device.
bool Syncs(const SavedTab& tab) {
  return !tab.pinned && !IsWelcomePageUrl(tab.url);
}

bool Synced(const SavedTab& tab) {
  return Syncs(tab) && !tab.custom.sync_id.empty();
}

// Splits whose tabs aren't each other's neighbours in one group (or none) any more come apart.
void KeepSplitsOfNeighbours(std::vector<SavedTab>& tabs) {
  std::map<std::string, std::vector<size_t>> at;
  for (size_t i = 0; i < tabs.size(); ++i) {
    if (!tabs[i].split_id.empty()) {
      at[tabs[i].split_id].push_back(i);
    }
  }
  for (const auto& [id, indices] : at) {
    if (indices.size() == 2 && indices[1] == indices[0] + 1 &&
        tabs[indices[0]].group_id == tabs[indices[1]].group_id) {
      continue;
    }
    for (size_t i : indices) {
      tabs[i].split_id.clear();
    }
  }
}

// Whether group `group_id` is collapsed here: as this device's group with the id has it, since
// that stays on each device; nullopt for a group new here.
std::optional<bool> CollapsedHere(const std::vector<const SavedTab*>& live,
                                  const std::string& group_id) {
  for (const SavedTab* other : live) {
    if (other->group_id == group_id) {
      return other->group_collapsed;
    }
  }
  return std::nullopt;
}

// Groups `new_here` come as SyncedGroupCollapsed says for a group new here.
void CollapseGroupsNewHere(std::vector<SavedTab>& tabs, const std::set<std::string>& new_here) {
  std::set<std::string> holding_active;
  for (const SavedTab& tab : tabs) {
    if (tab.active && new_here.contains(tab.group_id)) {
      holding_active.insert(tab.group_id);
    }
  }
  for (SavedTab& tab : tabs) {
    if (new_here.contains(tab.group_id)) {
      tab.group_collapsed =
          SyncedGroupCollapsed(std::nullopt, holding_active.contains(tab.group_id));
    }
  }
}

}  // namespace

GURL PinnedLinkOf(const SavedTab& tab) {
  return tab.custom.pinned_url.is_valid() ? tab.custom.pinned_url : tab.url;
}

std::string PinnedNodesJson(std::string_view space_id, const std::vector<SavedTab>& tabs) {
  base::ListValue list;
  for (const SavedTab& tab : tabs) {
    if (!tab.pinned) {
      continue;
    }
    list.Append(TabJson(PinnedLinkOf(tab),
                        tab.custom.pinned_title.empty() ? tab.title : tab.custom.pinned_title,
                        tab));
  }
  const std::string json = base::WriteJson(list).value_or("[]");
  return std::string(core::sync_pinned_nodes(rust::Str(space_id.data(), space_id.size()),
                                             rust::Str(json.data(), json.size())));
}

std::vector<SavedTab> WithSyncedPinnedTabs(const std::vector<SavedTab>& tabs,
                                           std::string_view target_nodes_json) {
  if (!IsTargetList(target_nodes_json)) {
    return tabs;
  }
  const std::optional<std::vector<Wanted>> read = ReadWanted(std::string(core::sync_pinned_tabs(
      rust::Str(target_nodes_json.data(), target_nodes_json.size()))));
  if (!read) {
    return tabs;
  }
  const std::vector<Wanted>& wanted = *read;

  std::vector<const SavedTab*> live;
  std::vector<GURL> live_links;
  for (const SavedTab& tab : tabs) {
    if (tab.pinned) {
      live.push_back(&tab);
      live_links.push_back(PinnedLinkOf(tab));
    }
  }
  std::vector<GURL> wanted_links;
  for (const Wanted& w : wanted) {
    wanted_links.push_back(w.link);
  }
  const std::vector<int> match = MatchPinnedTabs(live_links, wanted_links);

  std::vector<SavedTab> result;
  std::set<std::string> new_here;
  for (size_t i = 0; i < wanted.size(); ++i) {
    const Wanted& w = wanted[i];
    SavedTab tab;
    if (match[i] >= 0) {
      tab = *live[match[i]];
    } else {
      tab.url = w.link;
      tab.title = w.title;
      tab.pinned = true;
      tab.custom.pinned_url = w.link;
    }
    tab.custom.name = w.name;
    tab.custom.pinned_title = w.title;
    if (!w.group_id.empty()) {
      tab.group_id = w.group_id;
      tab.group_title = w.group_title;
      tab.group_color = w.group_color;
      const std::optional<bool> collapsed = CollapsedHere(live, w.group_id);
      if (!collapsed) {
        new_here.insert(w.group_id);
      }
      tab.group_collapsed = collapsed.value_or(false);
    } else {
      tab.group_id.clear();
      tab.group_title.clear();
      tab.group_color = 0;
      tab.group_collapsed = false;
    }
    tab.group_saved_guid.clear();  // a pinned group is no saved tab group
    result.push_back(std::move(tab));
  }
  for (const SavedTab& tab : tabs) {
    if (!tab.pinned) {
      result.push_back(tab);
    }
  }
  CollapseGroupsNewHere(result, new_here);
  return result;
}

std::vector<int> MatchPinnedTabs(const std::vector<GURL>& live, const std::vector<GURL>& wanted) {
  const rust::Vec<int64_t> match =
      core::sync_pinned_matching(ToRustStrings(Specs(live)), ToRustStrings(Specs(wanted)));
  return std::vector<int>(match.begin(), match.end());
}

std::string TodayNodesJson(std::string_view space_id, const std::vector<SavedTab>& tabs) {
  base::ListValue list;
  for (const SavedTab& tab : tabs) {
    if (Syncs(tab)) {
      list.Append(TabJson(tab.url, tab.title, tab).Set("used", Ms(tab.last_used)));
    }
  }
  const std::string json = base::WriteJson(list).value_or("[]");
  return std::string(core::sync_today_nodes(rust::Str(space_id.data(), space_id.size()),
                                            rust::Str(json.data(), json.size())));
}

std::vector<SavedTab> WithTodaySyncIds(std::vector<SavedTab> tabs) {
  std::vector<SavedTab*> today;
  std::vector<std::string> ids;
  for (SavedTab& tab : tabs) {
    if (Syncs(tab)) {
      today.push_back(&tab);
      ids.push_back(tab.custom.sync_id);
    } else if (!tab.pinned) {
      tab.custom.sync_id.clear();
    }
  }
  const std::vector<bool> needs = NeedsNewSyncId(ids);
  for (size_t i = 0; i < today.size() && i < needs.size(); ++i) {
    if (needs[i]) {
      today[i]->custom.sync_id = base::Token::CreateRandom().ToString();
    }
  }
  return tabs;
}

std::vector<SavedTab> WithSyncedTodayTabs(const std::vector<SavedTab>& tabs,
                                          std::string_view target_nodes_json) {
  if (!IsTargetList(target_nodes_json)) {
    return tabs;
  }
  const std::optional<std::vector<Wanted>> wanted = ReadWanted(std::string(core::sync_today_tabs(
      rust::Str(target_nodes_json.data(), target_nodes_json.size()))));
  if (!wanted) {
    return tabs;
  }
  std::vector<const SavedTab*> live;
  std::vector<std::string> live_ids;
  for (const SavedTab& tab : tabs) {
    if (Synced(tab)) {
      live.push_back(&tab);
      live_ids.push_back(tab.custom.sync_id);
    }
  }
  std::vector<std::string> wanted_ids;
  for (const Wanted& w : *wanted) {
    wanted_ids.push_back(w.id);
  }
  const std::vector<int> match = MatchTodayTabs(live_ids, wanted_ids);

  std::vector<SavedTab> result;
  std::set<std::string> new_here;
  for (const SavedTab& tab : tabs) {
    if (tab.pinned) {
      result.push_back(tab);
    }
  }
  for (size_t i = 0; i < wanted->size(); ++i) {
    const Wanted& w = (*wanted)[i];
    SavedTab tab;
    if (match[i] >= 0) {
      tab = *live[match[i]];
    } else {
      tab.url = w.link;
      tab.title = w.title;
      tab.custom.sync_id = w.id;
    }
    tab.custom.name = w.name;
    tab.last_used = LaterUse(tab.last_used, w.used);
    tab.group_id = w.group_id;
    tab.group_title = w.group_title;
    tab.group_color = w.group_color;
    std::optional<bool> collapsed = false;
    if (!w.group_id.empty()) {
      collapsed = CollapsedHere(live, w.group_id);
      if (!collapsed) {
        new_here.insert(w.group_id);
      }
    }
    tab.group_collapsed = collapsed.value_or(false);
    result.push_back(std::move(tab));
  }
  for (const SavedTab& tab : tabs) {
    if (!tab.pinned && !Synced(tab)) {
      SavedTab kept = tab;
      if (!Syncs(kept)) {
        kept.custom.sync_id.clear();
      }
      result.push_back(std::move(kept));
    }
  }
  KeepSplitsOfNeighbours(result);
  if (!result.empty() && std::ranges::none_of(result, &SavedTab::active)) {
    result.front().active = true;
  }
  CollapseGroupsNewHere(result, new_here);
  return result;
}

bool SyncedGroupCollapsed(std::optional<bool> collapsed_here, bool holds_shown_tab) {
  return !holds_shown_tab && collapsed_here.value_or(true);
}

base::Time LaterUse(base::Time own, base::Time synced) {
  return std::max(own, synced);
}

std::vector<int> MatchTodayTabs(const std::vector<std::string>& live,
                                const std::vector<std::string>& wanted) {
  const rust::Vec<int64_t> match =
      core::sync_today_matching(ToRustStrings(live), ToRustStrings(wanted));
  return std::vector<int>(match.begin(), match.end());
}

std::map<std::string, std::string> GoneRecords(const std::map<std::string, std::string>& before,
                                               const std::map<std::string, std::string>& now) {
  std::set<std::string> kept;
  for (const auto& [space, nodes] : now) {
    for (const auto& [id, kind] : IdsOf(nodes)) {
      kept.insert(id);
    }
  }
  std::map<std::string, std::string> gone;
  for (const auto& [space, nodes] : before) {
    for (const auto& [id, kind] : IdsOf(nodes)) {
      if (!kept.contains(id)) {
        gone.emplace(id, kind);
      }
    }
  }
  return gone;
}

}  // namespace lb

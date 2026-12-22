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
#include "base/values.h"
#include "lb/browser/rust_strings.h"
#include "lb/core_bridge/sync.rs.h"

namespace lb {
namespace {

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
  json.Set("id", tab.custom.sync_id);  // its own, empty for none yet: lb-core gives it one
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

// A last use as its record has it: up to the next whole hour, so a tab in use doesn't change its
// record, and every device's sync, each time it is shown.
double UsedMs(base::Time time) {
  if (time.is_null()) {
    return 0;
  }
  constexpr int64_t kHour = base::Time::kMillisecondsPerSecond * 3600;
  const int64_t ms = time.InMillisecondsSinceUnixEpoch();
  return static_cast<double>((ms + kHour - 1) / kHour * kHour);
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

// For each of `wanted`, the index of the tab among `live` it is (lb-core's tabs::matching): the
// one with its sync id, else one with its link that none is by id; -1 for a tab to add.
std::vector<int> MatchTabs(const std::vector<const SavedTab*>& live,
                           GURL (*link_of)(const SavedTab&),
                           const std::vector<Wanted>& wanted) {
  std::vector<std::string> live_ids, live_links, wanted_ids, wanted_links;
  for (const SavedTab* tab : live) {
    live_ids.push_back(tab->custom.sync_id);
    live_links.push_back(link_of(*tab).spec());
  }
  for (const Wanted& w : wanted) {
    wanted_ids.push_back(w.id);
    wanted_links.push_back(w.link.spec());
  }
  const rust::Vec<int64_t> match =
      core::sync_tabs_matching(ToRustStrings(live_ids), ToRustStrings(live_links),
                               ToRustStrings(wanted_ids), ToRustStrings(wanted_links));
  return std::vector<int>(match.begin(), match.end());
}

GURL AddressOf(const SavedTab& tab) {
  return tab.url;
}

// The link a tab goes up with.
GURL LinkOf(const SavedTab& tab) {
  return tab.pinned ? PinnedLinkOf(tab) : tab.url;
}

// Whether a tab syncs: one on the welcome page doesn't, nor a blank one that never did. One that
// went to a blank page still does: its record keeps the link it had.
bool Syncs(const SavedTab& tab) {
  const GURL link = LinkOf(tab);
  return !IsWelcomePageUrl(link) && !(IsBlankTabUrl(link) && tab.custom.sync_id.empty());
}

bool SyncsAs(const SavedTab& tab, bool pinned) {
  return tab.pinned == pinned && Syncs(tab);
}

// The link and title of a tab's record: none for a blank page, and lb-core keeps the record's.
std::pair<GURL, std::u16string> ReportedPage(const SavedTab& tab, std::u16string title) {
  const GURL link = LinkOf(tab);
  return IsBlankTabUrl(link) ? std::make_pair(GURL(), std::u16string())
                             : std::make_pair(link, std::move(title));
}

// `wanted` without the tabs with `ids`.
void LeaveOut(std::vector<Wanted>& wanted, const std::set<std::string>& ids) {
  std::erase_if(wanted, [&](const Wanted& w) { return ids.contains(w.id); });
}

// Whether a tab here that no record is stays: one that doesn't sync, or one that didn't go up yet,
// unless the records replace this device's tabs.
bool StaysUnsynced(const SavedTab& tab, bool replacing) {
  return !Syncs(tab) || (tab.custom.sync_id.empty() && !replacing);
}

SavedTab Unsynced(SavedTab tab) {
  tab.custom.sync_id.clear();
  return tab;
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

bool SyncsTodayTabAt(const GURL& url) {
  return !IsWelcomePageUrl(url);
}

GURL PinnedLinkOf(const SavedTab& tab) {
  return tab.custom.pinned_url.is_valid() ? tab.custom.pinned_url : tab.url;
}

std::string PinnedTabsJson(const std::vector<SavedTab>& tabs) {
  base::ListValue list;
  for (const SavedTab& tab : tabs) {
    if (!SyncsAs(tab, /*pinned=*/true)) {
      continue;
    }
    const auto [link, title] = ReportedPage(
        tab, tab.custom.pinned_title.empty() ? tab.title : tab.custom.pinned_title);
    list.Append(TabJson(link, title, tab));
  }
  return base::WriteJson(list).value_or("[]");
}

std::string TodayTabsJson(const std::vector<SavedTab>& tabs) {
  base::ListValue list;
  for (const SavedTab& tab : tabs) {
    if (SyncsAs(tab, /*pinned=*/false)) {
      const auto [link, title] = ReportedPage(tab, tab.title);
      list.Append(TabJson(link, title, tab).Set("used", UsedMs(tab.last_used)));
    }
  }
  return base::WriteJson(list).value_or("[]");
}

std::vector<SavedTab> WithSyncIds(std::vector<SavedTab> tabs,
                                  const SyncSpaceTabs& sent,
                                  const SyncSpaceTabs& answer) {
  struct Entry {
    std::string id;
    std::string link;
    std::string new_id;
    bool used = false;
  };
  const auto text = [](const base::Value& item, std::string_view key) {
    const base::DictValue* dict = item.GetIfDict();
    const std::string* value = dict ? dict->FindString(key) : nullptr;
    return value ? *value : std::string();
  };
  for (const bool pinned : {true, false}) {
    const std::optional<base::Value> before =
        base::JSONReader::Read(pinned ? sent.pinned : sent.today, base::JSON_PARSE_RFC);
    const std::optional<base::Value> after =
        base::JSONReader::Read(pinned ? answer.pinned : answer.today, base::JSON_PARSE_RFC);
    if (!before || !before->is_list() || !after || !after->is_list() ||
        before->GetList().size() != after->GetList().size()) {
      continue;
    }
    std::vector<Entry> entries;
    for (size_t i = 0; i < before->GetList().size(); ++i) {
      entries.push_back({text(before->GetList()[i], "id"), text(before->GetList()[i], "link"),
                         text(after->GetList()[i], "id")});
    }
    for (SavedTab& tab : tabs) {
      if (!SyncsAs(tab, pinned)) {
        continue;
      }
      const std::string link = LinkOf(tab).spec();
      const std::string& id = tab.custom.sync_id;
      auto entry = std::ranges::find_if(entries, [&](const Entry& e) {
        return !e.used && e.id == id && e.link == link;
      });
      if (entry == entries.end() && !id.empty()) {
        entry = std::ranges::find_if(entries,
                                     [&](const Entry& e) { return !e.used && e.id == id; });
      }
      if (entry != entries.end()) {
        entry->used = true;
        tab.custom.sync_id = entry->new_id;
      }
    }
  }
  return tabs;
}

std::vector<std::string> SyncIdsOf(const std::vector<SavedTab>& tabs, bool pinned) {
  std::vector<std::string> ids;
  for (const SavedTab& tab : tabs) {
    if (tab.pinned == pinned && !tab.custom.sync_id.empty()) {
      ids.push_back(tab.custom.sync_id);
    }
  }
  return ids;
}

namespace {

// `tabs` with their pinned tabs made `wanted`, in order, before the today tabs.
std::vector<SavedTab> WithPinned(const std::vector<SavedTab>& tabs,
                                 const std::vector<Wanted>& wanted,
                                 bool replacing) {
  std::vector<const SavedTab*> live;
  for (const SavedTab& tab : tabs) {
    if (SyncsAs(tab, /*pinned=*/true)) {
      live.push_back(&tab);
    }
  }
  const std::vector<int> match = MatchTabs(live, &PinnedLinkOf, wanted);

  std::vector<SavedTab> result;
  std::set<const SavedTab*> matched;
  std::set<std::string> new_here;
  for (size_t i = 0; i < wanted.size(); ++i) {
    const Wanted& w = wanted[i];
    SavedTab tab;
    if (match[i] >= 0) {
      tab = *live[match[i]];
      matched.insert(live[match[i]]);
      // Its title at the link is this device's own, once it has one: each device's page may have
      // another (an unread count, a language), and taking the record's would send its own up again.
      if (PinnedLinkOf(tab) != w.link || tab.custom.pinned_title.empty()) {
        tab.custom.pinned_title = w.title;
      }
    } else if (IsBlankTabUrl(w.link)) {
      continue;  // nothing to open
    } else {
      tab.url = w.link;
      tab.title = w.title;
      tab.pinned = true;
      tab.custom.pinned_title = w.title;
    }
    // The record's link: one edited on another device reaches this tab, which keeps showing its
    // page until it goes back to its link.
    if (!IsBlankTabUrl(w.link)) {
      tab.custom.pinned_url = w.link;
    }
    tab.custom.sync_id = w.id;
    tab.custom.name = w.name;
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
    if (tab.pinned && !matched.contains(&tab) && StaysUnsynced(tab, replacing)) {
      result.push_back(Unsynced(tab));
    }
  }
  for (const SavedTab& tab : tabs) {
    if (!tab.pinned) {
      result.push_back(tab);
    }
  }
  CollapseGroupsNewHere(result, new_here);
  return result;
}

// `tabs` with their today tabs made `wanted`, in order, after the pinned tabs.
std::vector<SavedTab> WithToday(const std::vector<SavedTab>& tabs,
                                const std::vector<Wanted>& wanted,
                                bool replacing) {
  std::vector<const SavedTab*> live;
  for (const SavedTab& tab : tabs) {
    if (SyncsAs(tab, /*pinned=*/false)) {
      live.push_back(&tab);
    }
  }
  const std::vector<int> match = MatchTabs(live, &AddressOf, wanted);
  std::set<const SavedTab*> matched;
  for (int m : match) {
    if (m >= 0) {
      matched.insert(live[m]);
    }
  }

  std::vector<SavedTab> result;
  std::set<std::string> new_here;
  for (const SavedTab& tab : tabs) {
    if (tab.pinned) {
      result.push_back(tab);
    }
  }
  for (size_t i = 0; i < wanted.size(); ++i) {
    const Wanted& w = (wanted)[i];
    SavedTab tab;
    if (match[i] >= 0) {
      tab = *live[match[i]];
    } else if (IsBlankTabUrl(w.link)) {
      continue;  // nothing to open
    } else {
      tab.url = w.link;
      tab.title = w.title;
    }
    tab.custom.sync_id = w.id;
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
  // A tab the records don't have: not synced (the welcome page) or not gone up yet (no id) stays;
  // a synced tab with an id the records don't have was closed elsewhere, and goes. (A tab opened
  // here after the target was worked out isn't one: its report goes before the next target.)
  for (const SavedTab& tab : tabs) {
    if (!tab.pinned && !matched.contains(&tab) && StaysUnsynced(tab, replacing)) {
      result.push_back(Unsynced(tab));
    }
  }
  CollapseGroupsNewHere(result, new_here);
  return result;
}

}  // namespace

std::vector<SavedTab> WithSyncedTabs(const std::vector<SavedTab>& tabs,
                                     const SyncSpaceTabs& target,
                                     SyncTabParts replacing) {
  std::optional<std::vector<Wanted>> pinned = ReadWanted(target.pinned);
  std::optional<std::vector<Wanted>> today = ReadWanted(target.today);
  std::vector<SavedTab> result = tabs;
  if (pinned && today) {
    // One pinned or unpinned on another device is still this tab: it moves, as it is.
    for (SavedTab& tab : result) {
      const std::vector<Wanted>& other = tab.pinned ? *today : *pinned;
      if (!tab.custom.sync_id.empty() &&
          std::ranges::contains(other, tab.custom.sync_id, &Wanted::id)) {
        tab.pinned = !tab.pinned;
        tab.custom.pinned_url = GURL();
        tab.custom.pinned_title.clear();
      }
    }
    std::ranges::stable_partition(result, &SavedTab::pinned);
  } else if (pinned || today) {
    // A tab of the part that doesn't sync here stays there, whatever another device did with it.
    const std::vector<std::string> here = SyncIdsOf(tabs, /*pinned=*/!pinned);
    LeaveOut(pinned ? *pinned : *today, std::set<std::string>(here.begin(), here.end()));
  }
  if (pinned) {
    result = WithPinned(result, *pinned, replacing.pinned);
  }
  if (today) {
    result = WithToday(result, *today, replacing.today);
  }
  KeepSplitsOfNeighbours(result);
  if (!result.empty() && std::ranges::none_of(result, &SavedTab::active)) {
    result.front().active = true;
  }
  return result;
}

bool SyncedGroupCollapsed(std::optional<bool> collapsed_here, bool holds_shown_tab) {
  return !holds_shown_tab && collapsed_here.value_or(true);
}

base::Time LaterUse(base::Time own, base::Time synced) {
  return std::max(own, synced);
}

std::vector<int> MatchSyncedTabs(const std::vector<std::string>& live_ids,
                                const std::vector<GURL>& live_links,
                                const std::vector<std::string>& wanted_ids,
                                const std::vector<GURL>& wanted_links) {
  const rust::Vec<int64_t> match = core::sync_tabs_matching(
      ToRustStrings(live_ids), ToRustStrings(Specs(live_links)), ToRustStrings(wanted_ids),
      ToRustStrings(Specs(wanted_links)));
  return std::vector<int>(match.begin(), match.end());
}

}  // namespace lb

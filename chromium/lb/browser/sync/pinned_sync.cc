// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/pinned_sync.h"

#include <algorithm>
#include <map>
#include <optional>
#include <set>
#include <string>
#include <string_view>
#include <vector>

#include "base/functional/bind.h"
#include "base/json/json_reader.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "base/values.h"
#include "chrome/browser/browser_process.h"
#include "components/prefs/pref_change_registrar.h"
#include "components/prefs/pref_service.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/spaces/space_model.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/browser/sync/pinned_records.h"
#include "lb/browser/sync/sync_data.h"
#include "lb/browser/sync/sync_profiles.h"
#include "lb/browser/sync/sync_service.h"
#include "lb/browser/sync/sync_start.h"

namespace lb {
namespace {

constexpr char kSpaceField[] = "space";

// What one part of a space's tabs that syncs is: its switch, its records' kinds, its nodes, its
// tabs with the records', and how the shell shows them.
struct Part {
  SyncData data;
  const char* kinds;
  std::string (*nodes)(std::string_view space_id, const std::vector<SavedTab>& tabs);
  std::vector<SavedTab> (*with_synced)(const std::vector<SavedTab>& tabs,
                                       std::string_view target_nodes_json);
  void (PinnedSyncShell::*show)(const std::string& space_id);
  // The saved tabs with what they need to sync (their ids), or null for nothing.
  std::vector<SavedTab> (*prepare)(std::vector<SavedTab> tabs);
};

constexpr Part kPinned = {SyncData::kSpaces, "pinned_tab,pinned_group", &PinnedNodesJson, &WithSyncedPinnedTabs,
                          &PinnedSyncShell::ShowSyncedPinnedTabs, nullptr};
constexpr Part kToday = {SyncData::kOpenTabs, "today_tab,today_group", &TodayNodesJson, &WithSyncedTodayTabs,
                         &PinnedSyncShell::ShowSyncedTodayTabs, &WithTodaySyncIds};
constexpr base::TimeDelta kExportAfter = base::Seconds(1);

PinnedSyncShell* g_shell = nullptr;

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

std::string ScopeValue(const std::string& space_id) {
  return "\"" + space_id + "\"";  // space ids are UUIDs: nothing to escape
}

class SpaceTabsSync : public SyncObserver {
 public:
  explicit SpaceTabsSync(const Part& part) : part_(part) {}

  void Start() {
    if (started_) {
      return;
    }
    started_ = true;
    registrar_.Init(&local_state());
    const auto changed =
        base::BindRepeating(&SpaceTabsSync::OnSavedTabsChanged, base::Unretained(this));
    registrar_.Add(kSpaceTabsPref, changed);
    registrar_.Add(kSpacesPref, changed);
    SyncService::Get().AddObserver(this);
    Sync();
  }

 private:
  PrefService& local_state() { return *g_browser_process->local_state(); }

  // The spaces whose tabs sync: those of a profile.
  std::vector<std::string> SpaceIds() {
    std::vector<std::string> ids;
    for (const Space& space : ReadSpaces(local_state(), std::string())) {
      if (!space.profile.empty()) {
        ids.push_back(space.id);
      }
    }
    return ids;
  }

  // Sync is on for the part's switch and this device's profiles met the group's.
  bool On() const { return SyncService::Get().ready(part_.data); }

  // SyncObserver:
  void OnSyncStateChanged() override { Sync(); }
  void OnSyncRecordsChanged() override { Apply(); }

  void Sync() {
    if (!start_.Update(On())) {
      return;
    }
    exported_.clear();  // a new group has seen none of them
    // After joining a group to replace this device's copy, each space of a profile the group had
    // takes the group's tabs without sending its own.
    replacing_.clear();
    for (const Space& space : ReadSpaces(local_state(), std::string())) {
      if (!space.profile.empty() &&
          !SyncService::Get().SendsOwnCopy(std::string(part_.kinds) + ":" + space.id,
                                           SyncProfileId(local_state(), space.profile))) {
        replacing_.insert(space.id);
      }
    }
    Export();
    Apply();
  }

  void OnSavedTabsChanged() {
    if (!applying_ && On()) {
      export_timer_.Start(FROM_HERE, kExportAfter,
                          base::BindOnce(&SpaceTabsSync::Export, base::Unretained(this)));
    }
  }

  void SaveShownSpaces() {
    if (g_shell) {
      g_shell->SaveShownSpaces();
    }
  }

  // Each space whose part changed since it last went up or came down.
  void Export() {
    SaveShownSpaces();
    export_timer_.Stop();
    if (!On()) {
      return;
    }
    std::set<std::string> spaces;
    for (const std::string& space : SpaceIds()) {
      spaces.insert(space);
      std::vector<SavedTab> tabs = ReadSpaceTabs(local_state(), space);
      if (part_.prepare) {
        // Tabs saved before they synced, of a space no window shows, get their ids here.
        tabs = part_.prepare(std::move(tabs));
        applying_ = true;
        WriteSpaceTabs(local_state(), space, tabs);
        applying_ = false;
      }
      if (replacing_.contains(space)) {
        continue;  // the group's tabs come first, and replace these
      }
      const std::string nodes = part_.nodes(space, tabs);
      const auto it = exported_.find(space);
      if (it != exported_.end() && it->second == nodes) {
        continue;
      }
      if (it != exported_.end()) {
        DeleteGone(it->second, nodes);
      }
      SyncService::Get().MirrorLocal(part_.kinds, kSpaceField, ScopeValue(space), nodes);
      exported_[space] = nodes;
      if (it == exported_.end() && start_.started()) {
        RequestTarget(space);  // a space new here, from sync maybe: its tabs come too
      }
    }
    // A space removed here takes its tabs along.
    for (auto it = exported_.begin(); it != exported_.end();) {
      if (spaces.contains(it->first)) {
        ++it;
        continue;
      }
      DeleteGone(it->second, "[]");
      it = exported_.erase(it);
    }
  }

  void DeleteGone(const std::string& before, const std::string& now) {
    const std::map<std::string, std::string> kept = IdsOf(now);
    for (const auto& [id, kind] : IdsOf(before)) {
      if (!kept.contains(id)) {
        SyncService::Get().DeleteRecord(id, kind);
      }
    }
  }

  void Apply() {
    if (!start_.started()) {
      return;
    }
    for (const std::string& space : SpaceIds()) {
      RequestTarget(space);
    }
  }

  void RequestTarget(const std::string& space) {
    SyncService::Get().MirrorTarget(
        part_.kinds, kSpaceField, ScopeValue(space),
        base::BindOnce(&SpaceTabsSync::OnTarget, weak_.GetWeakPtr(), space));
  }

  void OnTarget(const std::string& space, std::string json) {
    if (!On() || !std::ranges::contains(SpaceIds(), space)) {
      return;  // sync went off, or the space is gone
    }
    // What the windows show goes up first: the records then have it, and applying them keeps it.
    SaveShownSpaces();
    if (export_timer_.IsRunning() || (!exported_.contains(space) && !replacing_.contains(space))) {
      Export();
      RequestTarget(space);
      return;
    }
    const std::vector<SavedTab> saved = ReadSpaceTabs(local_state(), space);
    const std::vector<SavedTab> synced = part_.with_synced(saved, json);
    applying_ = true;
    const bool changed = WriteSpaceTabs(local_state(), space, synced);
    applying_ = false;
    exported_[space] = part_.nodes(space, synced);
    replacing_.erase(space);
    if (changed && g_shell) {
      (g_shell->*part_.show)(space);
    }
  }

  const Part& part_;
  bool started_ = false;
  SyncStart start_;
  bool applying_ = false;
  // What last went up or came down for each space: its nodes.
  std::map<std::string, std::string> exported_;
  // The spaces whose first sync takes the group's tabs in place of theirs (SendsOwnCopy).
  std::set<std::string> replacing_;
  PrefChangeRegistrar registrar_;
  base::OneShotTimer export_timer_;
  base::WeakPtrFactory<SpaceTabsSync> weak_{this};
};

}  // namespace

void SetPinnedSyncShell(PinnedSyncShell* shell) {
  g_shell = shell;
}

void SaveShownSpacesForSync() {
  if (g_shell) {
    g_shell->SaveShownSpaces();
  }
}

void FollowSpaceForSync(const std::string& space_id, const std::string& new_id) {
  if (g_shell) {
    g_shell->FollowSpace(space_id, new_id);
  }
}

void StartPinnedSync() {
  static base::NoDestructor<SpaceTabsSync> pinned(kPinned);
  static base::NoDestructor<SpaceTabsSync> today(kToday);
  pinned->Start();
  today->Start();
}

}  // namespace lb

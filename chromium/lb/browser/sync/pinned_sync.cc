// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/pinned_sync.h"

#include <algorithm>
#include <map>
#include <string>
#include <vector>

#include "base/functional/bind.h"
#include "base/functional/callback_helpers.h"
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

namespace lb {
namespace {

constexpr base::TimeDelta kExportAfter = base::Seconds(1);

PinnedSyncShell* g_shell = nullptr;

// The mirror's name while a joining device's copy is replaced (SendsOwnCopy).
std::string ReplacingName(const std::string& space, bool pinned) {
  return (pinned ? "pinned_tab,pinned_group:" : "today_tab,today_group:") + space;
}

// Both parts of a space's tabs go up and come down together: a tab pinned or unpinned goes from
// one to the other, and is one tab all along.
class SpaceTabsSync : public SyncObserver {
 public:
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
    for (const Space& space : ReadSpacesWithProfiles(local_state())) {
      if (!space.profile.empty()) {
        ids.push_back(space.id);
      }
    }
    return ids;
  }

  bool On() const { return on_.pinned || on_.today; }

  // SyncObserver:
  void OnSyncStateChanged() override { Sync(); }
  void OnSyncRecordsChanged() override { Apply(); }

  // Sync is on for a part's switch and this device's profiles met the group's: that part starts.
  void Sync() {
    const SyncTabParts was = on_;
    on_ = {SyncService::Get().ready(SyncData::kSpaces),
           SyncService::Get().ready(SyncData::kOpenTabs)};
    if (on_ == was) {
      return;
    }
    if (!On()) {
      reported_.clear();  // it went up for this group
      replacing_.clear();
      return;
    }
    // After joining a group to replace this device's copy, each space of a profile the group had
    // takes the group's tabs without sending its own.
    for (const Space& space : ReadSpacesWithProfiles(local_state())) {
      if (space.profile.empty()) {
        continue;
      }
      const std::string profile = SyncProfileId(local_state(), space.profile);
      const auto takes = [&](bool pinned) {
        return !SyncService::Get().SendsOwnCopy(ReplacingName(space.id, pinned), profile,
                                                space.id);
      };
      SyncTabParts replacing = replacing_[space.id];
      replacing.pinned = on_.pinned && (was.pinned ? replacing.pinned : takes(true));
      replacing.today = on_.today && (was.today ? replacing.today : takes(false));
      replacing_[space.id] = replacing;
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

  SyncTabParts Replacing(const std::string& space) const {
    const auto it = replacing_.find(space);
    return it == replacing_.end() ? SyncTabParts() : it->second;
  }

  // The parts of `space` that go up: those that sync, but for one the group's tabs replace first.
  SyncTabParts GoingUp(const std::string& space) const {
    const SyncTabParts replacing = Replacing(space);
    return {on_.pinned && !replacing.pinned, on_.today && !replacing.today};
  }

  static SyncSpaceTabs JsonOf(const std::vector<SavedTab>& tabs, SyncTabParts parts) {
    return {parts.pinned ? PinnedTabsJson(tabs) : std::string(),
            parts.today ? TodayTabsJson(tabs) : std::string()};
  }

  // The sync ids of this device's other tabs: `space`'s part that isn't among `parts`, and every
  // other space's.
  std::vector<std::string> OtherIds(const std::string& space,
                                    const std::vector<SavedTab>& tabs,
                                    SyncTabParts parts) {
    std::vector<std::string> ids;
    const auto add = [&](const std::vector<SavedTab>& of, bool pinned) {
      for (std::string& id : SyncIdsOf(of, pinned)) {
        ids.push_back(std::move(id));
      }
    };
    if (!parts.pinned) {
      add(tabs, /*pinned=*/true);
    }
    if (!parts.today) {
      add(tabs, /*pinned=*/false);
    }
    for (const Space& other : ReadSpacesWithProfiles(local_state())) {
      if (other.id != space) {
        const std::vector<SavedTab> saved = ReadSpaceTabs(local_state(), other.id);
        add(saved, /*pinned=*/true);
        add(saved, /*pinned=*/false);
      }
    }
    return ids;
  }

  // Reports each space whose tabs changed since it last did: lb-core sends what changed since its
  // base, a closed tab's delete included (a space removed here takes its tabs' records with it in
  // lb-core), and gives each tab its sync id.
  void Export() {
    SaveShownSpaces();
    export_timer_.Stop();
    if (!On()) {
      return;
    }
    const std::vector<std::string> spaces = SpaceIds();
    // A space that went, and came back since (its profile's delete was undone), goes up afresh.
    std::erase_if(reported_,
                  [&](const auto& entry) { return !std::ranges::contains(spaces, entry.first); });
    for (const std::string& space : spaces) {
      const SyncTabParts parts = GoingUp(space);
      if (!parts.pinned && !parts.today) {
        continue;  // the group's tabs come first, and replace these
      }
      const std::vector<SavedTab> tabs = ReadSpaceTabs(local_state(), space);
      const SyncSpaceTabs json = JsonOf(tabs, parts);
      const auto it = reported_.find(space);
      if (it != reported_.end() && it->second == json) {
        continue;
      }
      const bool is_new = it == reported_.end();
      reported_[space] = json;
      SyncService::Get().MirrorTabs(
          space, json, OtherIds(space, tabs, parts), /*applied=*/false,
          base::BindOnce(&SpaceTabsSync::OnIds, weak_.GetWeakPtr(), space, json));
      if (is_new) {
        RequestTarget(space);  // a space new here, from sync maybe: its tabs come too
      }
    }
  }

  // The tabs of `space` lb-core gave sync ids to (`answer` to `sent`): saved with them, and the
  // windows showing the space take them. What the windows show is saved first: a tab pinned or
  // opened since the report isn't closed by showing the saved tabs, and the next report has it.
  void OnIds(const std::string& space, const SyncSpaceTabs& sent, SyncSpaceTabs answer) {
    SaveShownSpaces();
    const std::vector<SavedTab> saved = ReadSpaceTabs(local_state(), space);
    const std::vector<SavedTab> with_ids = WithSyncIds(saved, sent, answer);
    applying_ = true;
    const bool changed = WriteSpaceTabs(local_state(), space, with_ids);
    applying_ = false;
    if (!changed) {
      return;
    }
    // Only when they are still the tabs that went up: a change since then goes up next.
    const SyncTabParts parts{!sent.pinned.empty(), !sent.today.empty()};
    const auto it = reported_.find(space);
    if (it != reported_.end() && it->second == sent && JsonOf(saved, parts) == sent) {
      it->second = JsonOf(with_ids, parts);
    }
    if (g_shell) {
      g_shell->ShowSyncedTabs(space);
    }
  }

  void Apply() {
    if (!On()) {
      return;
    }
    for (const std::string& space : SpaceIds()) {
      RequestTarget(space);
    }
  }

  void RequestTarget(const std::string& space) {
    SyncService::Get().TabsTarget(
        space, base::BindOnce(&SpaceTabsSync::OnTarget, weak_.GetWeakPtr(), space));
  }

  void OnTarget(const std::string& space, SyncSpaceTabs target) {
    if (!On() || !std::ranges::contains(SpaceIds(), space)) {
      return;  // sync went off, or the space is gone
    }
    // What the windows show goes up first: the records then have it, and applying them keeps it.
    SaveShownSpaces();
    const SyncTabParts replacing = Replacing(space);
    const SyncTabParts going_up = GoingUp(space);
    if (export_timer_.IsRunning() ||
        ((going_up.pinned || going_up.today) && !reported_.contains(space))) {
      Export();
      RequestTarget(space);
      return;
    }
    if (!on_.pinned) {
      target.pinned.clear();
    }
    if (!on_.today) {
      target.today.clear();
    }
    const std::vector<SavedTab> before = ReadSpaceTabs(local_state(), space);
    const std::vector<SavedTab> synced = WithSyncedTabs(before, target, replacing);
    applying_ = true;
    const bool changed = WriteSpaceTabs(local_state(), space, synced);
    applying_ = false;
    // What the space has now becomes the base: what came from elsewhere never goes back up.
    const SyncSpaceTabs now = JsonOf(synced, on_);
    reported_[space] = now;
    SyncService::Get().MirrorTabs(space, now, OtherIds(space, synced, on_), /*applied=*/true,
                                  base::DoNothing());
    if (replacing.pinned) {
      SyncService::Get().TookGroupsCopy(ReplacingName(space, /*pinned=*/true));
    }
    if (replacing.today) {
      SyncService::Get().TookGroupsCopy(ReplacingName(space, /*pinned=*/false));
    }
    replacing_.erase(space);
    if (changed && !(g_shell && g_shell->ShowSyncedTabs(space))) {
      NoteSyncedUnshown(local_state(), space, before);
    }
  }

  bool started_ = false;
  // The parts that sync now.
  SyncTabParts on_;
  bool applying_ = false;
  // What each space's tabs were when they were last reported (their JSON), so unchanged ones
  // aren't reported again.
  std::map<std::string, SyncSpaceTabs> reported_;
  // The spaces with a part whose first sync takes the group's tabs in place of theirs
  // (SendsOwnCopy).
  std::map<std::string, SyncTabParts> replacing_;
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

bool ShowSyncedTabsForDemo(const std::string& space_id) {
  return g_shell && g_shell->ShowSyncedTabs(space_id);
}

void StartPinnedSync() {
  static base::NoDestructor<SpaceTabsSync> sync;
  sync->Start();
}

}  // namespace lb

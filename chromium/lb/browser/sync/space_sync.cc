// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/space_sync.h"

#include <algorithm>
#include <optional>
#include <set>
#include <string>
#include <utility>
#include <vector>

#include "base/functional/bind.h"
#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "base/values.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "components/prefs/pref_change_registrar.h"
#include "components/prefs/pref_service.h"
#include "components/prefs/scoped_user_pref_update.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/spaces/space_model.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/browser/sync/pinned_sync.h"
#include "lb/browser/sync/sync_profiles.h"
#include "lb/browser/sync/sync_service.h"
#include "lb/browser/sync/sync_start.h"

namespace lb {
namespace {

constexpr char kKind[] = "space";
constexpr base::TimeDelta kExportAfter = base::Seconds(1);

class SpaceSync : public SyncObserver {
 public:
  void Start() {
    if (started_) {
      return;
    }
    started_ = true;
    PrefService* local_state = g_browser_process->local_state();
    registrar_.Init(local_state);
    registrar_.Add(kSpacesPref,
                   base::BindRepeating(&SpaceSync::OnSpacesChanged, base::Unretained(this)));
    // A profile that came from sync, or took the group's id: its spaces apply now.
    registrar_.Add(kSyncProfilesPref,
                   base::BindRepeating(&SpaceSync::Apply, base::Unretained(this)));
    SyncService::Get().AddObserver(this);
    Sync();
  }

 private:
  PrefService& local_state() { return *g_browser_process->local_state(); }

  std::vector<Space> Spaces() { return ReadSpacesWithProfiles(local_state()); }

  // Sync is on and this device's profiles met the group's.
  bool On() const { return SyncService::Get().ready(SyncData::kSpaces); }

  // SyncObserver:
  void OnSyncStateChanged() override { Sync(); }
  void OnSyncRecordsChanged() override { Apply(); }

  void Sync() {
    if (!start_.Update(On())) {
      return;
    }
    // After joining a group to replace this device's copy, or being away for over a year, its
    // spaces in the group's profiles
    // go unless the group has them (by name, as SpaceIds matched them).
    replacing_ = !SyncService::Get().SendsOwnCopy(kKind, std::string());
    Export();
    Apply();
  }

  void OnSpacesChanged() {
    // A space removed here is deleted when the spaces are next reported without it (lb-core
    // deletes what the base has and the spaces don't), its tabs with it.
    if (!applying_ && On()) {
      export_timer_.Start(FROM_HERE, kExportAfter,
                          base::BindOnce(&SpaceSync::Export, base::Unretained(this)));
    }
  }

  void Export() {
    export_timer_.Stop();
    if (!On() || replacing_) {
      return;  // replacing, the group's spaces come first
    }
    Report(/*applied=*/false);
  }

  // The spaces of profiles that sync, after a change here or after applying the records. A
  // space of a profile without a sync id (one being deleted, which forgot it) isn't one.
  void Report(bool applied) {
    base::ListValue nodes;
    for (const Space& space : Spaces()) {
      const std::optional<std::string> profile =
          space.profile.empty() ? std::nullopt : FindSyncProfileId(local_state(), space.profile);
      if (!profile) {
        continue;
      }
      base::DictValue fields;
      fields.Set("name", space.name);
      fields.Set("icon", space.icon);
      fields.Set("hue", space.hue);
      fields.Set("profile", *profile);
      base::DictValue node;
      node.Set("id", space.id);
      node.Set("kind", kKind);
      node.Set("parent", base::Value());
      node.Set("fields", std::move(fields));
      nodes.Append(std::move(node));
    }
    SyncService::Get().MirrorLocal(kKind, "", "", base::WriteJson(nodes).value_or("[]"),
                                   applied);
  }

  void Apply() {
    if (!start_.started()) {
      return;
    }
    if (export_timer_.IsRunning()) {
      Export();
    }
    SyncService::Get().MirrorTarget(kKind, "", "",
                                    base::BindOnce(&SpaceSync::OnTarget, weak_.GetWeakPtr()));
  }

  void OnTarget(std::string json) {
    // Sync went off meanwhile: the target is of no group any more (an empty one would remove
    // every space).
    if (!start_.started()) {
      return;
    }
    if (export_timer_.IsRunning()) {
      Apply();
      return;
    }
    std::optional<base::Value> value = base::JSONReader::Read(json, base::JSON_PARSE_RFC);
    if (!value || !value->is_list()) {
      return;
    }
    // The target's spaces, in order, keeping what this browser saved with each.
    std::vector<Space> local = Spaces();
    base::ListValue spaces;
    for (const base::Value& item : value->GetList()) {
      const base::DictValue* dict = item.GetIfDict();
      const std::string* id = dict ? dict->FindString("id") : nullptr;
      const base::DictValue* fields = dict ? dict->FindDict("fields") : nullptr;
      const std::string* profile_id = fields ? fields->FindString("profile") : nullptr;
      if (!id || !profile_id) {
        continue;
      }
      std::optional<std::string> profile = ProfileDirForSyncId(local_state(), *profile_id);
      const auto here = std::ranges::find(local, *id, &Space::id);
      if (!profile) {
        // A profile only other devices have; or one not here yet, of a space that is: it stays as
        // it is, with its tabs, until its profile comes.
        if (here != local.end()) {
          spaces.Append(SpaceToDict(*here));
        }
        continue;
      }
      Space space = here != local.end() ? *here : Space();
      space.id = *id;
      space.profile = *profile;
      if (const std::string* name = fields->FindString("name")) {
        space.name = *name;
      }
      if (const std::string* icon = fields->FindString("icon")) {
        space.icon = *icon;
      }
      if (std::optional<int> hue = fields->FindInt("hue")) {
        space.hue = *hue;
      }
      spaces.Append(SpaceToDict(space));
    }
    applying_ = true;
    // A space no device has any more goes with its saved tabs.
    std::set<std::string> kept;
    for (const base::Value& s : spaces) {
      if (const std::string* id = s.GetDict().FindString("id")) {
        kept.insert(*id);
      }
    }
    const bool replacing = std::exchange(replacing_, false);
    for (const Space& s : local) {
      if (kept.contains(s.id)) {
        continue;
      }
      if (replacing && !s.profile.empty() &&
          !SyncService::Get().GroupHadProfile(SyncProfileId(local_state(), s.profile))) {
        // A profile the group didn't have keeps its spaces, and they go up.
        spaces.Append(SpaceToDict(s));
        continue;
      }
      RemoveSpace(local_state(), s.id);
    }
    if (local_state().GetList(kSpacesPref) != spaces) {
      local_state().SetList(kSpacesPref, std::move(spaces));
    }
    applying_ = false;
    if (replacing) {
      SyncService::Get().TookGroupsCopy(kKind);
      Export();
    } else {
      // What the spaces are now becomes the base: what came from elsewhere never goes back up.
      Report(/*applied=*/true);
    }
  }

  bool started_ = false;
  SyncStart start_;
  // This first sync takes the group's spaces in place of this device's (SendsOwnCopy).
  bool replacing_ = false;
  bool applying_ = false;
  PrefChangeRegistrar registrar_;
  base::OneShotTimer export_timer_;
  base::WeakPtrFactory<SpaceSync> weak_{this};
};

void OnSpaceIds(std::vector<std::string> ids,
                base::OnceClosure done,
                std::vector<std::string> adopted) {
  PrefService& local_state = *g_browser_process->local_state();
  for (size_t i = 0; i < ids.size() && i < adopted.size(); ++i) {
    if (adopted[i] != ids[i] && RenameSpace(local_state, ids[i], adopted[i])) {
      FollowSpaceForSync(ids[i], adopted[i]);
      // The last active space of each loaded profile, window or not, follows it too.
      if (ProfileManager* manager = g_browser_process->profile_manager()) {
        for (Profile* profile : manager->GetLoadedProfiles()) {
          if (!profile->IsOffTheRecord()) {
            FollowRenamedSpace(*profile->GetPrefs(), ids[i], adopted[i]);
          }
        }
      }
    }
  }
  std::move(done).Run();
}

}  // namespace

void StartSpaceSync() {
  static base::NoDestructor<SpaceSync> sync;
  sync->Start();
}

void MatchSpaces(base::OnceClosure done) {
  // What the windows show is in the saved tabs before those move to a new id.
  SaveShownSpacesForSync();
  PrefService& local_state = *g_browser_process->local_state();
  std::vector<std::string> ids;
  std::vector<std::string> names;
  std::vector<std::string> profiles;
  for (const Space& space : ReadSpacesWithProfiles(local_state)) {
    if (space.profile.empty()) {
      continue;
    }
    ids.push_back(space.id);
    names.push_back(space.name);
    profiles.push_back(SyncProfileId(local_state, space.profile));
  }
  std::vector<std::string> asked = ids;
  SyncService::Get().SpaceIds(std::move(ids), std::move(names), std::move(profiles),
                              base::BindOnce(&OnSpaceIds, std::move(asked), std::move(done)));
}

}  // namespace lb

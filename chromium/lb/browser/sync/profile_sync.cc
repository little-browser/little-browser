// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/profile_sync.h"

#include <algorithm>
#include <optional>
#include <set>
#include <string>
#include <utility>
#include <vector>

#include "base/files/file_path.h"
#include "base/functional/bind.h"
#include "base/logging.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/scoped_observation.h"
#include "base/strings/utf_string_conversions.h"
#include "base/time/time.h"
#include "base/timer/timer.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/profiles/profile_attributes_entry.h"
#include "chrome/browser/profiles/profile_attributes_storage.h"
#include "chrome/browser/profiles/profile_attributes_storage_observer.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "chrome/common/chrome_constants.h"
#include "components/prefs/pref_service.h"
#include "lb/browser/rust_strings.h"
#include "lb/browser/spaces/space_model.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/browser/sync/space_sync.h"
#include "lb/browser/sync/sync_profiles.h"
#include "lb/browser/sync/sync_rules.h"
#include "lb/browser/sync/sync_service.h"
#include "lb/core_bridge/sync.rs.h"

namespace lb {
namespace {

constexpr char kKind[] = "profile";
constexpr base::TimeDelta kExportAfter = base::Seconds(1);
// The first profile's name until it is renamed, like its first space (docs/ux.md §5).
constexpr char16_t kFirstProfileName[] = u"Personal";

ProfileSyncShell* g_shell = nullptr;
class ProfileSync;
ProfileSync* g_sync = nullptr;

PrefService& LocalState() {
  return *g_browser_process->local_state();
}

// One of this browser's profiles: its directory and the name its record has.
struct LocalProfile {
  std::string dir;
  std::string name;
};

class ProfileSync : public SyncObserver, public ProfileAttributesStorageObserver {
 public:
  void Start() {
    ProfileManager* manager = g_browser_process->profile_manager();
    if (started_ || !manager) {
      return;
    }
    started_ = true;
    g_sync = this;
    storage_observation_.Observe(&manager->GetProfileAttributesStorage());
    SyncService::Get().AddObserver(this);
    Match();
  }

  // Makes the profiles match the records (and, when a shell comes, what it couldn't before).
  void Apply() {
    if (!Ready()) {
      return;
    }
    // A change not exported yet goes first: a profile made here is then in the records.
    if (export_timer_.IsRunning()) {
      Export();
    }
    SyncService::Get().MirrorTarget(kKind, "", "",
                                    base::BindOnce(&ProfileSync::OnTarget, weak_.GetWeakPtr()));
  }

 private:
  ProfileAttributesStorage& Storage() {
    return g_browser_process->profile_manager()->GetProfileAttributesStorage();
  }

  // The profiles, by directory.
  std::vector<LocalProfile> Profiles() {
    std::vector<LocalProfile> profiles;
    for (ProfileAttributesEntry* entry : Storage().GetAllProfilesAttributes()) {
      if (!entry->IsOmitted() && !entry->IsEphemeral()) {
        profiles.push_back({entry->GetPath().BaseName().AsUTF8Unsafe(),
                            base::UTF16ToUTF8(SyncedProfileName(*entry))});
      }
    }
    std::ranges::sort(profiles, {}, &LocalProfile::dir);
    return profiles;
  }

  // Their sync ids (made on first use) and names, as lb-core takes them.
  rust::Vec<rust::String> Ids(const std::vector<LocalProfile>& profiles) {
    std::vector<std::string> ids;
    for (const LocalProfile& p : profiles) {
      ids.push_back(SyncProfileId(LocalState(), p.dir));
    }
    return ToRustStrings(ids);
  }

  rust::Vec<rust::String> Names(const std::vector<LocalProfile>& profiles) {
    std::vector<std::string> names;
    for (const LocalProfile& p : profiles) {
      names.push_back(p.name);
    }
    return ToRustStrings(names);
  }

  ProfileAttributesEntry* EntryOf(const std::string& dir) {
    return Storage().GetProfileAttributesWithPath(
        g_browser_process->profile_manager()->user_data_dir().AppendASCII(dir));
  }

  bool On() const { return SyncService::Get().state() == SyncState::kOn; }
  bool Ready() const { return SyncService::Get().ready(); }

  // SyncObserver:
  void OnSyncStateChanged() override {
    if (!On()) {
      ++match_;  // what is under way is of a group this device left
      matching_ = false;
      export_after_apply_ = false;
    }
    Match();
  }
  void OnSyncRecordsChanged() override { Apply(); }

  // ProfileAttributesStorageObserver:
  void OnProfileAdded(const base::FilePath&) override { Changed(); }
  void OnProfileNameChanged(const base::FilePath&, const std::u16string&) override { Changed(); }
  // Its record's delete (only that: nothing that names it is deleted, docs/design.md §8.3), and
  // this device's confirmation that it no longer has it.
  void OnProfileWasRemoved(const base::FilePath& path, const std::u16string&) override {
    const std::string dir = path.BaseName().AsUTF8Unsafe();
    const std::optional<std::string> id = FindSyncProfileId(LocalState(), dir);
    if (On() && id) {
      SyncService::Get().DeleteRecord(*id, kKind);
      SyncService::Get().ConfirmProfileGone(*id);
    }
    ForgetSyncProfileId(LocalState(), dir);
  }

  void Changed() {
    if (!applying_ && Ready()) {
      export_timer_.Start(FROM_HERE, kExportAfter,
                          base::BindOnce(&ProfileSync::Export, base::Unretained(this)));
    }
  }

  // Once this device has read the group, each time sync is on: the profiles meet the group's,
  // go up, and the other mirrors start.
  void Match() {
    if (!On() || !SyncService::Get().has_read() || Ready() || matching_) {
      return;
    }
    matching_ = true;
    SyncService::Get().MirrorTarget(
        kKind, "", "",
        base::BindOnce(&ProfileSync::OnMatch, weak_.GetWeakPtr(), ++match_));
  }

  void OnMatch(int match, std::string json) {
    if (match != match_) {
      return;
    }
    // The profiles the group has now: a device replacing its copy keeps its other ones whole.
    SyncService::Get().MetGroupProfiles(json);
    const std::vector<LocalProfile> profiles = Profiles();
    std::vector<std::string> ids, names, dirs;
    for (const LocalProfile& p : profiles) {
      ids.push_back(SyncProfileId(LocalState(), p.dir));
      names.push_back(p.name);
      dirs.push_back(p.dir);
    }
    SyncService::Get().MeetProfiles(
        ids, std::move(names),
        base::BindOnce(&ProfileSync::OnProfileIds, weak_.GetWeakPtr(), match, std::move(dirs),
                       ids));
  }

  // Each profile takes the id lb-core says (Engine::meet_profiles: one the group never had takes
  // that of the group's profile with its name).
  void OnProfileIds(int match,
                    std::vector<std::string> dirs,
                    std::vector<std::string> ids,
                    std::vector<std::string> adopted) {
    if (match != match_) {
      return;
    }
    for (size_t i = 0; i < dirs.size() && i < ids.size() && i < adopted.size(); ++i) {
      // Not one deleted here meanwhile, which has no id any more.
      if (adopted[i] != ids[i] && FindSyncProfileId(LocalState(), dirs[i]) == ids[i]) {
        TakeId(dirs[i], adopted[i]);
      }
    }
    // Its spaces meet the group's too, before they go up.
    MatchSpaces(base::BindOnce(&ProfileSync::OnSpacesMatched, weak_.GetWeakPtr(), match));
  }

  // On disk at once: lb-core has saved the profile under its new id, and one still under the old
  // id at the next start would be a profile the group deleted.
  void TakeId(const std::string& dir, const std::string& id) {
    SetSyncProfileId(LocalState(), dir, id);
    LocalState().CommitPendingWrite();
  }

  void OnSpacesMatched(int match) {
    if (match != match_) {
      return;
    }
    matching_ = false;
    // The spaces it has as it joins: one made later is new, whatever this device replaces.
    std::vector<std::string> spaces;
    for (const Space& space : ReadSpacesWithProfiles(LocalState())) {
      spaces.push_back(space.id);
    }
    SyncService::Get().MetGroupSpaces(spaces);
    // The profiles go up before the other mirrors start: one deleted while sync was loading is
    // deleted before its spaces are reported gone, so those stay for a device that keeps it
    // (docs/design.md §8.3).
    export_after_apply_ =
        ProfilesStartFor(SyncService::Get().SendsOwnCopy(kKind, std::string())) ==
        ProfilesStart::kApplyThenSend;
    if (!export_after_apply_) {
      Report(/*applied=*/false);
    }
    SyncService::Get().SetProfilesMatched();
    Apply();
  }

  void Export() {
    export_timer_.Stop();
    // While one takes its new id, or the group's copy comes first, those go up after it.
    if (Ready() && renewing_ids_.empty() && !export_after_apply_) {
      Report(/*applied=*/false);
    }
  }

  // The profiles as they are now, after a change here or after applying the records.
  void Report(bool applied) {
    const std::vector<LocalProfile> profiles = Profiles();
    SyncService::Get().MirrorLocal(
        kKind, "", "", std::string(core::sync_profile_nodes(Ids(profiles), Names(profiles))),
        applied);
  }

  void OnTarget(std::string json) {
    if (!Ready()) {
      return;
    }
    if (export_timer_.IsRunning()) {
      Apply();
      return;
    }
    const std::vector<LocalProfile> profiles = Profiles();
    const core::SyncProfileChanges changes = core::sync_profile_changes(
        Ids(profiles), Names(profiles), rust::Str(json.data(), json.size()));
    applying_ = true;
    for (size_t i = 0; i < changes.rename.size() && i < changes.rename_to.size(); ++i) {
      const size_t index = static_cast<size_t>(changes.rename[i]);
      if (ProfileAttributesEntry* entry =
              index < profiles.size() ? EntryOf(profiles[index].dir) : nullptr) {
        entry->SetLocalProfileName(base::UTF8ToUTF16(std::string(changes.rename_to[i])),
                                   /*is_default_name=*/false);
      }
    }
    if (g_shell) {
      for (size_t i = 0; i < changes.create_ids.size() && i < changes.create_names.size(); ++i) {
        const std::string id(changes.create_ids[i]);
        if (ProfileDirForSyncId(LocalState(), id)) {
          continue;  // made already, not listed yet
        }
        const std::string dir =
            g_shell->CreateProfile(base::UTF8ToUTF16(std::string(changes.create_names[i])));
        if (dir.empty()) {
          LOG(ERROR) << "lb sync: could not make a profile another device has";
          continue;
        }
        // Before anything reads its id: bookmarks and spaces name the group's.
        SetSyncProfileId(LocalState(), dir, id);
        // Set up on another device: the first-run questions sync answers aren't asked here.
        MarkProfileMadeBySync(LocalState(), dir);
      }
    }
    applying_ = false;
    // What the profiles are now becomes the base; a renewed one's goes up once it has its new id.
    if (renewing_ids_.empty()) {
      Report(/*applied=*/true);
    }
    // Taking the group's copy first: what the group didn't have goes up now.
    if (std::exchange(export_after_apply_, false)) {
      SyncService::Get().TookGroupsCopy(kKind);
      Export();
    }
    // A profile goes from this device only when its record was deleted: never because the records
    // don't have it, which may only be a group that never did.
    SyncService::Get().UnconfirmedProfiles(
        base::BindOnce(&ProfileSync::OnDeletedProfiles, weak_.GetWeakPtr()));
  }

  // The profiles deleted on another device that this one hasn't confirmed yet: each is deleted
  // here too, or kept under a new id; one this device doesn't have (deleted here, or never here)
  // is confirmed, so every device can drop it once all have.
  void OnDeletedProfiles(std::vector<std::string> ids) {
    if (!Ready()) {
      return;
    }
    const std::vector<LocalProfile> profiles = Profiles();
    for (const std::string& id : ids) {
      const std::optional<std::string> dir = ProfileDirForSyncId(LocalState(), id);
      if (!dir) {
        SyncService::Get().ConfirmProfileGone(id);
        continue;
      }
      // One not listed any more is being deleted: OnProfileWasRemoved confirms it.
      if (g_shell && !renewing_ids_.contains(id) &&
          std::ranges::contains(profiles, *dir, &LocalProfile::dir) &&
          !g_shell->DeleteProfile(*dir)) {
        // Deleted on another device, kept here: it goes on under the id derived from its old
        // one, its bookmarks and spaces moved to it in the same step.
        renewing_ids_.insert(id);
        SyncService::Get().RenewProfile(
            id, base::BindOnce(&ProfileSync::OnRenewed, weak_.GetWeakPtr(), *dir, id));
      }
    }
  }

  // Profile `dir`, kept under `renewed` in place of `old`: its mirrors follow the new id.
  void OnRenewed(const std::string& dir, const std::string& old, std::string renewed) {
    renewing_ids_.erase(old);
    if (!renewed.empty() && FindSyncProfileId(LocalState(), dir) == old) {
      TakeId(dir, renewed);
    }
    Export();
  }

  bool started_ = false;
  // The profiles are meeting the group's; `match_` tells the meeting under way from one of a
  // group this device left since.
  bool matching_ = false;
  int match_ = 0;
  // The profiles taking a new id (RenewProfile), by their old one.
  std::set<std::string> renewing_ids_;
  bool applying_ = false;
  bool export_after_apply_ = false;
  base::OneShotTimer export_timer_;
  base::ScopedObservation<ProfileAttributesStorage, ProfileAttributesStorageObserver>
      storage_observation_{this};
  base::WeakPtrFactory<ProfileSync> weak_{this};
};

}  // namespace

void SetProfileSyncShell(ProfileSyncShell* shell) {
  g_shell = shell;
  if (shell && g_sync) {
    g_sync->Apply();
  }
}

std::u16string SyncedProfileName(const ProfileAttributesEntry& entry) {
  if (entry.IsUsingDefaultName() &&
      entry.GetPath().BaseName().AsUTF8Unsafe() == chrome::kInitialProfile) {
    return kFirstProfileName;
  }
  return entry.GetLocalProfileName();
}

void DeleteSyncedProfile(const std::string& dir) {
  const std::optional<std::string> id = FindSyncProfileId(LocalState(), dir);
  if (id && SyncService::Get().state() == SyncState::kOn) {
    SyncService::Get().DeleteRecord(*id, kKind);
  }
}

void StartProfileSync() {
  static base::NoDestructor<ProfileSync> sync;
  sync->Start();
}

}  // namespace lb

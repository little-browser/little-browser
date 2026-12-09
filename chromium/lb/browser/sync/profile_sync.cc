// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/profile_sync.h"

#include <algorithm>
#include <optional>
#include <string>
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
#include "lb/browser/sync/space_sync.h"
#include "lb/browser/sync/sync_profiles.h"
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
  void OnSyncStateChanged() override { Match(); }
  void OnSyncRecordsChanged() override { Apply(); }

  // ProfileAttributesStorageObserver:
  void OnProfileAdded(const base::FilePath&) override { Changed(); }
  void OnProfileNameChanged(const base::FilePath&, const std::u16string&) override { Changed(); }
  void OnProfileWasRemoved(const base::FilePath& path, const std::u16string&) override {
    const std::string dir = path.BaseName().AsUTF8Unsafe();
    if (On()) {
      SyncService::Get().DeleteRecord(SyncProfileId(LocalState(), dir), kKind);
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
    SyncService::Get().MirrorTarget(kKind, "", "",
                                    base::BindOnce(&ProfileSync::OnMatch, weak_.GetWeakPtr()));
  }

  void OnMatch(std::string json) {
    matching_ = false;
    if (!On()) {
      return;
    }
    // The profiles the group has now: a device replacing its copy keeps its other ones whole.
    SyncService::Get().MetGroupProfiles(json);
    const std::vector<LocalProfile> profiles = Profiles();
    const rust::Vec<rust::String> ids = Ids(profiles);
    const rust::Vec<rust::String> adopted =
        core::sync_profile_ids(ids, Names(profiles), rust::Str(json.data(), json.size()));
    for (size_t i = 0; i < profiles.size() && i < adopted.size(); ++i) {
      if (adopted[i] != ids[i]) {
        SetSyncProfileId(LocalState(), profiles[i].dir, std::string(adopted[i]));
      }
    }
    // Its spaces meet the group's too, before they go up.
    matching_ = true;
    MatchSpaces(base::BindOnce(&ProfileSync::OnSpacesMatched, weak_.GetWeakPtr()));
  }

  void OnSpacesMatched() {
    matching_ = false;
    if (!On()) {
      return;
    }
    SyncService::Get().SetProfilesMatched();
    Export();
    Apply();
  }

  void Export() {
    export_timer_.Stop();
    if (!Ready()) {
      return;
    }
    const std::vector<LocalProfile> profiles = Profiles();
    SyncService::Get().MirrorLocal(kKind, "", "",
                                   std::string(core::sync_profile_nodes(Ids(profiles),
                                                                        Names(profiles))));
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
    bool renewed = false;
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
      for (int64_t index : changes.gone) {
        if (index < 0 || static_cast<size_t>(index) >= profiles.size()) {
          continue;
        }
        const std::string& dir = profiles[static_cast<size_t>(index)].dir;
        if (!g_shell->DeleteProfile(dir)) {
          // Deleted on another device, kept here: it goes up again as a profile of its own.
          NewSyncProfileId(LocalState(), dir);
          renewed = true;
        }
      }
    }
    applying_ = false;
    if (renewed) {
      Export();
    }
  }

  bool started_ = false;
  bool matching_ = false;
  bool applying_ = false;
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

void StartProfileSync() {
  static base::NoDestructor<ProfileSync> sync;
  sync->Start();
}

}  // namespace lb

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/webui/spaces_settings_handler.h"

#include <algorithm>
#include <optional>
#include <set>
#include <string>
#include <utility>
#include <vector>

#include "base/functional/bind.h"
#include "base/no_destructor.h"
#include "base/strings/stringprintf.h"
#include "base/strings/utf_string_conversions.h"
#include "build/build_config.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/profiles/delete_profile_helper.h"
#include "chrome/browser/profiles/nuke_profile_directory_utils.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_attributes_entry.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "chrome/browser/profiles/profile_metrics.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/chrome_pages.h"
#include "chrome/browser/ui/webui/profile_helper.h"
#include "chrome/common/chrome_constants.h"
#include "components/prefs/pref_service.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/web_contents.h"
#include "content/public/browser/web_ui.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/spaces/archive_store.h"
#include "lb/browser/spaces/space_model.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/browser/sync/profile_sync.h"
#include "lb/browser/ui/views/sidebar/sidebar_controller.h"
#include "lb/browser/ui/views/sync/sync_dialog.h"
#include "lb/browser/unlock/browser_lock.h"
#include "lb/browser/unlock/system_unlock.h"

namespace lb {

namespace {

PrefService& LocalState() {
  return *g_browser_process->local_state();
}

// A space colour's tint as CSS ("#rrggbb"), for the page's swatches (lb-core's space_tint, the
// colour the sidebar takes).
std::string TintCss(int hue) {
  const uint32_t argb = SpaceTintArgb(hue);
  return base::StringPrintf("#%06x", argb & 0xffffff);
}

std::string DirOf(const ProfileAttributesEntry& entry) {
  return entry.GetPath().BaseName().AsUTF8Unsafe();
}

// The profiles people have: not those being deleted or Chromium's hidden ones.
std::vector<ProfileAttributesEntry*> ListedProfiles() {
  std::vector<ProfileAttributesEntry*> listed;
  ProfileManager* manager = g_browser_process->profile_manager();
  if (!manager) {
    return listed;
  }
  for (ProfileAttributesEntry* entry :
       manager->GetProfileAttributesStorage().GetAllProfilesAttributesSortedForDisplay()) {
    if (!entry->IsOmitted() && !entry->IsEphemeral()) {
      listed.push_back(entry);
    }
  }
  return listed;
}

std::vector<std::string> ProfileDirs() {
  std::vector<std::string> dirs;
  for (const ProfileAttributesEntry* entry : ListedProfiles()) {
    dirs.push_back(DirOf(*entry));
  }
  return dirs;
}

ProfileAttributesEntry* ProfileEntry(const std::string& dir) {
  for (ProfileAttributesEntry* entry : ListedProfiles()) {
    if (DirOf(*entry) == dir) {
      return entry;
    }
  }
  return nullptr;
}

// The profiles whose spaces a SpacesOfDeletedProfile waits to remove.
std::set<base::FilePath>& Watched() {
  static base::NoDestructor<std::set<base::FilePath>> watched;
  return *watched;
}

// Removes a deleted profile's spaces and archived tabs once Chromium has taken the profile away,
// then itself. One per profile: if the deletion is cancelled (Stay on a page's leave prompt), it
// waits for the next.
class SpacesOfDeletedProfile : public ProfileAttributesStorageObserver {
 public:
  SpacesOfDeletedProfile(ProfileAttributesStorage& storage, base::FilePath path)
      : path_(std::move(path)) {
    Watched().insert(path_);
    observation_.Observe(&storage);
  }

  void OnProfileWasRemoved(const base::FilePath& profile_path,
                           const std::u16string& profile_name) override {
    if (profile_path != path_) {
      return;
    }
    DeleteSyncedProfile(path_.BaseName().AsUTF8Unsafe());
    RemoveSpacesOfProfile(LocalState(), path_.BaseName().AsUTF8Unsafe());
    Watched().erase(path_);
    delete this;
  }

 private:
  base::FilePath path_;
  base::ScopedObservation<ProfileAttributesStorage, ProfileAttributesStorageObserver> observation_{
      this};
};

}  // namespace

void DeleteProfileWithSpaces(const std::string& dir) {
  ProfileManager* manager = g_browser_process->profile_manager();
  ProfileAttributesEntry* entry = ProfileEntry(dir);
  if (!manager || !entry ||
      !CanDeleteProfile(dir, ProfileDirs(), ReadSpaces(LocalState(), chrome::kInitialProfile))) {
    return;
  }
  const base::FilePath path = entry->GetPath();
  if (IsProfileDirectoryMarkedForDeletion(path)) {
    return;  // already on its way out
  }
  if (!Watched().contains(path)) {
    new SpacesOfDeletedProfile(manager->GetProfileAttributesStorage(), path);
  }
  // When it was the profile in use, the next one opens a window, as Chromium's Settings do: with
  // none, the app would be left without a window (or quit, off macOS).
  manager->GetDeleteProfileHelper().MaybeScheduleProfileForDeletion(
      path, base::BindOnce(&webui::OpenNewWindowForProfile),
      ProfileMetrics::DELETE_PROFILE_SETTINGS);
}

namespace {

class ProfileSyncHooks : public ProfileSyncShell {
 public:
  std::string CreateProfile(const std::u16string& name) override {
    ProfileManager* manager = g_browser_process->profile_manager();
    if (!manager || name.empty()) {
      return std::string();
    }
    // Chromium adds the profile's entry before it returns: the new one is the entry not listed
    // before.
    ProfileAttributesStorage& storage = manager->GetProfileAttributesStorage();
    std::set<base::FilePath> before;
    for (const ProfileAttributesEntry* entry : storage.GetAllProfilesAttributes()) {
      before.insert(entry->GetPath());
    }
    ProfileManager::CreateMultiProfileAsync(name, storage.ChooseAvatarIconIndexForNewProfile(),
                                            /*is_hidden=*/false, base::DoNothing());
    for (const ProfileAttributesEntry* entry : storage.GetAllProfilesAttributes()) {
      if (!before.contains(entry->GetPath())) {
        return DirOf(*entry);
      }
    }
    return std::string();
  }

  bool DeleteProfile(const std::string& dir) override {
    const ProfileAttributesEntry* entry = ProfileEntry(dir);
    if (!entry) {
      return true;  // gone already, or on its way
    }
    if (!CanDeleteProfile(dir, ProfileDirs(), ReadSpaces(LocalState(), chrome::kInitialProfile))) {
      return false;
    }
    DeleteProfileWithSpaces(dir);
    return true;
  }
};

}  // namespace

void ConnectProfileSync() {
  static base::NoDestructor<ProfileSyncHooks> hooks;
  static bool connected = false;
  if (!connected) {
    connected = true;
    SetProfileSyncShell(hooks.get());
  }
}

SpacesSettingsHandler::SpacesSettingsHandler() = default;
SpacesSettingsHandler::~SpacesSettingsHandler() {
  // A tab that closes needn't disallow JavaScript first.
  EndLockQuestion();
}

void SpacesSettingsHandler::RegisterMessages() {
  const auto add = [this](const char* name,
                          void (SpacesSettingsHandler::*handler)(const base::ListValue&)) {
    web_ui()->RegisterMessageCallback(name, base::BindRepeating(handler, base::Unretained(this)));
  };
  add("lbGetSpaces", &SpacesSettingsHandler::HandleGetSpaces);
  add("lbSetAutoArchive", &SpacesSettingsHandler::HandleSetAutoArchive);
  add("lbRenameSpace", &SpacesSettingsHandler::HandleRenameSpace);
  add("lbSetSpaceIcon", &SpacesSettingsHandler::HandleSetSpaceIcon);
  add("lbSetSpaceHue", &SpacesSettingsHandler::HandleSetSpaceHue);
  add("lbMoveSpace", &SpacesSettingsHandler::HandleMoveSpace);
  add("lbDropSpace", &SpacesSettingsHandler::HandleDropSpace);
  add("lbDeleteSpace", &SpacesSettingsHandler::HandleDeleteSpace);
  add("lbNewSpace", &SpacesSettingsHandler::HandleNewSpace);
  add("lbGetProfiles", &SpacesSettingsHandler::HandleGetProfiles);
  add("lbRenameProfile", &SpacesSettingsHandler::HandleRenameProfile);
  add("lbDeleteProfile", &SpacesSettingsHandler::HandleDeleteProfile);
  add("lbOpenProfileSettings", &SpacesSettingsHandler::HandleOpenProfileSettings);
  add("lbShowSyncDialog", &SpacesSettingsHandler::HandleShowSyncDialog);
  add("lbGetBrowserLock", &SpacesSettingsHandler::HandleGetBrowserLock);
  add("lbSetBrowserLock", &SpacesSettingsHandler::HandleSetBrowserLock);
  add("lbImportIntoProfile", &SpacesSettingsHandler::HandleImportIntoProfile);
  add("lbNewProfile", &SpacesSettingsHandler::HandleNewProfile);
}

void SpacesSettingsHandler::OnJavascriptAllowed() {
  local_state_registrar_.Init(&LocalState());
  local_state_registrar_.Add(kSpacesPref, base::BindRepeating(&SpacesSettingsHandler::NotifyChanged,
                                                              base::Unretained(this)));
  // The setting can change from sync.
  local_state_registrar_.Add(kAutoArchivePref,
                             base::BindRepeating(&SpacesSettingsHandler::NotifyChanged,
                                                 base::Unretained(this)));
  // Another window's Settings can change it.
  lock_observation_.Observe(&GetBrowserLock());
  if (ProfileManager* manager = g_browser_process->profile_manager()) {
    storage_observation_.Observe(&manager->GetProfileAttributesStorage());
  }
}

void SpacesSettingsHandler::OnJavascriptDisallowed() {
  weak_.InvalidateWeakPtrs();
  local_state_registrar_.RemoveAll();
  storage_observation_.Reset();
  lock_observation_.Reset();
  EndLockQuestion();
}

void SpacesSettingsHandler::EndLockQuestion() {
  // The page is gone, and its question with it.
  if (std::exchange(asking_to_set_lock_, false)) {
    CancelUnlockQuestion();
  }
}

void SpacesSettingsHandler::OnBrowserLockSettingChanged() {
  if (IsJavascriptAllowed()) {
    FireWebUIListener("lb-lock-changed");
  }
}

void SpacesSettingsHandler::OnProfileAdded(const base::FilePath& profile_path) {
  NotifyChanged();
}

void SpacesSettingsHandler::OnProfileWasRemoved(const base::FilePath& profile_path,
                                                const std::u16string& profile_name) {
  NotifyChanged();
}

void SpacesSettingsHandler::OnProfileNameChanged(const base::FilePath& profile_path,
                                                 const std::u16string& old_profile_name) {
  NotifyChanged();
}

void SpacesSettingsHandler::NotifyChanged() {
  if (IsJavascriptAllowed()) {
    FireWebUIListener("lb-spaces-changed");
  }
}

void SpacesSettingsHandler::HandleShowSyncDialog(const base::ListValue& args) {
  tabs::TabInterface* tab = tabs::TabInterface::MaybeGetFromContents(web_ui()->GetWebContents());
  if (BrowserWindowInterface* browser = tab ? tab->GetBrowserWindowInterface() : nullptr) {
    ShowSyncDialog(browser);
  }
}

void SpacesSettingsHandler::HandleGetBrowserLock(const base::ListValue& args) {
  if (args.empty()) {
    return;
  }
  AllowJavascript();
  base::ListValue choices;
  for (int choice : BrowserLock::Choices(/*phone=*/false)) {
    choices.Append(base::DictValue()
                       .Set("value", choice)
                       .Set("label", base::UTF16ToUTF8(BrowserLock::ChoiceLabel(choice))));
  }
  ResolveJavascriptCallback(args[0], base::DictValue()
                                         .Set("supported", BUILDFLAG(IS_MAC) ? true : false)
                                         .Set("canAsk", CanAskForUnlock())
                                         .Set("setting", GetBrowserLock().setting())
                                         .Set("choices", std::move(choices)));
}

void SpacesSettingsHandler::HandleSetBrowserLock(const base::ListValue& args) {
  if (args.empty() || !args[0].is_int()) {
    return;
  }
  AllowJavascript();
  if (asking_to_set_lock_ || !CanAskForUnlock()) {
    OnBrowserLockSettingChanged();  // The row shows the setting again.
    return;
  }
  asking_to_set_lock_ = true;
  AskForUnlock(UnlockReason::kChangeLock,
               base::BindOnce(&SpacesSettingsHandler::OnUnlockedToSetLock, weak_.GetWeakPtr(),
                              args[0].GetInt()));
}

void SpacesSettingsHandler::OnUnlockedToSetLock(int setting, std::optional<UnlockProof> proof) {
  asking_to_set_lock_ = false;
  if (proof) {
    GetBrowserLock().Set(setting, *std::move(proof));
  }
  OnBrowserLockSettingChanged();
}

SidebarController* SpacesSettingsHandler::Controller() {
  tabs::TabInterface* tab = tabs::TabInterface::MaybeGetFromContents(web_ui()->GetWebContents());
  BrowserWindowInterface* browser = tab ? tab->GetBrowserWindowInterface() : nullptr;
  return browser ? SidebarController::FromBrowser(browser) : nullptr;
}

std::optional<size_t> SpacesSettingsHandler::IndexOf(const std::string& id) {
  SidebarController* controller = Controller();
  if (!controller) {
    return std::nullopt;
  }
  const std::vector<Space> spaces = controller->GetSpaces();
  for (size_t i = 0; i < spaces.size(); ++i) {
    if (spaces[i].id == id) {
      return i;
    }
  }
  return std::nullopt;
}

base::DictValue SpacesSettingsHandler::SpacesInfo() {
  base::ListValue spaces;
  SidebarController* controller = Controller();
  if (controller && !controller->IsPrivate()) {
    const std::vector<Space> all = controller->GetSpaces();
    for (size_t i = 0; i < all.size(); ++i) {
      spaces.Append(base::DictValue()
                        .Set("id", all[i].id)
                        .Set("name", all[i].name)
                        .Set("icon", all[i].icon)
                        .Set("hue", all[i].hue)
                        .Set("colour", static_cast<int>(NearestSpaceColour(all[i].hue)))
                        .Set("tint", TintCss(all[i].hue))
                        .Set("profileName", all[i].profile_name)
                        .Set("canDelete", controller->CanDeleteSpace(i)));
    }
  }
  base::ListValue icons;
  for (const std::string& icon : SpaceIcons()) {
    icons.Append(icon);
  }
  base::ListValue colours;
  for (const SpaceColour& colour : SpaceColours()) {
    colours.Append(base::DictValue()
                       .Set("name", colour.name)
                       .Set("hue", colour.hue)
                       .Set("tint", TintCss(colour.hue)));
  }
  return base::DictValue()
      .Set("spaces", std::move(spaces))
      .Set("icons", std::move(icons))
      .Set("colours", std::move(colours))
      .Set("autoArchive", static_cast<int>(GetAutoArchive(LocalState())));
}

base::ListValue SpacesSettingsHandler::ProfilesInfo() {
  const std::vector<Space> spaces = ReadSpaces(LocalState(), chrome::kInitialProfile);
  const std::vector<std::string> dirs = ProfileDirs();
  std::string current;
  if (SidebarController* controller = Controller()) {
    current = controller->GetProfileBaseName();
  }
  base::ListValue profiles;
  for (const std::string& dir : dirs) {
    base::ListValue names;
    for (const Space& space : spaces) {
      if (space.profile == dir) {
        names.Append(space.icon + " " + space.name);
      }
    }
    profiles.Append(base::DictValue()
                        .Set("dir", dir)
                        .Set("name", ProfileDisplayName(dir))
                        .Set("spaces", std::move(names))
                        .Set("isCurrent", dir == current)
                        .Set("canDelete", CanDeleteProfile(dir, dirs, spaces)));
  }
  return profiles;
}

void SpacesSettingsHandler::HandleSetAutoArchive(const base::ListValue& args) {
  // One of the four choices; anything else is ignored.
  if (args.size() == 1 && args[0].is_int() && args[0].GetInt() >= 0 &&
      args[0].GetInt() <= static_cast<int>(AutoArchive::kNever)) {
    SetAutoArchive(LocalState(), static_cast<AutoArchive>(args[0].GetInt()));
  }
}

void SpacesSettingsHandler::HandleGetSpaces(const base::ListValue& args) {
  AllowJavascript();
  ResolveJavascriptCallback(args[0], SpacesInfo());
}

void SpacesSettingsHandler::HandleRenameSpace(const base::ListValue& args) {
  const std::optional<size_t> index = IndexOf(args[0].GetString());
  if (index && !args[1].GetString().empty()) {
    Controller()->RenameSpace(*index, args[1].GetString());
  }
}

void SpacesSettingsHandler::HandleSetSpaceIcon(const base::ListValue& args) {
  if (const std::optional<size_t> index = IndexOf(args[0].GetString())) {
    Controller()->SetSpaceIcon(*index, args[1].GetString());
  }
}

void SpacesSettingsHandler::HandleSetSpaceHue(const base::ListValue& args) {
  if (const std::optional<size_t> index = IndexOf(args[0].GetString())) {
    Controller()->SetSpaceHue(*index, args[1].GetInt());
  }
}

void SpacesSettingsHandler::HandleMoveSpace(const base::ListValue& args) {
  if (const std::optional<size_t> index = IndexOf(args[0].GetString())) {
    Controller()->MoveSpace(*index, static_cast<size_t>(std::max(0, args[1].GetInt())));
  }
}

// A row dropped with the pointer at args[2], given the rows' centres (args[1]) down the list.
void SpacesSettingsHandler::HandleDropSpace(const base::ListValue& args) {
  const std::optional<size_t> index = IndexOf(args[0].GetString());
  if (!index) {
    return;
  }
  std::vector<int> centres;
  for (const base::Value& centre : args[1].GetList()) {
    centres.push_back(static_cast<int>(centre.GetDouble()));
  }
  Controller()->MoveSpace(*index,
                          SpaceDropIndex(centres, *index, static_cast<int>(args[2].GetDouble())));
}

void SpacesSettingsHandler::HandleDeleteSpace(const base::ListValue& args) {
  if (const std::optional<size_t> index = IndexOf(args[0].GetString())) {
    Controller()->DeleteSpace(*index);
  }
}

void SpacesSettingsHandler::HandleNewSpace(const base::ListValue& args) {
  if (SidebarController* controller = Controller()) {
    controller->NewSpace();
  }
}

void SpacesSettingsHandler::HandleGetProfiles(const base::ListValue& args) {
  AllowJavascript();
  ResolveJavascriptCallback(args[0], ProfilesInfo());
}

void SpacesSettingsHandler::HandleRenameProfile(const base::ListValue& args) {
  const std::u16string name = base::UTF8ToUTF16(args[1].GetString());
  if (ProfileAttributesEntry* entry = ProfileEntry(args[0].GetString()); entry && !name.empty()) {
    entry->SetLocalProfileName(name, /*is_default_name=*/false);
  }
}

void SpacesSettingsHandler::HandleDeleteProfile(const base::ListValue& args) {
  DeleteProfileWithSpaces(args[0].GetString());
}

void SpacesSettingsHandler::OpenSettingsOf(const std::string& dir, const std::string& sub_page) {
  ProfileManager* manager = g_browser_process->profile_manager();
  ProfileAttributesEntry* entry = ProfileEntry(dir);
  if (!manager || !entry) {
    return;
  }
  manager->LoadProfileByPath(entry->GetPath(), /*incognito=*/false,
                             base::BindOnce(
                                 [](std::string sub_page, Profile* profile) {
                                   if (profile) {
                                     chrome::ShowSettingsSubPageForProfile(profile, sub_page);
                                   }
                                 },
                                 sub_page));
}

// All of another profile's settings (search engine, passwords, extensions): its own Settings,
// in a window of that profile.
void SpacesSettingsHandler::HandleOpenProfileSettings(const base::ListValue& args) {
  OpenSettingsOf(args[0].GetString(), std::string());
}

// Import into another profile: its Settings' import, which opens the import dialog in its window.
void SpacesSettingsHandler::HandleImportIntoProfile(const base::ListValue& args) {
  OpenSettingsOf(args[0].GetString(), "importData");
}

// A new profile, with a first space of its name so it can be shown (a profile is reached through
// its spaces); the window shows that space, in the new profile's window.
void SpacesSettingsHandler::HandleNewProfile(const base::ListValue& args) {
  SidebarController* controller = Controller();
  const std::string name = args[0].GetString();
  if (!controller || controller->IsPrivate() || name.empty()) {
    return;
  }
  const std::vector<Space> spaces = controller->GetSpaces();
  controller->CreateSpace(name, NextSpaceIcon(spaces), NextSpaceHue(spaces), std::string(),
                          base::UTF8ToUTF16(name));
}

}  // namespace lb

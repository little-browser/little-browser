// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_WEBUI_SPACES_SETTINGS_HANDLER_H_
#define LB_BROWSER_UI_WEBUI_SPACES_SETTINGS_HANDLER_H_

#include <optional>

#include "base/memory/weak_ptr.h"
#include "base/scoped_observation.h"
#include "base/values.h"
#include "chrome/browser/profiles/profile_attributes_storage.h"
#include "chrome/browser/profiles/profile_attributes_storage_observer.h"
#include "chrome/browser/ui/webui/settings/settings_page_ui_handler.h"
#include "components/prefs/pref_change_registrar.h"
#include "lb/browser/unlock/browser_lock.h"
#include "lb/browser/unlock/device_unlock.h"

namespace lb {

class SidebarController;

// Settings › Spaces and the list of profiles on Settings › Profiles (docs/ux.md §5;
// chrome/browser/resources/settings/lb_spaces, desktop/patches/lb/spaces-settings-ui.patch).
// The spaces in order, each renamed, given an icon or colour, moved or deleted from there, and a
// new space; every profile, renamed, its spaces named, its own Settings opened and deleted with
// its spaces. Tells the page when spaces or profiles change, wherever they changed. Settings' Sync
// opens the sync dialog through it, and Settings' Lock Little Browser is its too.
class SpacesSettingsHandler : public settings::SettingsPageUIHandler,
                              public ProfileAttributesStorageObserver,
                              public BrowserLock::Observer {
 public:
  SpacesSettingsHandler();
  SpacesSettingsHandler(const SpacesSettingsHandler&) = delete;
  SpacesSettingsHandler& operator=(const SpacesSettingsHandler&) = delete;
  ~SpacesSettingsHandler() override;

  // content::WebUIMessageHandler:
  void RegisterMessages() override;

  // ProfileAttributesStorageObserver:
  void OnProfileAdded(const base::FilePath& profile_path) override;
  void OnProfileWasRemoved(const base::FilePath& profile_path,
                           const std::u16string& profile_name) override;
  void OnProfileNameChanged(const base::FilePath& profile_path,
                            const std::u16string& old_profile_name) override;

  // BrowserLock::Observer:
  void OnBrowserLockSettingChanged() override;

 private:
  // settings::SettingsPageUIHandler:
  void OnJavascriptAllowed() override;
  void OnJavascriptDisallowed() override;

  // The window the page is in, whose sidebar acts on the spaces.
  SidebarController* Controller();
  // The index of the space with `id` among the controller's spaces.
  std::optional<size_t> IndexOf(const std::string& id);
  void NotifyChanged();

  void HandleGetSpaces(const base::ListValue& args);
  // How long unused today tabs stay (spaces/archive_store.h's AutoArchive value).
  void HandleSetAutoArchive(const base::ListValue& args);
  void HandleRenameSpace(const base::ListValue& args);
  void HandleSetSpaceIcon(const base::ListValue& args);
  void HandleSetSpaceHue(const base::ListValue& args);
  void HandleMoveSpace(const base::ListValue& args);
  void HandleDropSpace(const base::ListValue& args);
  void HandleDeleteSpace(const base::ListValue& args);
  void HandleNewSpace(const base::ListValue& args);
  void HandleGetProfiles(const base::ListValue& args);
  void HandleRenameProfile(const base::ListValue& args);
  void HandleDeleteProfile(const base::ListValue& args);
  void HandleOpenProfileSettings(const base::ListValue& args);
  // Settings' Sync (desktop/patches/lb/sync-settings-row-ui.patch): the sync dialog, over the
  // page's window.
  void HandleShowSyncDialog(const base::ListValue& args);
  // Settings' Lock Little Browser (desktop/patches/lb/browser-lock-ui.patch; docs/ux.md "Device
  // unlock"): the setting, its choices and whether there is an unlock to ask for; and a change to
  // it, which takes the unlock. The page is told how it stands after, changed or not.
  void HandleGetBrowserLock(const base::ListValue& args);
  void HandleSetBrowserLock(const base::ListValue& args);
  // Ends the unlock's question that a pick of the lock asked, if it is up.
  void EndLockQuestion();
  void OnUnlockedToSetLock(int setting, std::optional<UnlockProof> proof);
  void HandleImportIntoProfile(const base::ListValue& args);
  void HandleNewProfile(const base::ListValue& args);
  // Loads the profile in `dir` and opens its own Settings at `sub_page` (its window's).
  void OpenSettingsOf(const std::string& dir, const std::string& sub_page);

  base::DictValue SpacesInfo();
  base::ListValue ProfilesInfo();

  PrefChangeRegistrar local_state_registrar_;
  base::ScopedObservation<ProfileAttributesStorage, ProfileAttributesStorageObserver>
      storage_observation_{this};
  base::ScopedObservation<BrowserLock, BrowserLock::Observer> lock_observation_{this};
  // The system's dialog is up for a change this page asked for.
  bool asking_to_set_lock_ = false;
  base::WeakPtrFactory<SpacesSettingsHandler> weak_{this};
};

// Deletes the profile in `dir` (a profile directory's base name) and, once it is gone, its spaces
// with their saved tabs and its archived tabs (docs/ux.md §5). Its windows close first, as
// Chromium closes them.
// Nothing if CanDeleteProfile says no.
void DeleteProfileWithSpaces(const std::string& dir);

// Makes and deletes profiles as profile sync says (lb/browser/sync/profile_sync.h), as Settings
// does. Safe to call more than once.
void ConnectProfileSync();

}  // namespace lb

#endif  // LB_BROWSER_UI_WEBUI_SPACES_SETTINGS_HANDLER_H_

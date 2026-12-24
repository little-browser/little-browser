// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_PREFS_LB_PREFS_H_
#define LB_BROWSER_PREFS_LB_PREFS_H_

#include "build/build_config.h"

class PrefRegistrySimple;

namespace user_prefs {
class PrefRegistrySyncable;
}  // namespace user_prefs

namespace lb {

// Our prefs that every Chromium platform keeps, in the same form, so devices read each other's
// (docs/android-ui.md, "One state format").

// Local State (browser-wide): the spaces, and the saved tabs of each space no window shows (kept
// apart from lb.spaces so saving tabs doesn't notify every window that observes the spaces).
inline constexpr char kSpacesPref[] = "lb.spaces";
inline constexpr char kSpaceTabsPref[] = "lb.space_tabs";
// Local State: by space id, the sync ids of the tabs sync closed while no window had the space
// (spaces/space_store.h, NoteSyncedUnshown).
inline constexpr char kSyncedUnshownPref[] = "lb.synced_unshown";
// Local State, Android: by space id, the tabs its window last saved: Chromium's tab id to sync id
// (spaces/space_store.h, WriteWindowTabs).
inline constexpr char kWindowTabsPref[] = "lb.window_tabs";
// Local State: auto-archive's setting (spaces/archive_store.h's AutoArchive) and the archive.
inline constexpr char kAutoArchivePref[] = "lb.auto_archive";
inline constexpr char kArchivePref[] = "lb.archive";
// Local State: whether first run asked how long unused tabs stay (once per browser).
inline constexpr char kAutoArchiveAskedPref[] = "lb.auto_archive_asked";
// Local State: the browser lock's setting (unlock/browser_lock.h), and whether first run asked it
// (once per browser). Neither syncs.
inline constexpr char kBrowserLockPref[] = "lb.browser_lock";
inline constexpr char kBrowserLockAskedPref[] = "lb.browser_lock_asked";
// Local State: the directories (base names) of profiles deleted while loaded, wiped at the next
// start before anything loads them (Android: Chromium's deletion helper is the desktop's only).
inline constexpr char kDeletedProfilesPref[] = "lb.deleted_profiles";
// Local State: when the ad blocker's filter lists were last downloaded.
inline constexpr char kFilterListsUpdatedPref[] = "lb.filter_lists_updated";
// Local State: each profile's id in sync records, by profile directory (sync/sync_profiles.h).
inline constexpr char kSyncProfilesPref[] = "lb.sync_profiles";
// Local State: while this device replaces its copy with the group's it joined (lb-core's
// sync/own_copy.rs `Replacing`, as JSON); empty otherwise.
inline constexpr char kSyncReplacingPref[] = "lb.sync_replacing";
// Local State: the kinds of data this device doesn't sync (sync/sync_data.h), by name, and when it
// last synced.
inline constexpr char kSyncOffPref[] = "lb.sync_off";
inline constexpr char kSyncLastSyncedPref[] = "lb.sync_last_synced";
// Local State: the directories of the profiles sync made here, from another device's
// (sync/sync_profiles.h).
inline constexpr char kSyncMadeProfilesPref[] = "lb.sync_made_profiles";

// Profile prefs: the profile's last active space, and whether first run's search engine, auto-PiP
// and password manager questions were asked in it.
inline constexpr char kActiveSpacePref[] = "lb.active_space";
inline constexpr char kSearchChoiceShownPref[] = "lb.search_choice_shown";
inline constexpr char kPasswordManagerChoiceShownPref[] = "lb.password_manager_choice_shown";
inline constexpr char kAutoPipAskedPref[] = "lb.auto_pip_asked";
// Profile pref: the user removed history that sync hasn't taken up yet (sync/history_sync.cc), so
// history that is gone wasn't lost.
inline constexpr char kSyncHistoryRemovedPref[] = "lb.sync_history_removed";

// Register the prefs above, on every platform (chromium/patches/sidebar-prefs.patch).
void RegisterLocalStatePrefs(PrefRegistrySimple* registry);
void RegisterProfilePrefs(user_prefs::PrefRegistrySyncable* registry);

#if !BUILDFLAG(IS_ANDROID)
// The desktop's own: import's Local State, and its profile prefs with the defaults it sets for
// Chromium's tab-group prefs (defined with the sidebar,
// browser/ui/views/sidebar/sidebar_controller.cc). The defaults every platform shares are in
// pref_defaults.h.
void RegisterDesktopLocalStatePrefs(PrefRegistrySimple* registry);
void RegisterDesktopProfilePrefs(user_prefs::PrefRegistrySyncable* registry);
#endif

}  // namespace lb

#endif  // LB_BROWSER_PREFS_LB_PREFS_H_

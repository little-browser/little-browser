// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/prefs/lb_prefs.h"

#include <string>

#include "base/time/time.h"
#include "components/pref_registry/pref_registry_syncable.h"
#include "components/prefs/pref_registry_simple.h"

namespace lb {

void RegisterLocalStatePrefs(PrefRegistrySimple* registry) {
  registry->RegisterListPref(kSpacesPref);
  registry->RegisterDictionaryPref(kSpaceTabsPref);
  registry->RegisterDictionaryPref(kSyncedUnshownPref);
  registry->RegisterDictionaryPref(kWindowTabsPref);
  registry->RegisterIntegerPref(kAutoArchivePref, 1);  // a week
  registry->RegisterListPref(kArchivePref);
  registry->RegisterBooleanPref(kAutoArchiveAskedPref, false);
  registry->RegisterIntegerPref(kBrowserLockPref, 0);  // it never locks
  registry->RegisterBooleanPref(kBrowserLockAskedPref, false);
  registry->RegisterListPref(kDeletedProfilesPref);
  registry->RegisterTimePref(kFilterListsUpdatedPref, base::Time());
  registry->RegisterStringPref(kSyncReplacingPref, std::string());
  registry->RegisterDictionaryPref(kSyncProfilesPref);
  registry->RegisterListPref(kSyncOffPref);
  registry->RegisterListPref(kSyncMadeProfilesPref);
  registry->RegisterTimePref(kSyncLastSyncedPref, base::Time());
}

void RegisterProfilePrefs(user_prefs::PrefRegistrySyncable* registry) {
  registry->RegisterStringPref(kActiveSpacePref, std::string());
  registry->RegisterBooleanPref(kSearchChoiceShownPref, false);
  registry->RegisterBooleanPref(kPasswordManagerChoiceShownPref, false);
  registry->RegisterBooleanPref(kAutoPipAskedPref, false);
  registry->RegisterBooleanPref(kSyncHistoryRemovedPref, false);
}

}  // namespace lb

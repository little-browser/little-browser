// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/lifetime/quit_warning.h"

#include "components/prefs/pref_registry_simple.h"

namespace lb {

void RegisterQuitWarningPrefs(PrefRegistrySimple* registry) {
  registry->RegisterBooleanPref(kWarnBeforeQuittingPref, true);
}

QuitAction QuitActionFor(bool warn_before_quitting, bool asking) {
  if (asking) {
    return QuitAction::kNothing;
  }
  return warn_before_quitting ? QuitAction::kAsk : QuitAction::kQuit;
}

}  // namespace lb

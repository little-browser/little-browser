// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/media/auto_pip.h"

#include "components/content_settings/core/browser/host_content_settings_map.h"
#include "components/content_settings/core/common/content_settings_types.h"
#include "components/prefs/pref_service.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/sync/sync_profiles.h"
#include "lb/core_bridge/tabs.rs.h"

namespace lb {

bool ShouldAskAutoPip(const PrefService& profile_prefs,
                      const PrefService& local_state,
                      std::string_view profile_dir,
                      bool off_the_record) {
  // Sync brings the setting with the search engine, as Settings.
  const bool answered = profile_prefs.GetBoolean(kAutoPipAskedPref) ||
                        SyncAnswersSearchChoice(local_state, profile_dir);
  return core::ask_setting_question(off_the_record, answered);
}

void MarkAutoPipAsked(PrefService& profile_prefs) {
  profile_prefs.SetBoolean(kAutoPipAskedPref, true);
}

bool AutoPipOn(const HostContentSettingsMap& map) {
  return map.GetDefaultContentSetting(ContentSettingsType::AUTO_PICTURE_IN_PICTURE) !=
         CONTENT_SETTING_BLOCK;
}

void SetAutoPipOn(HostContentSettingsMap& map, bool on) {
  if (on == AutoPipOn(map)) {
    return;
  }
  map.SetDefaultContentSetting(ContentSettingsType::AUTO_PICTURE_IN_PICTURE,
                               on ? CONTENT_SETTING_DEFAULT : CONTENT_SETTING_BLOCK);
}

}  // namespace lb

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_SYNCED_CONTENT_SETTINGS_H_
#define LB_BROWSER_SYNC_SYNCED_CONTENT_SETTINGS_H_

#include <string_view>

#include "base/containers/span.h"
#include "base/values.h"
#include "components/content_settings/core/common/content_settings_types.h"

class HostContentSettingsMap;

// The content settings that follow sync with Settings (docs/design.md §8.3): whether sites can
// show ads and whether playing videos pop out (auto-PiP), each as its default and the sites the
// user allowed or blocked, as lb-core's sync/settings.rs keys them.
namespace lb {

struct SyncedContentSetting {
  ContentSettingsType type;
  const char* key;          // its default: "allow" or "block"
  const char* site_prefix;  // a site's choice: the prefix, then the site's pattern
};

base::span<const SyncedContentSetting> SyncedContentSettings();

// Adds the profile's synced content settings to `settings`: each default the user (or nothing)
// set, not a policy or an extension, and each site the user allowed or blocked. Auto-PiP is on
// unless blocked: Ask, Chromium's default, counts as Allow (auto_pip.h).
void AddSyncedContentSettings(HostContentSettingsMap& map, base::DictValue& settings);

// The keys of the defaults that are still the browser's own, which nobody chose.
std::vector<std::string> UnchosenContentSettings(HostContentSettingsMap& map);

// Sets what the record `key` holds, if it is a synced content setting's. Returns whether it is.
bool SetSyncedContentSetting(HostContentSettingsMap& map,
                             std::string_view key,
                             const base::Value& value);

// A site's choice whose record `key` was removed goes back to the default.
void RemoveSyncedSite(HostContentSettingsMap& map, std::string_view key);

}  // namespace lb

#endif  // LB_BROWSER_SYNC_SYNCED_CONTENT_SETTINGS_H_

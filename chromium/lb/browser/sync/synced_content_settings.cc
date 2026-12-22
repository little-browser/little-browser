// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/synced_content_settings.h"

#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "base/strings/string_util.h"
#include "components/content_settings/core/browser/content_settings_info.h"
#include "components/content_settings/core/browser/content_settings_registry.h"
#include "components/content_settings/core/browser/content_settings_utils.h"
#include "components/content_settings/core/browser/host_content_settings_map.h"
#include "components/content_settings/core/common/content_settings.h"
#include "components/content_settings/core/common/content_settings_pattern.h"
#include "lb/browser/media/auto_pip.h"

namespace lb {
namespace {

constexpr char kAllow[] = "allow";
constexpr char kBlock[] = "block";

constexpr SyncedContentSetting kSynced[] = {
    {ContentSettingsType::ADS, "ads", "ads_site:"},
    {ContentSettingsType::AUTO_PICTURE_IN_PICTURE, "auto_pip", "auto_pip_site:"},
};

ContentSetting AllowOrBlock(const base::Value& value) {
  return value.is_string() && value.GetString() == kAllow ? CONTENT_SETTING_ALLOW
                                                          : CONTENT_SETTING_BLOCK;
}

// The synced content setting whose site choices `key` names, with the site's pattern: never every
// site, which is the default's record.
std::optional<std::pair<SyncedContentSetting, ContentSettingsPattern>> SiteKey(
    std::string_view key) {
  for (const SyncedContentSetting& setting : kSynced) {
    if (base::StartsWith(key, setting.site_prefix)) {
      const ContentSettingsPattern pattern = ContentSettingsPattern::FromString(
          key.substr(std::string_view(setting.site_prefix).size()));
      if (pattern.IsValid() && pattern != ContentSettingsPattern::Wildcard()) {
        return std::make_pair(setting, pattern);
      }
      return std::nullopt;
    }
  }
  return std::nullopt;
}

}  // namespace

base::span<const SyncedContentSetting> SyncedContentSettings() {
  return kSynced;
}

void AddSyncedContentSettings(HostContentSettingsMap& map, base::DictValue& settings) {
  for (const SyncedContentSetting& setting : kSynced) {
    content_settings::ProviderType provider;
    const ContentSetting value = map.GetDefaultContentSetting(setting.type, &provider);
    if (provider == content_settings::ProviderType::kDefaultProvider ||
        provider == content_settings::ProviderType::kPrefProvider) {
      settings.Set(setting.key, value == CONTENT_SETTING_BLOCK ? kBlock : kAllow);
    }
    for (const ContentSettingPatternSource& entry : map.GetSettingsForOneType(setting.type)) {
      if (entry.source != content_settings::ProviderType::kPrefProvider || entry.incognito ||
          entry.secondary_pattern != ContentSettingsPattern::Wildcard() ||
          entry.primary_pattern == ContentSettingsPattern::Wildcard()) {
        continue;
      }
      const ContentSetting site = entry.GetContentSetting();
      if (site == CONTENT_SETTING_ALLOW || site == CONTENT_SETTING_BLOCK) {
        settings.Set(setting.site_prefix + entry.primary_pattern.ToString(),
                     site == CONTENT_SETTING_ALLOW ? kAllow : kBlock);
      }
    }
  }
}

std::vector<std::string> UnchosenContentSettings(HostContentSettingsMap& map) {
  std::vector<std::string> unchosen;
  for (const SyncedContentSetting& setting : kSynced) {
    const content_settings::ContentSettingsInfo* info =
        content_settings::ContentSettingsRegistry::GetInstance()->Get(setting.type);
    if (info && map.GetDefaultContentSetting(setting.type) == info->GetInitialDefaultSetting()) {
      unchosen.push_back(setting.key);
    }
  }
  return unchosen;
}

bool SetSyncedContentSetting(HostContentSettingsMap& map,
                             std::string_view key,
                             const base::Value& value) {
  for (const SyncedContentSetting& setting : kSynced) {
    if (key == setting.key) {
      if (setting.type == ContentSettingsType::AUTO_PICTURE_IN_PICTURE) {
        // Allow is Chromium's default, as this device's own On is.
        SetAutoPipOn(map, AllowOrBlock(value) == CONTENT_SETTING_ALLOW);
      } else {
        map.SetDefaultContentSetting(setting.type, AllowOrBlock(value));
      }
      return true;
    }
  }
  if (const auto site = SiteKey(key)) {
    map.SetContentSettingCustomScope(site->second, ContentSettingsPattern::Wildcard(),
                                     site->first.type, AllowOrBlock(value));
    return true;
  }
  return false;
}

void RemoveSyncedSite(HostContentSettingsMap& map, std::string_view key) {
  if (const auto site = SiteKey(key)) {
    map.SetContentSettingCustomScope(site->second, ContentSettingsPattern::Wildcard(),
                                     site->first.type, CONTENT_SETTING_DEFAULT);
  }
}

}  // namespace lb

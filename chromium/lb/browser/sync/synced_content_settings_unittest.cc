// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/synced_content_settings.h"

#include <string>
#include <vector>

#include "base/memory/scoped_refptr.h"
#include "base/test/task_environment.h"
#include "base/values.h"
#include "components/content_settings/core/browser/content_settings_registry.h"
#include "components/content_settings/core/browser/host_content_settings_map.h"
#include "components/content_settings/core/common/content_settings.h"
#include "components/content_settings/core/common/content_settings_pattern.h"
#include "components/sync_preferences/testing_pref_service_syncable.h"
#include "testing/gmock/include/gmock/gmock.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "url/gurl.h"

namespace lb {
namespace {

constexpr ContentSettingsType kAds = ContentSettingsType::ADS;
constexpr ContentSettingsType kAutoPip = ContentSettingsType::AUTO_PICTURE_IN_PICTURE;

class SyncedContentSettingsTest : public testing::Test {
 protected:
  SyncedContentSettingsTest() {
    content_settings::ContentSettingsRegistry::GetInstance()->ResetForTest();
    HostContentSettingsMap::RegisterProfilePrefs(prefs_.registry());
    map_ = base::MakeRefCounted<HostContentSettingsMap>(
        &prefs_, /*is_off_the_record=*/false, /*store_last_modified=*/false,
        /*restore_session=*/false, /*should_record_metrics=*/false);
  }
  ~SyncedContentSettingsTest() override { map_->ShutdownOnUIThread(); }

  base::DictValue Exported() {
    base::DictValue settings;
    AddSyncedContentSettings(*map_, settings);
    return settings;
  }
  ContentSetting Site(const char* url, ContentSettingsType type) {
    return map_->GetContentSetting(GURL(url), GURL(url), type);
  }
  void SetSite(const char* pattern, ContentSettingsType type, ContentSetting value) {
    map_->SetContentSettingCustomScope(ContentSettingsPattern::FromString(pattern),
                                       ContentSettingsPattern::Wildcard(), type, value);
  }

  base::test::TaskEnvironment task_environment_;
  sync_preferences::TestingPrefServiceSyncable prefs_;
  scoped_refptr<HostContentSettingsMap> map_;
};

// Auto-PiP goes up as allowed while on, which is Chromium's Ask, and as blocked once off.
TEST_F(SyncedContentSettingsTest, AutoPipGoesUpAsAllowUnlessBlocked) {
  EXPECT_EQ(*Exported().FindString("auto_pip"), "allow");
  map_->SetDefaultContentSetting(kAutoPip, CONTENT_SETTING_BLOCK);
  EXPECT_EQ(*Exported().FindString("auto_pip"), "block");
}

// Another device's On comes down as Chromium's own default, as this device's On is, and Off as
// Block.
TEST_F(SyncedContentSettingsTest, AutoPipComesDownAsTheDefaultOrBlock) {
  const ContentSetting chromium_default = map_->GetDefaultContentSetting(kAutoPip);
  EXPECT_TRUE(SetSyncedContentSetting(*map_, "auto_pip", base::Value("block")));
  EXPECT_EQ(map_->GetDefaultContentSetting(kAutoPip), CONTENT_SETTING_BLOCK);
  EXPECT_TRUE(SetSyncedContentSetting(*map_, "auto_pip", base::Value("allow")));
  EXPECT_EQ(map_->GetDefaultContentSetting(kAutoPip), chromium_default);
}

// Ads' default goes up and comes down as it is.
TEST_F(SyncedContentSettingsTest, AdsDefaultGoesBothWays) {
  EXPECT_TRUE(SetSyncedContentSetting(*map_, "ads", base::Value("allow")));
  EXPECT_EQ(map_->GetDefaultContentSetting(kAds), CONTENT_SETTING_ALLOW);
  EXPECT_EQ(*Exported().FindString("ads"), "allow");
  EXPECT_TRUE(SetSyncedContentSetting(*map_, "ads", base::Value("block")));
  EXPECT_EQ(*Exported().FindString("ads"), "block");
}

// A site the user allowed or blocked goes up under its own setting's prefix, and comes down to
// that setting only.
TEST_F(SyncedContentSettingsTest, ASitesChoiceKeepsToItsSetting) {
  SetSite("[*.]video.example", kAutoPip, CONTENT_SETTING_BLOCK);
  SetSite("[*.]news.example", kAds, CONTENT_SETTING_ALLOW);
  const base::DictValue up = Exported();
  EXPECT_EQ(*up.FindString("auto_pip_site:[*.]video.example"), "block");
  EXPECT_EQ(*up.FindString("ads_site:[*.]news.example"), "allow");
  EXPECT_FALSE(up.Find("ads_site:[*.]video.example"));

  EXPECT_TRUE(SetSyncedContentSetting(*map_, "auto_pip_site:[*.]other.example",
                                      base::Value("block")));
  EXPECT_EQ(Site("https://www.other.example", kAutoPip), CONTENT_SETTING_BLOCK);
  EXPECT_FALSE(Exported().Find("ads_site:[*.]other.example"));
}

// A removed site's record puts the site back to the default.
TEST_F(SyncedContentSettingsTest, RemovingASitesRecordForgetsItsChoice) {
  SetSite("[*.]video.example", kAutoPip, CONTENT_SETTING_BLOCK);
  RemoveSyncedSite(*map_, "auto_pip_site:[*.]video.example");
  EXPECT_FALSE(Exported().Find("auto_pip_site:[*.]video.example"));
  EXPECT_NE(Site("https://video.example", kAutoPip), CONTENT_SETTING_BLOCK);
}

// Keys that aren't a content setting's, or name no single site, set nothing.
TEST_F(SyncedContentSettingsTest, OtherKeysSetNothing) {
  EXPECT_FALSE(SetSyncedContentSetting(*map_, "search_engine", base::Value("allow")));
  EXPECT_FALSE(SetSyncedContentSetting(*map_, "auto_pip_site:*", base::Value("block")));
  EXPECT_FALSE(SetSyncedContentSetting(*map_, "auto_pip_site:[*.", base::Value("block")));
  EXPECT_NE(map_->GetDefaultContentSetting(kAutoPip), CONTENT_SETTING_BLOCK);
}

// A default still as the browser ships it is one nobody chose: a device that joins takes the
// group's. A site's choice says nothing about it.
TEST_F(SyncedContentSettingsTest, ADefaultIsUnchosenUntilItIsChanged) {
  const std::vector<std::string> all = {"ads", "auto_pip"};
  EXPECT_THAT(UnchosenContentSettings(*map_), testing::UnorderedElementsAreArray(all));
  SetSite("https://a.example", kAds, CONTENT_SETTING_ALLOW);
  EXPECT_THAT(UnchosenContentSettings(*map_), testing::UnorderedElementsAreArray(all));
  map_->SetDefaultContentSetting(kAutoPip, CONTENT_SETTING_BLOCK);
  EXPECT_THAT(UnchosenContentSettings(*map_), testing::ElementsAre("ads"));
  const bool blocked = map_->GetDefaultContentSetting(kAds) == CONTENT_SETTING_BLOCK;
  map_->SetDefaultContentSetting(kAds, blocked ? CONTENT_SETTING_ALLOW : CONTENT_SETTING_BLOCK);
  EXPECT_TRUE(UnchosenContentSettings(*map_).empty());
}

// A profile with no site choices sends only the two defaults.
TEST_F(SyncedContentSettingsTest, AFreshProfileSendsOnlyTheDefaults) {
  const base::DictValue up = Exported();
  for (const auto [key, value] : up) {
    EXPECT_TRUE(key == "ads" || key == "auto_pip") << key;
  }
}

}  // namespace
}  // namespace lb

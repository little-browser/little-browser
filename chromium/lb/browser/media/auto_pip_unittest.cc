// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/media/auto_pip.h"

#include "base/memory/scoped_refptr.h"
#include "base/test/task_environment.h"
#include "components/content_settings/core/browser/content_settings_registry.h"
#include "components/content_settings/core/browser/host_content_settings_map.h"
#include "components/content_settings/core/common/content_settings.h"
#include "components/content_settings/core/common/content_settings_types.h"
#include "components/prefs/testing_pref_service.h"
#include "components/sync_preferences/testing_pref_service_syncable.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/sync/sync_profiles.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

class AutoPipQuestionTest : public testing::Test {
 protected:
  AutoPipQuestionTest() {
    RegisterProfilePrefs(profile_.registry());
    RegisterLocalStatePrefs(local_state_.registry());
  }

  bool ShouldAsk(bool off_the_record = false) {
    return ShouldAskAutoPip(profile_, local_state_, "Default", off_the_record);
  }

  sync_preferences::TestingPrefServiceSyncable profile_;
  TestingPrefServiceSimple local_state_;
};

// A new profile is asked once, and never again whatever the answer.
TEST_F(AutoPipQuestionTest, AskedOncePerProfile) {
  EXPECT_TRUE(ShouldAsk());
  MarkAutoPipAsked(profile_);
  EXPECT_FALSE(ShouldAsk());
}

// A profile set up before the release that brought auto-PiP has answered the other questions
// (and isn't on its first run), but not this one: it is asked on its first window after the
// update.
TEST_F(AutoPipQuestionTest, AskedAfterTheUpdateInAProfileSetUpBefore) {
  profile_.SetBoolean(kSearchChoiceShownPref, true);
  profile_.SetBoolean(kPasswordManagerChoiceShownPref, true);
  local_state_.SetBoolean(kAutoArchiveAskedPref, true);
  EXPECT_TRUE(ShouldAsk());
}

// A private window keeps nothing, so it asks nothing, and leaves the question for a normal one.
TEST_F(AutoPipQuestionTest, NotAskedInAPrivateWindow) {
  EXPECT_FALSE(ShouldAsk(/*off_the_record=*/true));
  EXPECT_TRUE(ShouldAsk());
}

// A profile sync made from another device's gets its setting from there while Settings sync.
TEST_F(AutoPipQuestionTest, NotAskedWhenSyncBringsTheSetting) {
  MarkProfileMadeBySync(local_state_, "Default");
  EXPECT_FALSE(ShouldAsk());
  EXPECT_TRUE(ShouldAskAutoPip(profile_, local_state_, "Profile 1", /*off_the_record=*/false));
}

class AutoPipSettingTest : public testing::Test {
 protected:
  AutoPipSettingTest() {
    content_settings::ContentSettingsRegistry::GetInstance()->ResetForTest();
    HostContentSettingsMap::RegisterProfilePrefs(prefs_.registry());
    map_ = base::MakeRefCounted<HostContentSettingsMap>(
        &prefs_, /*is_off_the_record=*/false, /*store_last_modified=*/false,
        /*restore_session=*/false, /*should_record_metrics=*/false);
  }
  ~AutoPipSettingTest() override { map_->ShutdownOnUIThread(); }

  ContentSetting Default() {
    return map_->GetDefaultContentSetting(ContentSettingsType::AUTO_PICTURE_IN_PICTURE);
  }

  base::test::TaskEnvironment task_environment_;
  sync_preferences::TestingPrefServiceSyncable prefs_;
  scoped_refptr<HostContentSettingsMap> map_;
};

// On is Chromium's own default (Ask, which its Settings page calls allowed), so that page shows the
// setting as it is; off is Block.
TEST_F(AutoPipSettingTest, OnByDefaultAndOffIsBlock) {
  EXPECT_TRUE(AutoPipOn(*map_));
  EXPECT_NE(Default(), CONTENT_SETTING_BLOCK);
  const ContentSetting chromium_default = Default();
  SetAutoPipOn(*map_, false);
  EXPECT_FALSE(AutoPipOn(*map_));
  EXPECT_EQ(Default(), CONTENT_SETTING_BLOCK);
  SetAutoPipOn(*map_, true);
  EXPECT_TRUE(AutoPipOn(*map_));
  EXPECT_EQ(Default(), chromium_default);
}

// Allow, set from Settings or another device, counts as on and stays as it is.
TEST_F(AutoPipSettingTest, AllowIsOnAndKept) {
  map_->SetDefaultContentSetting(ContentSettingsType::AUTO_PICTURE_IN_PICTURE,
                                 CONTENT_SETTING_ALLOW);
  EXPECT_TRUE(AutoPipOn(*map_));
  SetAutoPipOn(*map_, true);
  EXPECT_EQ(Default(), CONTENT_SETTING_ALLOW);
}

}  // namespace
}  // namespace lb

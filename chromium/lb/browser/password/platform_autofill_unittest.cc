// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/password/platform_autofill.h"

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

TEST(PlatformAutofillTest, StartsOnceAvailable) {
  // First run's question set the setting, then Android's autofill picker the service.
  EXPECT_TRUE(UsesPlatformAutofill(
      {.available = true, .setting_on = true, .in_use = false}));
  // The service picked with the setting before is back, though the start turned the setting off.
  EXPECT_TRUE(UsesPlatformAutofill(
      {.available = true, .setting_on = false, .in_use = false}));
}

TEST(PlatformAutofillTest, WaitsForAServiceItCanUse) {
  // The setting is on, but Android's picker hasn't been answered yet.
  EXPECT_FALSE(UsesPlatformAutofill(
      {.available = false, .setting_on = true, .in_use = false}));
  EXPECT_FALSE(UsesPlatformAutofill(
      {.available = false, .setting_on = false, .in_use = false}));
}

TEST(PlatformAutofillTest, KeepsGoingWhileTheSettingIsOn) {
  EXPECT_TRUE(UsesPlatformAutofill(
      {.available = true, .setting_on = true, .in_use = true}));
  // The service can't be used for a moment, or became Google's: no reload until the next start.
  EXPECT_TRUE(UsesPlatformAutofill(
      {.available = false, .setting_on = true, .in_use = true}));
}

TEST(PlatformAutofillTest, StopsWhenTheSettingIsTurnedOff) {
  EXPECT_FALSE(UsesPlatformAutofill(
      {.available = false, .setting_on = false, .in_use = true}));
}

}  // namespace
}  // namespace lb

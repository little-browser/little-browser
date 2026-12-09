// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/device_platform.h"

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

TEST(DevicePlatformTest, NamesEachPlatformAsPeopleWriteIt) {
  EXPECT_EQ(PlatformDisplayName("macos"), "macOS");
  EXPECT_EQ(PlatformDisplayName("android"), "Android");
  EXPECT_EQ(PlatformDisplayName("windows"), "Windows");
  EXPECT_EQ(PlatformDisplayName("linux"), "Linux");
}

TEST(DevicePlatformTest, AnotherPlatformStaysAsItIs) {
  EXPECT_EQ(PlatformDisplayName("ios"), "ios");
  EXPECT_EQ(PlatformDisplayName(""), "");
}

TEST(DevicePlatformTest, StatusLineStartsWithThePlatform) {
  EXPECT_EQ(DeviceStatusLine("macos", u"Last synced 5 May"), u"macOS · Last synced 5 May");
  EXPECT_EQ(DeviceStatusLine("android", u"Not synced yet"), u"Android · Not synced yet");
}

TEST(DevicePlatformTest, StatusLineWithoutAPlatformIsJustWhenItSynced) {
  EXPECT_EQ(DeviceStatusLine("", u"Not synced yet"), u"Not synced yet");
}

}  // namespace
}  // namespace lb

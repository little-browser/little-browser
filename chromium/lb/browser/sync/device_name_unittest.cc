// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/device_name.h"

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

TEST(DeviceNameTest, TheNameTheUserGaveTheComputerComesFirst) {
  EXPECT_EQ("Sam's MacBook Pro",
            PickDeviceName("Sam's MacBook Pro", "Sams-MacBook-Pro.local", "macos"));
  EXPECT_EQ("Studio", PickDeviceName("  Studio \n", "studio.local", "macos"));
}

TEST(DeviceNameTest, WithoutOneTheHostNameUpToItsFirstDot) {
  EXPECT_EQ("Sams-MacBook-Pro", PickDeviceName("", "Sams-MacBook-Pro.local", "macos"));
  EXPECT_EQ("Sams-MacBook-Pro", PickDeviceName("   ", "Sams-MacBook-Pro.local", "macos"));
  EXPECT_EQ("desk", PickDeviceName("", "desk", "linux"));
}

TEST(DeviceNameTest, WithNeitherThePlatform) {
  EXPECT_EQ("macos", PickDeviceName("", "", "macos"));
  EXPECT_EQ("macos", PickDeviceName("", ".local", "macos"));
  EXPECT_EQ("linux", PickDeviceName(" ", " ", "linux"));
}

}  // namespace
}  // namespace lb

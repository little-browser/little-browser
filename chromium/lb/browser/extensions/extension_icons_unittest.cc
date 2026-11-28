// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/extensions/extension_icons.h"

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

TEST(ExtensionIconsTest, PinsEveryUnpinnedIconInOrder) {
  EXPECT_EQ(ExtensionIconsToPin({"a", "b", "c", "d"}, {"b", "d"}, /*done=*/false),
            (std::vector<std::string>{"a", "c"}));
}

TEST(ExtensionIconsTest, NothingWhenAllArePinnedOrThereAreNone) {
  EXPECT_TRUE(ExtensionIconsToPin({"a", "b"}, {"a", "b"}, false).empty());
  EXPECT_TRUE(ExtensionIconsToPin({}, {}, false).empty());
}

TEST(ExtensionIconsTest, OnlyOnceSoTheUsersUnpinStays) {
  EXPECT_TRUE(ExtensionIconsToPin({"a", "b"}, {}, /*done=*/true).empty());
}

}  // namespace
}  // namespace lb

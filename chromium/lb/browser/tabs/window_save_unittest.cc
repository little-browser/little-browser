// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/window_save.h"

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

TEST(WindowSaveTest, AWindowSavesItsTabs) {
  EXPECT_TRUE(SavesItsSpace({.loaded = true}));
}

TEST(WindowSaveTest, NotBeforeItsSpacesTabsAreIn) {
  // Sync asks every window to save before it reads the saved tabs: a window just opened has only
  // its blank tab.
  EXPECT_FALSE(SavesItsSpace({.loaded = false}));
  // Closed that early, it leaves the space as it was saved.
  EXPECT_FALSE(SavesItsSpace({.loaded = false, .closing_all = true, .closing = true}));
}

TEST(WindowSaveTest, AClosingWindowSavesOnceAsItStarts) {
  EXPECT_TRUE(SavesItsSpace({.loaded = true, .closing_all = true, .closing = true}));
  // Its strip then empties tab by tab.
  EXPECT_FALSE(SavesItsSpace({.loaded = true, .closing_all = true}));
}

TEST(WindowSaveTest, NothingToSave) {
  EXPECT_FALSE(SavesItsSpace({.loaded = true, .empty = true}));
  EXPECT_FALSE(SavesItsSpace({.is_private = true, .loaded = true}));
}

}  // namespace
}  // namespace lb

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/split_focus.h"

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

// The other half of the window's shown split view, focused.
constexpr SplitFocus kOtherHalf = {
    .in_window = true, .split = true, .active = false, .active_in_same_split = true};

TEST(SplitFocusTest, TheOtherHalfOfTheShownSplitViewBecomesActive) {
  EXPECT_TRUE(ActivatesOnSplitFocus(kOtherHalf));
}

TEST(SplitFocusTest, ThePageOfAnotherWindowsTabChangesNothing) {
  // The page moved to a window sharing the space; its tab there is in that window's split view.
  SplitFocus moved = kOtherHalf;
  moved.in_window = false;
  EXPECT_FALSE(ActivatesOnSplitFocus(moved));
  moved.active_in_same_split = false;
  EXPECT_FALSE(ActivatesOnSplitFocus(moved));
}

TEST(SplitFocusTest, TheActiveTabStaysActive) {
  SplitFocus active = kOtherHalf;
  active.active = true;
  EXPECT_FALSE(ActivatesOnSplitFocus(active));
}

TEST(SplitFocusTest, ATabOutsideASplitViewChangesNothing) {
  EXPECT_FALSE(ActivatesOnSplitFocus({.in_window = true}));
  EXPECT_FALSE(ActivatesOnSplitFocus({}));
}

TEST(SplitFocusTest, ASplitViewThatIsNotShownChangesNothing) {
  // The window shows another tab: the focused page's split view isn't on screen there.
  SplitFocus elsewhere = kOtherHalf;
  elsewhere.active_in_same_split = false;
  EXPECT_FALSE(ActivatesOnSplitFocus(elsewhere));
}

}  // namespace
}  // namespace lb

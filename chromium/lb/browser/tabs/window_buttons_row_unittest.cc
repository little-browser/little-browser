// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/window_buttons_row.h"

#include "testing/gtest/include/gtest/gtest.h"
#include "ui/base/class_property.h"

namespace lb {
namespace {

TEST(WindowButtonsRowTest, ButtonsEndWithTheSidebarsToolbar) {
  EXPECT_EQ(TitleRowButtonsEnd(true, 304, 1200), 304);
}

TEST(WindowButtonsRowTest, OtherwiseInTheWindowsCorner) {
  EXPECT_EQ(TitleRowButtonsEnd(false, 304, 1200), 0);  // tabs on top, a little window
  EXPECT_EQ(TitleRowButtonsEnd(true, 0, 1200), 0);     // not laid out yet
  EXPECT_EQ(TitleRowButtonsEnd(true, -8, 1200), 0);
  EXPECT_EQ(TitleRowButtonsEnd(true, 1200, 1200), 0);  // the corner anyway
  EXPECT_EQ(TitleRowButtonsEnd(true, 1300, 1200), 0);
}

class Holder : public ui::PropertyHandler {};

TEST(WindowButtonsRowTest, TheTrailingCornerIsFreeWhileItsButtonsAreInTheTitleRow) {
  Holder frame;
  // Chromium's own layout: both exclusions stay.
  WindowButtonExclusions clear = WindowButtonExclusionsToClear(frame, true, true);
  EXPECT_FALSE(clear.leading);
  EXPECT_FALSE(clear.trailing);
  frame.SetProperty(kTitleRowButtonsEndKey, 304);
  clear = WindowButtonExclusionsToClear(frame, /*leading_buttons=*/false,
                                        /*trailing_buttons=*/true);
  EXPECT_FALSE(clear.leading);
  EXPECT_TRUE(clear.trailing);
  // Buttons on both sides (close:minimize,maximize): only the trailing ones moved.
  clear = WindowButtonExclusionsToClear(frame, true, true);
  EXPECT_FALSE(clear.leading);
  EXPECT_TRUE(clear.trailing);
  // Leading buttons only: no trailing exclusion to clear.
  clear = WindowButtonExclusionsToClear(frame, true, false);
  EXPECT_FALSE(clear.leading);
  EXPECT_FALSE(clear.trailing);
}

TEST(WindowButtonsRowTest, BothCornersAreFreeWhileTheButtonsAreHidden) {
  Holder frame;
  frame.SetProperty(kWindowButtonsHiddenKey, true);
  WindowButtonExclusions clear = WindowButtonExclusionsToClear(frame, true, true);
  EXPECT_TRUE(clear.leading);
  EXPECT_TRUE(clear.trailing);
  clear = WindowButtonExclusionsToClear(frame, true, false);
  EXPECT_TRUE(clear.leading);
  EXPECT_FALSE(clear.trailing);
}

TEST(WindowButtonsRowTest, TheToolbarLeavesRoomForTrailingButtonsInItsRow) {
  EXPECT_EQ(TitleRowTrailingInset(true, false, 90), 94);
  EXPECT_EQ(TitleRowTrailingInset(false, false, 90), 0);  // tabs on top: the window's corner
  EXPECT_EQ(TitleRowTrailingInset(true, true, 90), 0);    // hidden with the sidebar
  EXPECT_EQ(TitleRowTrailingInset(true, false, 0), 0);    // none on the trailing side
}

TEST(WindowButtonsRowTest, ThePropertiesDefaultToChromiumsOwnLayout) {
  Holder frame;
  EXPECT_EQ(frame.GetProperty(kTitleRowButtonsEndKey), 0);
  EXPECT_FALSE(frame.GetProperty(kWindowButtonsHiddenKey));
  frame.SetProperty(kTitleRowButtonsEndKey, 304);
  frame.SetProperty(kWindowButtonsHiddenKey, true);
  EXPECT_EQ(frame.GetProperty(kTitleRowButtonsEndKey), 304);
  EXPECT_TRUE(frame.GetProperty(kWindowButtonsHiddenKey));
}

}  // namespace
}  // namespace lb

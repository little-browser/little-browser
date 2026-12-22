// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/command_bar/command_bar_bounds.h"

#include "testing/gtest/include/gtest/gtest.h"
#include "ui/gfx/geometry/rect.h"

namespace lb {
namespace {

const gfx::Rect kScreen(0, 25, 1440, 875);
constexpr int kHeight = 60;
constexpr int kFullHeight = 420;

gfx::Rect BoundsOver(const gfx::Rect& window) {
  return CommandBarBounds(window, kScreen, kHeight, kFullHeight);
}

TEST(CommandBarBoundsTest, CentredOverItsWindowALittleDownFromTheTop) {
  EXPECT_EQ(BoundsOver(gfx::Rect(100, 50, 1200, 800)), gfx::Rect(380, 162, 640, kHeight));
}

TEST(CommandBarBoundsTest, NarrowerInANarrowWindow) {
  EXPECT_EQ(BoundsOver(gfx::Rect(100, 50, 500, 500)), gfx::Rect(140, 120, 420, kHeight));
  EXPECT_EQ(CommandBarWidth(720, 1440), 640);
  EXPECT_EQ(CommandBarWidth(719, 1440), 639);
}

TEST(CommandBarBoundsTest, WideEnoughToTypeInOverASmallPopup) {
  EXPECT_EQ(BoundsOver(gfx::Rect(500, 100, 200, 200)), gfx::Rect(440, 128, 320, kHeight));
}

TEST(CommandBarBoundsTest, StaysOnTheScreenOverAPopupAtItsEdge) {
  EXPECT_EQ(BoundsOver(gfx::Rect(0, 100, 200, 200)).x(), kScreen.x());
  EXPECT_EQ(BoundsOver(gfx::Rect(1240, 100, 200, 200)).right(), kScreen.right());
  // Partly off the screen itself.
  EXPECT_EQ(BoundsOver(gfx::Rect(-300, 100, 500, 500)).x(), kScreen.x());
}

TEST(CommandBarBoundsTest, LeavesRoomForItsResultsAboveTheScreensBottom) {
  const gfx::Rect low(500, 700, 400, 200);
  EXPECT_EQ(BoundsOver(low).y(), kScreen.bottom() - kFullHeight);
  // It doesn't move as they come and go.
  EXPECT_EQ(CommandBarBounds(low, kScreen, kFullHeight, kFullHeight).origin(),
            BoundsOver(low).origin());
  // Something taller than its results (the question which search engine to use) fits too.
  EXPECT_EQ(CommandBarBounds(low, kScreen, 500, kFullHeight).bottom(), kScreen.bottom());
}

TEST(CommandBarBoundsTest, ItsFieldShowsOnAScreenTooSmallForAllOfIt) {
  const gfx::Rect screen(0, 0, 300, 200);
  EXPECT_EQ(CommandBarBounds(gfx::Rect(50, 100, 200, 100), screen, kHeight, kFullHeight),
            gfx::Rect(0, 0, 300, kHeight));
}

TEST(CommandBarBoundsTest, OnAScreenLeftOfTheFirst) {
  const gfx::Rect screen(-1440, 0, 1440, 900);
  EXPECT_EQ(CommandBarBounds(gfx::Rect(-1440, 100, 200, 200), screen, kHeight, kFullHeight).x(),
            -1440);
}

}  // namespace
}  // namespace lb

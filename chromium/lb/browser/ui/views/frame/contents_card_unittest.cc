// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/frame/contents_card.h"

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

TEST(ContentsCardTest, UnderAToolbarTheCardIsInsetRightAndBelow) {
  EXPECT_EQ(ContentsCardBounds(gfx::Rect(240, 40, 800, 600)), gfx::Rect(240, 40, 792, 592));
  EXPECT_EQ(ContentsCardRadii(), gfx::RoundedCornersF(0, 0, 10, 10));
}

TEST(ContentsCardTest, WithTheToolbarInTheSidebarTheCardIsInsetAboveTooAndFullyRounded) {
  EXPECT_EQ(ContentsCardBounds(gfx::Rect(240, 0, 800, 600), /*toolbar_above=*/false),
            gfx::Rect(240, 8, 792, 584));
  EXPECT_EQ(ContentsCardRadii(/*toolbar_above=*/false), gfx::RoundedCornersF(10, 10, 10, 10));
}

TEST(ContentsCardTest, TheMarginAboveTheCardDragsTheWindow) {
  const gfx::Rect card(240, 8, 792, 584);  // a 1040 × 600 window, the sidebar 240 wide
  // Above the page, from its left edge to the window's right edge.
  EXPECT_TRUE(IsAboveContentsCard(card, gfx::Point(240, 0)));
  EXPECT_TRUE(IsAboveContentsCard(card, gfx::Point(600, 7)));
  EXPECT_TRUE(IsAboveContentsCard(card, gfx::Point(1039, 3)));
  // The page itself, the sidebar beside it, and past the window's right edge aren't.
  EXPECT_FALSE(IsAboveContentsCard(card, gfx::Point(600, 8)));
  EXPECT_FALSE(IsAboveContentsCard(card, gfx::Point(239, 3)));
  EXPECT_FALSE(IsAboveContentsCard(card, gfx::Point(1040, 3)));
  // The margin right of the page, below its top, is beside the page, not above it.
  EXPECT_FALSE(IsAboveContentsCard(card, gfx::Point(1035, 100)));
  // A card with nothing above it (a toolbar on it, or fullscreen) leaves no margin to drag.
  EXPECT_FALSE(IsAboveContentsCard(gfx::Rect(240, 0, 800, 600), gfx::Point(600, 0)));
}

// An infobar or the bookmarks bar between the window's top and the page takes its own presses;
// the margin around it still drags the window.
TEST(ContentsCardTest, BarsAboveTheCardKeepTheirPresses) {
  const gfx::Rect card(240, 48, 792, 600);
  const gfx::Rect infobar(240, 8, 800, 40);
  const gfx::Rect bars[] = {infobar};
  EXPECT_FALSE(IsAboveContentsCard(card, gfx::Point(600, 20), bars));
  EXPECT_FALSE(IsAboveContentsCard(card, gfx::Point(240, 8), bars));
  EXPECT_TRUE(IsAboveContentsCard(card, gfx::Point(600, 3), bars));
  EXPECT_TRUE(IsAboveContentsCard(card, gfx::Point(600, 20)));
}

}  // namespace
}  // namespace lb

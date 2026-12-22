// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/find_bar_place.h"

#include "testing/gtest/include/gtest/gtest.h"
#include "ui/gfx/geometry/rect.h"

namespace lb {
namespace {

constexpr int kBar = 420;

TEST(FindBarPlaceTest, StaysWithinAPageItFitsIn) {
  const gfx::Rect page(312, 8, 700, 800);
  EXPECT_EQ(FindBarBox(page, kBar, 1020, /*right_to_left=*/false), page);
  EXPECT_EQ(FindBarBox(page, kBar, 1020, /*right_to_left=*/true), page);
  const gfx::Rect just_fits(312, 8, kBar, 800);
  EXPECT_EQ(FindBarBox(just_fits, kBar, 740, /*right_to_left=*/false), just_fits);
}

TEST(FindBarPlaceTest, KeepsItsWidthOverANarrowPage) {
  // From the page's right edge, over the sidebar.
  EXPECT_EQ(FindBarBox(gfx::Rect(600, 8, 204, 800), kBar, 812, /*right_to_left=*/false),
            gfx::Rect(804 - kBar, 8, kBar, 800));
  // Right to left the sidebar is on the right.
  EXPECT_EQ(FindBarBox(gfx::Rect(8, 8, 204, 800), kBar, 812, /*right_to_left=*/true),
            gfx::Rect(8, 8, kBar, 800));
}

TEST(FindBarPlaceTest, StaysInTheWindow) {
  // A page at the window's other edge, beside a side panel.
  EXPECT_EQ(FindBarBox(gfx::Rect(0, 8, 204, 800), kBar, 812, /*right_to_left=*/false),
            gfx::Rect(0, 8, kBar, 800));
  EXPECT_EQ(FindBarBox(gfx::Rect(600, 8, 212, 800), kBar, 812, /*right_to_left=*/true),
            gfx::Rect(812 - kBar, 8, kBar, 800));
  // A window narrower than the bar: all of it.
  EXPECT_EQ(FindBarBox(gfx::Rect(20, 8, 260, 800), kBar, 300, /*right_to_left=*/false),
            gfx::Rect(0, 8, 300, 800));
}

}  // namespace
}  // namespace lb

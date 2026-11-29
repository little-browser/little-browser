// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/tab_drop_split.h"

#include "base/functional/bind.h"
#include "base/test/task_environment.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

constexpr int kRow = 40;

TabDropSplitCandidate Over(int y_in_row) {
  return {.splittable = true, .y_in_row = y_in_row, .row_height = kRow};
}

TEST(TabDropSplitTest, MiddleOfATabOffersASplit) {
  EXPECT_TRUE(OffersTabDropSplit(Over(kRow / 2)));
  // The middle runs from a fifth down to a fifth up, both included.
  EXPECT_TRUE(OffersTabDropSplit(Over(8)));
  EXPECT_TRUE(OffersTabDropSplit(Over(32)));
}

TEST(TabDropSplitTest, TopAndBottomOfATabReorder) {
  EXPECT_FALSE(OffersTabDropSplit(Over(0)));
  EXPECT_FALSE(OffersTabDropSplit(Over(7)));
  EXPECT_FALSE(OffersTabDropSplit(Over(33)));
  EXPECT_FALSE(OffersTabDropSplit(Over(kRow)));
}

TEST(TabDropSplitTest, OnlySplittableTabsOfferASplit) {
  TabDropSplitCandidate not_splittable = Over(kRow / 2);
  not_splittable.splittable = false;  // several tabs, a pinned tab, a split, a group's header
  EXPECT_FALSE(OffersTabDropSplit(not_splittable));
}

// A horizontal tab strip (tab strip unification) has its tabs side by side: every tab's row spans
// the same height, so it only reorders, as Chromium does.
TEST(TabDropSplitTest, HorizontalStripOnlyReorders) {
  TabDropSplitCandidate horizontal = Over(kRow / 2);
  horizontal.vertical = false;
  EXPECT_EQ(TabDropZoneFor(horizontal), TabDropZone::kReorder);
  horizontal.row_above = true;
  horizontal.y_in_row = kRow - 1;
  EXPECT_EQ(TabDropZoneFor(horizontal), TabDropZone::kReorder);
}

TabDropSplitCandidate From(bool above, int y_in_row) {
  TabDropSplitCandidate candidate = Over(y_in_row);
  candidate.row_above = above;
  return candidate;
}

TEST(TabDropSplitTest, FromBelowTheBottomEdgeWaitsAndTheTopEdgeReorders) {
  // The row is above the dragged tab's place: it comes up into the row's bottom first.
  EXPECT_EQ(TabDropZoneFor(From(/*above=*/true, 39)), TabDropZone::kWait);
  EXPECT_EQ(TabDropZoneFor(From(true, 33)), TabDropZone::kWait);
  EXPECT_EQ(TabDropZoneFor(From(true, 20)), TabDropZone::kSplit);
  EXPECT_EQ(TabDropZoneFor(From(true, 7)), TabDropZone::kReorder);
  EXPECT_EQ(TabDropZoneFor(From(true, 0)), TabDropZone::kReorder);
}

TEST(TabDropSplitTest, FromAboveTheTopEdgeWaitsAndTheBottomEdgeReorders) {
  EXPECT_EQ(TabDropZoneFor(From(/*above=*/false, 0)), TabDropZone::kWait);
  EXPECT_EQ(TabDropZoneFor(From(false, 7)), TabDropZone::kWait);
  EXPECT_EQ(TabDropZoneFor(From(false, 20)), TabDropZone::kSplit);
  EXPECT_EQ(TabDropZoneFor(From(false, 33)), TabDropZone::kReorder);
  EXPECT_EQ(TabDropZoneFor(From(false, 39)), TabDropZone::kReorder);
}

TEST(TabDropSplitTest, HoldingKeepsMoreOfTheRow) {
  // Not yet held: 6 points from the top of a 40-point row is the edge.
  EXPECT_EQ(TabDropZoneFor(From(/*above=*/true, 6)), TabDropZone::kReorder);
  EXPECT_EQ(TabDropZoneFor(From(true, 34)), TabDropZone::kWait);
  // Held over this row: it stays a split until within a tenth of its edges.
  TabDropSplitCandidate held = From(true, 6);
  held.holding_row = true;
  EXPECT_EQ(TabDropZoneFor(held), TabDropZone::kSplit);
  held.y_in_row = 34;
  EXPECT_EQ(TabDropZoneFor(held), TabDropZone::kSplit);
  held.y_in_row = 3;
  EXPECT_EQ(TabDropZoneFor(held), TabDropZone::kReorder);
  held.y_in_row = 37;
  EXPECT_EQ(TabDropZoneFor(held), TabDropZone::kWait);
}

TEST(TabDropSplitTest, RowsItCantSplitWithReorderAsChromiumDoes) {
  TabDropSplitCandidate near_edge = From(true, 39);
  near_edge.splittable = false;
  EXPECT_EQ(TabDropZoneFor(near_edge), TabDropZone::kReorder);
  TabDropSplitCandidate middle = From(false, 20);
  middle.splittable = false;
  EXPECT_EQ(TabDropZoneFor(middle), TabDropZone::kReorder);
}

TEST(TabDropSplitTest, RowWithoutHeightOffersNothing) {
  EXPECT_FALSE(OffersTabDropSplit({.splittable = true}));
}

TEST(TabDropSplitTest, OnlyUnpinnedUnsplitTabsInOneWindowSplit) {
  EXPECT_TRUE(CanSplitByDrop({}));
  EXPECT_FALSE(CanSplitByDrop({.dragged_pinned = true}));
  EXPECT_FALSE(CanSplitByDrop({.dragged_split = true}));
  EXPECT_FALSE(CanSplitByDrop({.target_pinned = true}));
  EXPECT_FALSE(CanSplitByDrop({.target_split = true}));
  EXPECT_FALSE(CanSplitByDrop({.same_window = false}));
}

// In a row's near edge the dragged tab stays on the side it came from: after the row from below
// (so over a group's last tab it becomes the group's last), before it from above.
TEST(TabDropSplitTest, NearEdgeKeepsTheSideItCameFrom) {
  EXPECT_EQ(TabDropWaitPlacementFor(/*row_above=*/true), TabDropWaitPlacement::kAfterRow);
  EXPECT_EQ(TabDropWaitPlacementFor(/*row_above=*/false), TabDropWaitPlacement::kBeforeRow);
}

// Chromium's split orders its tabs by index; the tab dropped onto must end up on the left.
TEST(TabDropSplitTest, SplitIsReversedWhenTheDraggedTabComesFirst) {
  // Dragged up from below onto the tab above: already target left, dragged right.
  EXPECT_FALSE(TabDropSplitNeedsReverse(/*target_index=*/3, /*dragged_index=*/4));
  // Dragged down from above: the dragged tab has the lower index, so the split is reversed.
  EXPECT_TRUE(TabDropSplitNeedsReverse(/*target_index=*/4, /*dragged_index=*/3));
}

class TabDropSplitHoldTest : public testing::Test {
 protected:
  base::test::TaskEnvironment task_environment_{base::test::TaskEnvironment::TimeSource::MOCK_TIME};
  int ready_calls_ = 0;
  TabDropSplitHold hold_{base::BindRepeating([](int* calls) { ++*calls; }, &ready_calls_)};
};

TEST_F(TabDropSplitHoldTest, ReadyAfterTheHold) {
  hold_.Hold(/*target=*/1, /*dragged=*/2);
  EXPECT_TRUE(hold_.IsHolding(1));
  task_environment_.FastForwardBy(kTabDropSplitHold - base::Milliseconds(1));
  EXPECT_FALSE(hold_.ready());
  EXPECT_EQ(ready_calls_, 0);
  task_environment_.FastForwardBy(base::Milliseconds(1));
  EXPECT_TRUE(hold_.ready());
  EXPECT_EQ(ready_calls_, 1);
  EXPECT_EQ(hold_.target(), 1);
  EXPECT_EQ(hold_.dragged(), 2);
}

TEST_F(TabDropSplitHoldTest, StayingOverTheSameTabKeepsTheHold) {
  hold_.Hold(1, 2);
  task_environment_.FastForwardBy(kTabDropSplitHold / 2);
  hold_.Hold(1, 2);  // the pointer moved within the same tab's middle
  task_environment_.FastForwardBy(kTabDropSplitHold / 2);
  EXPECT_TRUE(hold_.ready());
}

TEST_F(TabDropSplitHoldTest, AnotherTabStartsTheHoldAgain) {
  hold_.Hold(1, 2);
  task_environment_.FastForwardBy(kTabDropSplitHold - base::Milliseconds(10));
  hold_.Hold(3, 2);
  EXPECT_FALSE(hold_.IsHolding(1));
  task_environment_.FastForwardBy(base::Milliseconds(10));
  EXPECT_FALSE(hold_.ready());
  task_environment_.FastForwardBy(kTabDropSplitHold);
  EXPECT_TRUE(hold_.ready());
  EXPECT_EQ(hold_.target(), 3);
}

// A drop (or Esc) before the hold lasts lets it go: it must not light the tab afterwards.
TEST_F(TabDropSplitHoldTest, ClearedHoldNeverBecomesReady) {
  hold_.Hold(1, 2);
  task_environment_.FastForwardBy(kTabDropSplitHold / 3);
  hold_.Clear();
  task_environment_.FastForwardBy(kTabDropSplitHold * 2);
  EXPECT_FALSE(hold_.ready());
  EXPECT_EQ(ready_calls_, 0);
  EXPECT_FALSE(hold_.target().has_value());
  EXPECT_FALSE(hold_.dragged().has_value());
}

TEST_F(TabDropSplitHoldTest, ClearingAReadyHoldForgetsTheTabs) {
  hold_.Hold(1, 2);
  task_environment_.FastForwardBy(kTabDropSplitHold);
  ASSERT_TRUE(hold_.ready());
  hold_.Clear();
  EXPECT_FALSE(hold_.ready());
  EXPECT_FALSE(hold_.IsHolding(1));
}

}  // namespace
}  // namespace lb

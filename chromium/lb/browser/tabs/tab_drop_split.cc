// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/tab_drop_split.h"

#include <utility>

#include "base/functional/bind.h"

namespace lb {

bool CanSplitByDrop(const TabDropSplitTabs& tabs) {
  return tabs.same_window && !tabs.dragged_pinned && !tabs.dragged_split && !tabs.target_pinned &&
         !tabs.target_split;
}

TabDropZone TabDropZoneFor(const TabDropSplitCandidate& candidate) {
  if (!candidate.vertical || !candidate.splittable || candidate.row_height <= 0) {
    return TabDropZone::kReorder;
  }
  const double edge =
      candidate.row_height * (candidate.holding_row ? kTabDropSplitHeldEdge : kTabDropSplitEdge);
  const bool in_top = candidate.y_in_row < edge;
  const bool in_bottom = candidate.y_in_row > candidate.row_height - edge;
  if (!in_top && !in_bottom) {
    return TabDropZone::kSplit;
  }
  // Coming from below, the near edge is the row's bottom; from above, its top.
  const bool near = candidate.row_above ? in_bottom : in_top;
  return near ? TabDropZone::kWait : TabDropZone::kReorder;
}

bool OffersTabDropSplit(const TabDropSplitCandidate& candidate) {
  return TabDropZoneFor(candidate) == TabDropZone::kSplit;
}

TabDropWaitPlacement TabDropWaitPlacementFor(bool row_above) {
  return row_above ? TabDropWaitPlacement::kAfterRow : TabDropWaitPlacement::kBeforeRow;
}

bool TabDropSplitNeedsReverse(int target_index, int dragged_index) {
  // The tab strip's order puts the lower index on the left.
  return dragged_index < target_index;
}

TabDropSplitHold::TabDropSplitHold(base::RepeatingClosure on_ready)
    : on_ready_(std::move(on_ready)) {}

TabDropSplitHold::~TabDropSplitHold() = default;

void TabDropSplitHold::Hold(int32_t target, int32_t dragged) {
  if (target_ == target && dragged_ == dragged) {
    return;
  }
  Clear();
  target_ = target;
  dragged_ = dragged;
  // The pointer may rest: the hold ends on time without another move.
  timer_.Start(FROM_HERE, kTabDropSplitHold,
               base::BindOnce(&TabDropSplitHold::Ready, base::Unretained(this)));
}

void TabDropSplitHold::Clear() {
  timer_.Stop();
  target_.reset();
  dragged_.reset();
  ready_ = false;
}

void TabDropSplitHold::Ready() {
  ready_ = true;
  on_ready_.Run();
}

}  // namespace lb

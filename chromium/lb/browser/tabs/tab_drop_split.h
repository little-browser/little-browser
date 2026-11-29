// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_TABS_TAB_DROP_SPLIT_H_
#define LB_BROWSER_TABS_TAB_DROP_SPLIT_H_

#include <cstdint>
#include <optional>

#include "base/functional/callback.h"
#include "base/time/time.h"
#include "base/timer/timer.h"

namespace lb {

// Drag a tab onto another tab in the sidebar to make a split view (docs/ux.md §6): held over the
// middle of a tab for kTabDropSplitHold, the dragged tab stops reordering, the tab under it lights
// up, and dropping it there pairs the two, the tab under it on the left and the dragged tab on the
// right, shown. Passing over a tab more quickly reorders it as usual. Until the dragged tab's
// middle has left its own place in the column, nothing moves past a tab it can split with
// (Chromium would reorder as soon as the dragged row's edge passes the next row's middle, before
// the drag can reach that row's middle).

// How long the dragged tab rests over another tab's middle before a drop there splits.
inline constexpr base::TimeDelta kTabDropSplitHold = base::Milliseconds(300);

// The share of a tab's height at its top and at its bottom outside its middle, where a drag can
// split. Over a tab it can split with, the dragged tab reorders past it only in the far one of
// those edges (Chromium would at the near one, and the tab would move away before its middle is
// reached); in the near one it stays on the side it came from. Once the drag holds over a tab's
// middle, the edges narrow to kTabDropSplitHeldEdge, so a few points' drift while pausing doesn't
// move a tab.
inline constexpr double kTabDropSplitEdge = 0.2;
inline constexpr double kTabDropSplitHeldEdge = 0.1;

// The two tabs a drop could pair.
struct TabDropSplitTabs {
  bool dragged_pinned = false;
  bool dragged_split = false;
  bool target_pinned = false;
  bool target_split = false;
  // In the same window's tab strip.
  bool same_window = true;
};

// Whether dropping the one dragged tab on the other makes a split view: both pinned (a pinned split
// view) or both not, neither already in a split view, in one window. Asked while dragging, and
// again when the drop splits them.
bool CanSplitByDrop(const TabDropSplitTabs& tabs);

// A drag over another row of the sidebar.
struct TabDropSplitCandidate {
  // The rows are a column (the sidebar): a horizontal tab strip only reorders, as Chromium does.
  bool vertical = true;
  // The drag is of one tab, and the row under it is another tab, the two splittable
  // (CanSplitByDrop).
  bool splittable = false;
  // Where the middle of the dragged tab is in that row, from the row's top, and the row's height.
  int y_in_row = 0;
  int row_height = 0;
  // The drag came to this row from below: the row is above the dragged tab's place
  // (EnteredRowFromBelow).
  bool row_above = false;
  // The drag already holds over this row's middle (its edges are then narrower).
  bool holding_row = false;
  // The dragged tab's middle is still over its own place in the column, the gap the rows around
  // it leave, rather than over a row. The row is then the one on the side it heads for (above it
  // when its middle is in the gap's upper half); `y_in_row` and the rest don't count.
  bool over_own_place = false;
};

// What the drag does over a row.
enum class TabDropZone {
  kReorder,  // as Chromium does: over a row it can't split with, or past one in its far edge
  kWait,     // the near edge of a tab it can split with: it stays on the side it came from
  kSplit,    // the middle of a tab it can split with
  kStay,     // still over its own place, heading for a tab it can split with: it doesn't move
};
TabDropZone TabDropZoneFor(const TabDropSplitCandidate& candidate);

// Over its own place (`over_own_place`), the gap from `gap_top` to `gap_bottom` that the rows
// around the dragged tab leave (`has_above`, `has_below`: whether there is a row on that side): the
// row its middle at `middle_y` heads for. The one above in the gap's upper half, the one below in
// its lower half, the only one if there is one; none without rows.
enum class OwnPlaceHeading { kAbove, kBelow };
std::optional<OwnPlaceHeading> OwnPlaceHeadsFor(bool has_above,
                                                bool has_below,
                                                int middle_y,
                                                int gap_top,
                                                int gap_bottom);

// The side a drag came to a row from, kept while it stays over that row (neither the tab strip's
// order, which a drag into a tab group changes first, nor the dragged row's bounds, laid out at the
// top of its list while dragged, say it): from below when the dragged tab's middle entered the row,
// at `y_in_row` from its top, through its lower half.
bool EnteredRowFromBelow(int y_in_row, int row_height);

// Whether the drag is over the middle of a tab it can be split with.
bool OffersTabDropSplit(const TabDropSplitCandidate& candidate);

// Where the dragged tab goes in a row's near edge (kWait): after that row when it comes from below
// (the row above it), before it when it comes from above. Within a list that is where it already
// is; over a tab group's last tab from below, it is the group's new last tab.
enum class TabDropWaitPlacement { kAfterRow, kBeforeRow };
TabDropWaitPlacement TabDropWaitPlacementFor(bool row_above);

// A split view orders its two tabs as the tab strip does. Whether the split made from the tab
// dropped onto (`target_index`) and the dragged tab (`dragged_index`) must be reversed so the tab
// dropped onto is on the left and the dragged tab on the right.
bool TabDropSplitNeedsReverse(int target_index, int dragged_index);

// The hold over a tab's middle: kTabDropSplitHold after it starts over a tab, `on_ready` runs (the
// tab lights up) and a drop splits. Tabs are their handles' raw values.
class TabDropSplitHold {
 public:
  explicit TabDropSplitHold(base::RepeatingClosure on_ready);
  TabDropSplitHold(const TabDropSplitHold&) = delete;
  TabDropSplitHold& operator=(const TabDropSplitHold&) = delete;
  ~TabDropSplitHold();

  // The drag of `dragged` is over the middle of `target`: a new target starts the hold again, the
  // same one keeps it.
  void Hold(int32_t target, int32_t dragged);
  // Lets go: no hold, nothing ready (the drag left the middle, ended or was cancelled).
  void Clear();

  bool IsHolding(int32_t target) const { return target_ == target; }
  bool ready() const { return ready_; }
  std::optional<int32_t> target() const { return target_; }
  std::optional<int32_t> dragged() const { return dragged_; }

 private:
  void Ready();

  base::RepeatingClosure on_ready_;
  base::OneShotTimer timer_;
  std::optional<int32_t> target_;
  std::optional<int32_t> dragged_;
  bool ready_ = false;
};

}  // namespace lb

#endif  // LB_BROWSER_TABS_TAB_DROP_SPLIT_H_

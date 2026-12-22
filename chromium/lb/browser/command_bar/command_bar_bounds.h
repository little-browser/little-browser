// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_COMMAND_BAR_COMMAND_BAR_BOUNDS_H_
#define LB_BROWSER_COMMAND_BAR_COMMAND_BAR_BOUNDS_H_

#include "ui/gfx/geometry/rect.h"

namespace lb {

inline constexpr int kCommandBarWidth = 640;

// How wide the desktop command bar is over a window `window_width` wide, on a screen whose usable
// area is `screen_width` wide: kCommandBarWidth, less in a narrower window, with a margin on each
// side, but wide enough to type in even where that is wider than the window (a page's small popup).
int CommandBarWidth(int window_width, int screen_width);

// Where it goes, on the screen, `height` high now and `full_height` with all the results it can
// list: over `window`, centred, a little down from its top; moved as far as it must to be within
// `work_area`, the screen's usable area, with all its results, so that it stays where it is while
// they come and go.
gfx::Rect CommandBarBounds(const gfx::Rect& window,
                           const gfx::Rect& work_area,
                           int height,
                           int full_height);

}  // namespace lb

#endif  // LB_BROWSER_COMMAND_BAR_COMMAND_BAR_BOUNDS_H_

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_TABS_FIND_BAR_PLACE_H_
#define LB_BROWSER_TABS_FIND_BAR_PLACE_H_

#include "ui/gfx/geometry/rect.h"

namespace lb {

// Where the find bar may be, in the window it is over (Chromium's FindBarHost, for a tab and for a
// Peek): within `page`, so it stays off the sidebar and in the Peek's card. A page narrower than
// the bar would cut off its text field and buttons, so the bar then keeps its `bar_width` and
// reaches past the page's left edge (its right one, right to left), but not out of the window,
// which is `window_width` wide.
gfx::Rect FindBarBox(const gfx::Rect& page, int bar_width, int window_width, bool right_to_left);

}  // namespace lb

#endif  // LB_BROWSER_TABS_FIND_BAR_PLACE_H_

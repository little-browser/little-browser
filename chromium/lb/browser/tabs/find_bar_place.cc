// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/find_bar_place.h"

#include <algorithm>

namespace lb {

gfx::Rect FindBarBox(const gfx::Rect& page, int bar_width, int window_width, bool right_to_left) {
  const int width = std::min(bar_width, window_width);
  if (page.width() >= width) {
    return page;
  }
  const int x = right_to_left ? page.x() : page.right() - width;
  return gfx::Rect(std::clamp(x, 0, window_width - width), page.y(), width, page.height());
}

}  // namespace lb

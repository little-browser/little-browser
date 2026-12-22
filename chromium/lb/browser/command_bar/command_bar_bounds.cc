// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/command_bar/command_bar_bounds.h"

#include <algorithm>

namespace lb {

namespace {

constexpr int kMinWidth = 320;
constexpr int kMargin = 40;      // to the window's edges
constexpr int kTopPercent = 14;  // of the window's height, above the bar

}  // namespace

int CommandBarWidth(int window_width, int screen_width) {
  return std::min(
      {kCommandBarWidth, std::max(kMinWidth, window_width - 2 * kMargin), screen_width});
}

gfx::Rect CommandBarBounds(const gfx::Rect& window,
                           const gfx::Rect& work_area,
                           int height,
                           int full_height) {
  const int width = CommandBarWidth(window.width(), work_area.width());
  const int x = window.x() + (window.width() - width) / 2;
  const int y = window.y() + window.height() * kTopPercent / 100;
  // With no room for all of it, its field, at the top, is what must show.
  const int last_y = work_area.bottom() - std::max(height, full_height);
  return gfx::Rect(std::max(work_area.x(), std::min(x, work_area.right() - width)),
                   std::max(work_area.y(), std::min(y, last_y)), width, height);
}

}  // namespace lb

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/window_buttons_row.h"

namespace lb {

DEFINE_UI_CLASS_PROPERTY_KEY(int, kTitleRowButtonsEndKey, 0)
DEFINE_UI_CLASS_PROPERTY_KEY(bool, kWindowButtonsHiddenKey, false)

namespace {

// The gap between the row's last button and the window buttons.
constexpr int kTrailingGap = 4;

}  // namespace

int TitleRowButtonsEnd(bool toolbar_in_sidebar, int toolbar_end, int frame_width) {
  if (!toolbar_in_sidebar || toolbar_end <= 0 || toolbar_end >= frame_width) {
    return 0;
  }
  return toolbar_end;
}

WindowButtonExclusions WindowButtonExclusionsToClear(const ui::PropertyHandler& frame,
                                                     bool leading_buttons,
                                                     bool trailing_buttons) {
  const bool hidden = frame.GetProperty(kWindowButtonsHiddenKey);
  return {
      .leading = leading_buttons && hidden,
      .trailing = trailing_buttons && (hidden || frame.GetProperty(kTitleRowButtonsEndKey) > 0),
  };
}

int TitleRowTrailingInset(bool toolbar_in_sidebar,
                          bool buttons_hidden,
                          int trailing_buttons_width) {
  if (!toolbar_in_sidebar || buttons_hidden || trailing_buttons_width <= 0) {
    return 0;
  }
  return trailing_buttons_width + kTrailingGap;
}

}  // namespace lb

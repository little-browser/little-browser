// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_TABS_WINDOW_BUTTONS_ROW_H_
#define LB_BROWSER_TABS_WINDOW_BUTTONS_ROW_H_

#include "ui/base/class_property.h"

namespace lb {

// Linux, where Chromium draws the window's buttons (minimise, maximise, close) in its frame
// (OpaqueBrowserFrameView): the sidebar's toolbar row is the window's title row, as on macOS, so
// the buttons are in it. The sidebar sets these on the frame view, which lays the buttons out by
// them (linux-window-buttons-ui.patch).

// Where trailing buttons end, in the frame view (logical: from its leading edge): the end of the
// sidebar's toolbar while it is in the sidebar; 0 for the window's own corner.
extern const ui::ClassProperty<int>* const kTitleRowButtonsEndKey;

// Whether the buttons are hidden: a hidden sidebar shows nothing of itself, not even them
// (lb::WindowButtonsShown).
extern const ui::ClassProperty<bool>* const kWindowButtonsHiddenKey;

// Where trailing buttons end, as kTitleRowButtonsEndKey has it: `toolbar_end` (the toolbar's end
// in the frame view) while the toolbar is in the sidebar and short of `frame_width`, else 0.
int TitleRowButtonsEnd(bool toolbar_in_sidebar, int toolbar_end, int frame_width);

// Which of the frame's exclusions for its buttons (the corners the top of the window keeps clear
// of them) go, the buttons being elsewhere: the trailing one while trailing buttons are in the
// title row or hidden, the leading one while leading buttons are hidden. `frame` is the frame
// view, with the properties above; on Linux the buttons may be on both sides at once.
struct WindowButtonExclusions {
  bool leading = false;
  bool trailing = false;
};
WindowButtonExclusions WindowButtonExclusionsToClear(const ui::PropertyHandler& frame,
                                                     bool leading_buttons,
                                                     bool trailing_buttons);

// The room the sidebar's toolbar leaves at its end for trailing window buttons in its row:
// `trailing_buttons_width` (their widths together) and a gap, while the toolbar is in the sidebar
// and the buttons show; else 0.
int TitleRowTrailingInset(bool toolbar_in_sidebar,
                          bool buttons_hidden,
                          int trailing_buttons_width);

}  // namespace lb

#endif  // LB_BROWSER_TABS_WINDOW_BUTTONS_ROW_H_

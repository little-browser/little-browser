// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_TABS_WINDOW_SAVE_H_
#define LB_BROWSER_TABS_WINDOW_SAVE_H_

namespace lb {

// A window as its space's tabs are about to be saved from its strip.
struct WindowSaveState {
  bool is_private = false;
  // The space's saved tabs are in the strip, or the window keeps those it opened with.
  bool loaded = false;
  bool empty = false;        // no tab in the strip
  bool closing_all = false;  // the window is closing: its strip empties tab by tab
  bool closing = false;      // the save made as that starts
};

// Whether the strip is what the space's saved tabs are to be. A window just opened has one blank
// tab until its space's tabs are loaded: saved then, the space would be empty, and with sync its
// tabs would close on every device.
bool SavesItsSpace(const WindowSaveState& window);

}  // namespace lb

#endif  // LB_BROWSER_TABS_WINDOW_SAVE_H_

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/window_save.h"

namespace lb {

bool SavesItsSpace(const WindowSaveState& window) {
  if (window.is_private || !window.loaded || window.empty) {
    return false;
  }
  return window.closing || !window.closing_all;
}

}  // namespace lb

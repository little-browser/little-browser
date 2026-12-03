// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/split_focus.h"

namespace lb {

bool ActivatesOnSplitFocus(const SplitFocus& focus) {
  return focus.in_window && focus.split && !focus.active && focus.active_in_same_split;
}

}  // namespace lb

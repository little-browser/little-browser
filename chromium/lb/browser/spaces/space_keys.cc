// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/spaces/space_keys.h"

#include "ui/events/event_constants.h"

namespace lb {

int SpaceNumberModifiers(bool mac) {
  return mac ? ui::EF_CONTROL_DOWN : ui::EF_CONTROL_DOWN | ui::EF_SHIFT_DOWN;
}

int SpaceArrowModifiers(bool mac) {
  return mac ? ui::EF_CONTROL_DOWN | ui::EF_ALT_DOWN : ui::EF_ALT_DOWN | ui::EF_SHIFT_DOWN;
}

}  // namespace lb

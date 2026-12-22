// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/spaces/space_keys.h"

#include <algorithm>

#include "ui/events/event_constants.h"
#include "ui/events/keycodes/keyboard_codes.h"

namespace lb {

int SpaceNumberModifiers(bool mac) {
  return mac ? ui::EF_CONTROL_DOWN : ui::EF_CONTROL_DOWN | ui::EF_SHIFT_DOWN;
}

int SpaceArrowModifiers(bool mac) {
  return mac ? ui::EF_CONTROL_DOWN | ui::EF_ALT_DOWN : ui::EF_ALT_DOWN | ui::EF_SHIFT_DOWN;
}

std::vector<ui::Accelerator> SpaceKeyAccelerators(bool mac) {
  std::vector<ui::Accelerator> keys;
  for (int i = 0; i < 9; ++i) {
    keys.emplace_back(static_cast<ui::KeyboardCode>(ui::VKEY_1 + i), SpaceNumberModifiers(mac));
  }
  keys.emplace_back(ui::VKEY_LEFT, SpaceArrowModifiers(mac));
  keys.emplace_back(ui::VKEY_RIGHT, SpaceArrowModifiers(mac));
  return keys;
}

std::optional<SpaceKey> SpaceKeyFor(const ui::Accelerator& accelerator, bool mac) {
  if (!std::ranges::contains(SpaceKeyAccelerators(mac), accelerator)) {
    return std::nullopt;
  }
  switch (accelerator.key_code()) {
    case ui::VKEY_LEFT:
      return SpaceKey{.step = -1};
    case ui::VKEY_RIGHT:
      return SpaceKey{.step = 1};
    default:
      return SpaceKey{.index = static_cast<size_t>(accelerator.key_code() - ui::VKEY_1)};
  }
}

std::optional<size_t> SpaceForKey(const SpaceKey& key, size_t active, size_t count) {
  if (count == 0) {
    return std::nullopt;
  }
  const int n = static_cast<int>(count);
  const size_t target =
      key.index ? *key.index
                : static_cast<size_t>(((static_cast<int>(active) + key.step) % n + n) % n);
  return target < count ? std::optional(target) : std::nullopt;
}

}  // namespace lb

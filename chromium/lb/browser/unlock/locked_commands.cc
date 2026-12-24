// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/unlock/locked_commands.h"

#include <string_view>

#include "chrome/app/chrome_command_ids.h"

namespace lb {

bool CommandWorksWhileLocked(int command_id) {
  switch (command_id) {
    case IDC_EXIT:
    case IDC_CLOSE_WINDOW:
    case IDC_MINIMIZE_WINDOW:
      return true;
    default:
      return false;
  }
}

LockedKey KeyWhileLocked(char16_t key, bool command) {
  if (command) {
    // Quit, Hide, Minimise, Close, and the next window: no Copy, which a hidden field would take.
    return std::u16string_view(u"qhmw`").contains(key) ? LockedKey::kMenu : LockedKey::kNowhere;
  }
  return std::u16string_view(u"\r\n\x03 ").contains(key) ? LockedKey::kAsk : LockedKey::kNowhere;
}

}  // namespace lb

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/extensions/extension_icons.h"

namespace lb {

std::vector<std::string> ExtensionIconsToPin(const std::vector<std::string>& actions,
                                             const std::set<std::string>& pinned,
                                             bool done) {
  std::vector<std::string> to_pin;
  if (done) {
    return to_pin;
  }
  for (const std::string& action : actions) {
    if (!pinned.contains(action)) {
      to_pin.push_back(action);
    }
  }
  return to_pin;
}

}  // namespace lb

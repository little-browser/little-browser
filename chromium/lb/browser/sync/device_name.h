// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_DEVICE_NAME_H_
#define LB_BROWSER_SYNC_DEVICE_NAME_H_

#include <string>
#include <string_view>

namespace lb {

// The name a computer has in its sync group's list until someone renames it: the name its user
// gave it (macOS's Computer Name, "Sam's MacBook Pro"), else its host name up to the first dot
// ("Sams-MacBook-Pro"), else `fallback`. Spaces around each are ignored.
std::string PickDeviceName(std::string_view computer_name,
                           std::string_view host_name,
                           std::string_view fallback);

// PickDeviceName for this computer.
std::string ThisComputerDeviceName(std::string_view fallback);

// The name this computer's user gave it: macOS's Computer Name (System Settings › General ›
// About). Empty where there is none, or on other platforms.
std::string FriendlyComputerName();

}  // namespace lb

#endif  // LB_BROWSER_SYNC_DEVICE_NAME_H_

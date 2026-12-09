// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_DEVICE_PLATFORM_H_
#define LB_BROWSER_SYNC_DEVICE_PLATFORM_H_

#include <string>
#include <string_view>

namespace lb {

// How a sync group's device list names a device's platform (docs/ux.md section 15), for shells
// without string resources of their own. Unit tested in device_platform_unittest.cc.

// The platform a device record names ("macos", "android", "windows", "linux") as people write it:
// "macOS", "Android", "Windows", "Linux". Another name stays as it is.
std::string PlatformDisplayName(std::string_view platform);

// A device row's line under its name: its platform, then when it last synced, as
// "macOS · Last synced 5 May at 10:00"; just `synced` when the record names no platform.
std::u16string DeviceStatusLine(std::string_view platform, std::u16string_view synced);

}  // namespace lb

#endif  // LB_BROWSER_SYNC_DEVICE_PLATFORM_H_

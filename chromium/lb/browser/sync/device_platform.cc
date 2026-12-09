// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/device_platform.h"

#include "base/strings/strcat.h"
#include "base/strings/utf_string_conversions.h"

namespace lb {

std::string PlatformDisplayName(std::string_view platform) {
  if (platform == "macos") {
    return "macOS";
  }
  if (platform == "android") {
    return "Android";
  }
  if (platform == "windows") {
    return "Windows";
  }
  if (platform == "linux") {
    return "Linux";
  }
  return std::string(platform);
}

std::u16string DeviceStatusLine(std::string_view platform, std::u16string_view synced) {
  if (platform.empty()) {
    return std::u16string(synced);
  }
  return base::StrCat({base::UTF8ToUTF16(PlatformDisplayName(platform)), u" · ", synced});
}

}  // namespace lb

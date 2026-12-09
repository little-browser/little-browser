// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/device_name.h"

#include "base/strings/string_util.h"
#include "build/build_config.h"
#include "net/base/network_interfaces.h"

namespace lb {

std::string PickDeviceName(std::string_view computer_name,
                           std::string_view host_name,
                           std::string_view fallback) {
  std::string_view friendly = base::TrimWhitespaceASCII(computer_name, base::TRIM_ALL);
  if (!friendly.empty()) {
    return std::string(friendly);
  }
  std::string_view host = base::TrimWhitespaceASCII(host_name, base::TRIM_ALL);
  host = host.substr(0, host.find('.'));
  return std::string(host.empty() ? fallback : host);
}

std::string ThisComputerDeviceName(std::string_view fallback) {
  return PickDeviceName(FriendlyComputerName(), net::GetHostName(), fallback);
}

#if !BUILDFLAG(IS_MAC)
std::string FriendlyComputerName() {
  return {};
}
#endif

}  // namespace lb

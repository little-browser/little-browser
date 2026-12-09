// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/device_name.h"

#include <SystemConfiguration/SystemConfiguration.h>

#include "base/apple/scoped_cftyperef.h"
#include "base/strings/sys_string_conversions.h"

namespace lb {

std::string FriendlyComputerName() {
  base::apple::ScopedCFTypeRef<CFStringRef> name(
      SCDynamicStoreCopyComputerName(/*store=*/nullptr, /*nameEncoding=*/nullptr));
  return name ? base::SysCFStringRefToUTF8(name.get()) : std::string();
}

}  // namespace lb

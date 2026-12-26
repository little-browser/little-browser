// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/media/cdm_helper.h"

#include <string>

#include "base/strings/strcat.h"

namespace lb {

base::FilePath CdmHelperExecutable(const base::FilePath& framework_bundle,
                                   std::string_view helper_name) {
  if (framework_bundle.empty()) {
    return base::FilePath();
  }
  // As Chromium lays its helpers out: Helpers/<name>.app/Contents/MacOS/<name> inside the
  // versioned framework folder (chrome/common/chrome_paths_mac.mm).
  const std::string name = base::StrCat({helper_name, kCdmHelperSuffix});
  return framework_bundle.Append("Helpers")
      .Append(name + ".app")
      .Append("Contents")
      .Append("MacOS")
      .Append(name);
}

}  // namespace lb

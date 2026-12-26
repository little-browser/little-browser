// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_MEDIA_CDM_HELPER_H_
#define LB_BROWSER_MEDIA_CDM_HELPER_H_

#include <string_view>

#include "base/files/file_path.h"

// macOS: the helper app the Content Decryption Module (Widevine) runs in.
//
// Chromium's helpers are signed with the hardened runtime, whose library validation lets a process
// load only libraries signed by Apple or by its own team. The Widevine CDM is Google's, so in them
// macOS refuses it ("mapping process and mapped file have different Team IDs") and sites with
// protected media can't play. Chromium builds no helper without library validation, since Chrome's
// own team signs its CDM (crbug.com/461717105). desktop/patches/lb/cdm-helper.patch adds one,
// launches the CDM's process in it and resolves its executable here, and
// desktop/scripts/package-macos.sh signs it with the hardened runtime and the plugin entitlements
// (desktop/entitlements/helper-plugin-entitlements.plist), whose disable-library-validation turns
// that validation off for this helper alone.
namespace lb {

// What follows the helper's name in the CDM helper's app and executable, "Little Browser Helper
// (Plugin).app". The same text is in chrome/BUILD.gn's plugin_helper_params
// (desktop/patches/lb/cdm-helper.patch) and the "*Plugin)" case of
// desktop/scripts/package-macos.sh.
inline constexpr char kCdmHelperSuffix[] = " (Plugin)";

// The CDM helper's executable: `framework_bundle` is the versioned framework folder, whose
// Helpers/ holds Chromium's helper apps, and `helper_name` the plain helper's executable name
// (chrome::kHelperProcessExecutableName, "Little Browser Helper"). Empty when `framework_bundle`
// is. For an app bundle only: chrome::GetFrameworkBundlePath() expects one, so the hook in
// cdm-helper.patch checks base::apple::AmIBundled() first, as Chromium's does for its Alerts helper.
base::FilePath CdmHelperExecutable(const base::FilePath& framework_bundle,
                                   std::string_view helper_name);

}  // namespace lb

#endif  // LB_BROWSER_MEDIA_CDM_HELPER_H_

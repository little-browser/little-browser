// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/media/cdm_helper.h"

#include "base/files/file_path.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {

namespace {

constexpr char kFramework[] =
    "/Applications/Little Browser.app/Contents/Frameworks/"
    "Little Browser Framework.framework/Versions/159.0.8154.112";

}  // namespace

// The executable is inside its own helper app, next to Chromium's helpers, and named after the
// plain helper with the suffix, as chrome/BUILD.gn builds it.
TEST(CdmHelperTest, ExecutableInsideTheHelperApp) {
  EXPECT_EQ(CdmHelperExecutable(base::FilePath(kFramework), "Little Browser Helper").value(),
            std::string(kFramework) +
                "/Helpers/Little Browser Helper (Plugin).app/Contents/MacOS/"
                "Little Browser Helper (Plugin)");
}

// No framework folder gives no path, not a relative one. (A run outside an app bundle doesn't get
// here: the hook in cdm-helper.patch answers it with an empty path, Chromium's default child path,
// before asking.)
TEST(CdmHelperTest, NoFrameworkNoHelper) {
  EXPECT_TRUE(CdmHelperExecutable(base::FilePath(), "Little Browser Helper").empty());
}

// The suffix is what desktop/scripts/package-macos.sh signs without library validation
// ("*Plugin)"), and chrome/BUILD.gn's plugin_helper_params in cdm-helper.patch: a renamed helper
// would be built, signed as an ordinary helper and refuse the CDM.
TEST(CdmHelperTest, SuffixIsTheSignedOne) {
  EXPECT_STREQ(kCdmHelperSuffix, " (Plugin)");
}

}  // namespace lb

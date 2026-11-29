// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/importer/import_sources_platform.h"

#include "testing/gtest/include/gtest/gtest.h"

namespace lb::import_platform {
namespace {

TEST(ImportSourcesPlatformTest, ACandidateCopiesWhole) {
  Candidate c;
  EXPECT_FALSE(c.is_arc);
  EXPECT_TRUE(c.icon_png.empty());
  c.name = u"Chrome";
  c.user_data = base::FilePath("/home/ana/.config/google-chrome");
  c.app_id = "google-chrome.desktop";
  c.key_service = "chrome";
  c.icon_png = {1, 2, 3};
  Candidate copy(c);
  EXPECT_EQ(copy.name, u"Chrome");
  EXPECT_EQ(copy.user_data, c.user_data);
  EXPECT_EQ(copy.app_id, "google-chrome.desktop");
  EXPECT_EQ(copy.key_service, "chrome");
  EXPECT_EQ(copy.icon_png, (std::vector<uint8_t>{1, 2, 3}));
  Candidate assigned;
  assigned = c;
  EXPECT_EQ(assigned.app_id, "google-chrome.desktop");
}

}  // namespace
}  // namespace lb::import_platform

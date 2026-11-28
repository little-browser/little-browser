// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/omnibox/address_display.h"

#include "testing/gtest/include/gtest/gtest.h"
#include "url/gurl.h"

namespace lb {
namespace {

TEST(AddressDisplayTest, WebPagesShowTheirDomainOnly) {
  EXPECT_TRUE(AddressShowsDomainOnly(GURL("https://gitlab.com/little-browser/x?q=1")));
  EXPECT_TRUE(AddressShowsDomainOnly(GURL("http://example.com/path")));
}

TEST(AddressDisplayTest, OtherAddressesKeepTheirPaths) {
  EXPECT_FALSE(AddressShowsDomainOnly(GURL("chrome://settings/autofill")));
  EXPECT_FALSE(AddressShowsDomainOnly(GURL("file:///Users/me/notes.html")));
  EXPECT_FALSE(AddressShowsDomainOnly(GURL("data:text/html,hi")));
  EXPECT_FALSE(AddressShowsDomainOnly(GURL("about:blank")));
  EXPECT_FALSE(AddressShowsDomainOnly(GURL()));
}

}  // namespace
}  // namespace lb

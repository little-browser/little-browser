// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/privacy/safe_browsing_lists.h"

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

using enum safe_browsing::SBThreatType;

constexpr bool kDesktop = false;
constexpr bool kAndroid = true;

TEST(SafeBrowsingListsTest, PageListsFollowChromiumOnEveryPlatform) {
  for (auto type : {SB_THREAT_TYPE_URL_PHISHING, SB_THREAT_TYPE_URL_MALWARE,
                    SB_THREAT_TYPE_URL_UNWANTED}) {
    for (bool android : {kDesktop, kAndroid}) {
      EXPECT_TRUE(DownloadsSafeBrowsingList(true, type, android));
      EXPECT_FALSE(DownloadsSafeBrowsingList(false, type, android));
    }
  }
}

// Google refuses these to an API key, and one refused list fails the whole update.
TEST(SafeBrowsingListsTest, ListsGoogleRefusesAKeyAreNeverDownloaded) {
  for (auto type : {SB_THREAT_TYPE_URL_BINARY_MALWARE, SB_THREAT_TYPE_BILLING}) {
    for (bool android : {kDesktop, kAndroid}) {
      EXPECT_FALSE(DownloadsSafeBrowsingList(true, type, android));
    }
  }
}

TEST(SafeBrowsingListsTest, ExtensionAndDownloadListsAreDesktopOnly) {
  for (auto type : {SB_THREAT_TYPE_EXTENSION, SB_THREAT_TYPE_CSD_DOWNLOAD_ALLOWLIST}) {
    EXPECT_TRUE(DownloadsSafeBrowsingList(true, type, kDesktop));
    EXPECT_FALSE(DownloadsSafeBrowsingList(true, type, kAndroid));
    EXPECT_FALSE(DownloadsSafeBrowsingList(false, type, kDesktop));
  }
}

// Lists not known to be given to a key stay off even where Chromium would download them (a Chrome
// build, or a list Chromium starts downloading).
TEST(SafeBrowsingListsTest, OtherListsAreNeverDownloaded) {
  for (auto type : {SB_THREAT_TYPE_CSD_ALLOWLIST, SB_THREAT_TYPE_SUBRESOURCE_FILTER,
                    SB_THREAT_TYPE_SUSPICIOUS_SITE, SB_THREAT_TYPE_API_ABUSE,
                    SB_THREAT_TYPE_HIGH_CONFIDENCE_ALLOWLIST}) {
    for (bool android : {kDesktop, kAndroid}) {
      EXPECT_FALSE(DownloadsSafeBrowsingList(true, type, android));
    }
  }
}

}  // namespace
}  // namespace lb

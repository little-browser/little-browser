// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/update/update_checks.h"

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

// Any extension id; extensions aren't told apart.
constexpr char kExtensionId[] = "jebgalgnebhfojomionfpkfelancnnkf";
// Components the component updater registers that stay blocked: Crowd Deny's list and the
// hyphenation dictionaries (their installers in chrome/browser/component_updater).
constexpr char kCrowdDenyId[] = "ggkkehgbnfjpeggfpleeakpidbkibbmn";
constexpr char kHyphenationId[] = "jamhcnnkihinmdlkakkaopbjbbcngflc";

TEST(UpdateChecksTest, ExtensionsCheckTheStore) {
  EXPECT_TRUE(MayCheckForUpdates(Updater::kExtensions, kExtensionId));
  // An extension with Widevine's id is still an extension.
  EXPECT_TRUE(MayCheckForUpdates(Updater::kExtensions, kWidevineCdmComponentId));
}

TEST(UpdateChecksTest, OnlyWidevineComponentChecks) {
  EXPECT_TRUE(MayCheckForUpdates(Updater::kComponents, kWidevineCdmComponentId));
  EXPECT_FALSE(MayCheckForUpdates(Updater::kComponents, kCrowdDenyId));
  EXPECT_FALSE(MayCheckForUpdates(Updater::kComponents, kHyphenationId));
  EXPECT_FALSE(MayCheckForUpdates(Updater::kComponents, ""));
  // The id must match whole.
  EXPECT_FALSE(MayCheckForUpdates(Updater::kComponents, "oimompecagnajdejgnnjijobebaeige"));
}

TEST(UpdateChecksTest, OtherUpdatersNeverCheck) {
  EXPECT_FALSE(MayCheckForUpdates(Updater::kOther, kWidevineCdmComponentId));
  EXPECT_FALSE(MayCheckForUpdates(Updater::kOther, kExtensionId));
}

}  // namespace
}  // namespace lb

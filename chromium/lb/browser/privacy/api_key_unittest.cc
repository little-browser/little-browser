// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// A release's Google API key is Safe Browsing's only (chromium/patches/api-key-safe-browsing-only.patch):
// Safe Browsing's requests carry it, while the features that start once a key is configured
// (translation, password affiliation lookups) stay off. This fails if either changes.

#include "base/functional/callback_helpers.h"
#include "components/affiliations/core/browser/hash_affiliation_fetcher.h"
#include "components/safe_browsing/core/browser/db/sb_protocol_config.h"
#include "google_apis/api_key_cache.h"
#include "google_apis/default_api_keys.h"
#include "google_apis/google_api_keys.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

namespace with_key {
// A build with a key, as a release's (google_api_key in its args.gn).
#undef GOOGLE_API_KEY
#define GOOGLE_API_KEY "AIzaLbTestKey"
#include "google_apis/default_api_keys-inc.cc"
#undef GOOGLE_API_KEY
}  // namespace with_key

constexpr char kKey[] = "AIzaLbTestKey";

// The build's keys with kKey, which GOOGLE_API_KEY in the environment (as desktop/README.md
// suggests for trying the lists) can't replace.
google_apis::DefaultApiKeys KeysWithTestKey() {
  google_apis::DefaultApiKeys keys = with_key::GetDefaultApiKeysFromDefinedValues();
  keys.allow_override_via_environment = false;
  return keys;
}

class ApiKeyTest : public testing::Test {
 protected:
  google_apis::ApiKeyCache cache_{KeysWithTestKey()};
  base::ScopedClosureRunner scoped_cache_ = google_apis::SetScopedApiKeyCacheForTesting(&cache_);
};

TEST_F(ApiKeyTest, SafeBrowsingRequestsCarryTheKey) {
  EXPECT_EQ(google_apis::GetAPIKey(), kKey);
  EXPECT_EQ(safe_browsing::GetSBProtocolConfig("lb", /*disable_auto_update=*/false).key_param,
            kKey);
}

TEST_F(ApiKeyTest, FeaturesWaitingForAKeyStayOff) {
  // Translation (TranslateManager) and the rest ask this before they start.
  EXPECT_FALSE(google_apis::HasAPIKeyConfigured());
  EXPECT_FALSE(affiliations::HashAffiliationFetcher::IsFetchPossible());
}

}  // namespace
}  // namespace lb

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_secrets.h"

#include <cstdint>
#include <string>
#include <vector>

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

rust::Vec<uint8_t> Bytes(std::vector<uint8_t> v) {
  rust::Vec<uint8_t> out;
  for (uint8_t b : v) {
    out.push_back(b);
  }
  return out;
}

std::vector<uint8_t> Std(const rust::Vec<uint8_t>& v) {
  return std::vector<uint8_t>(v.begin(), v.end());
}

TEST(SyncSecretsTest, RoundTrips) {
  core::SyncSecrets secrets;
  secrets.device_private_key = Bytes({1, 2, 3});
  secrets.token = Bytes({0, 255});
  secrets.keys.push_back(core::SyncEpochKey{1, Bytes({9})});
  secrets.keys.push_back(core::SyncEpochKey{2, Bytes({8, 7})});
  std::optional<core::SyncSecrets> back = ParseSyncSecrets(SerializeSyncSecrets(secrets));
  ASSERT_TRUE(back);
  EXPECT_EQ(Std(back->device_private_key), std::vector<uint8_t>({1, 2, 3}));
  EXPECT_EQ(Std(back->token), std::vector<uint8_t>({0, 255}));
  ASSERT_EQ(back->keys.size(), 2u);
  EXPECT_EQ(back->keys[1].epoch, 2u);
  EXPECT_EQ(Std(back->keys[1].sync_key), std::vector<uint8_t>({8, 7}));
}

TEST(SyncSecretsTest, KeepsAPhrasesKeyWhileThereIsOne) {
  core::SyncSecrets secrets;
  secrets.device_private_key.push_back(1);
  secrets.token.push_back(2);
  EXPECT_EQ(SerializeSyncSecrets(secrets).find("phrase_key"), std::string::npos);
  std::optional<core::SyncSecrets> back = ParseSyncSecrets(SerializeSyncSecrets(secrets));
  ASSERT_TRUE(back);
  EXPECT_TRUE(back->phrase_key.empty());
  secrets.phrase_key.push_back(3);
  back = ParseSyncSecrets(SerializeSyncSecrets(secrets));
  ASSERT_TRUE(back);
  ASSERT_EQ(back->phrase_key.size(), 1u);
  EXPECT_EQ(back->phrase_key[0], 3);
  EXPECT_FALSE(ParseSyncSecrets(
      R"({"device_private_key":"AQ==","token":"Ag==","keys":[],"phrase_key":"!"})"));
}

TEST(SyncSecretsTest, RefusesAnythingElse) {
  for (const char* text : {
           "",
           "[]",
           R"({"token": "AA==", "keys": []})",
           R"({"device_private_key": "AA==", "token": "!!", "keys": []})",
           R"({"device_private_key": "AA==", "token": "AA=="})",
           R"({"device_private_key": "AA==", "token": "AA==", "keys": [[1]]})",
           R"({"device_private_key": "AA==", "token": "AA==", "keys": [[-1, "AA=="]]})",
           R"({"device_private_key": "AA==", "token": "AA==", "keys": [["1", "AA=="]]})",
           R"({"device_private_key": "AA==", "token": "AA==", "keys": [[1, 5]]})",
       }) {
    EXPECT_FALSE(ParseSyncSecrets(text)) << text;
  }
}

}  // namespace
}  // namespace lb

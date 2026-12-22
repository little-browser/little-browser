// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_data.h"

#include <memory>
#include <string_view>

#include "base/files/file_util.h"
#include "base/files/scoped_temp_dir.h"
#include "base/memory/scoped_refptr.h"
#include "base/test/task_environment.h"
#include "base/time/time.h"
#include "components/prefs/json_pref_store.h"
#include "components/prefs/pref_registry_simple.h"
#include "components/prefs/pref_service.h"
#include "components/prefs/pref_service_factory.h"
#include "components/prefs/testing_pref_service.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

TEST(SyncDataTest, EveryKindSyncsUntilTurnedOff) {
  TestingPrefServiceSimple local_state;
  RegisterLocalStatePrefs(local_state.registry());
  for (SyncData data : kSyncData) {
    EXPECT_TRUE(SyncsData(local_state, data)) << SyncDataName(data);
  }
  SetSyncsData(local_state, SyncData::kOpenTabs, false);
  SetSyncsData(local_state, SyncData::kHistory, false);
  EXPECT_FALSE(SyncsData(local_state, SyncData::kOpenTabs));
  EXPECT_FALSE(SyncsData(local_state, SyncData::kHistory));
  EXPECT_TRUE(SyncsData(local_state, SyncData::kBookmarks));
  EXPECT_TRUE(SyncsData(local_state, SyncData::kAddresses));
  SetSyncsData(local_state, SyncData::kHistory, true);
  EXPECT_TRUE(SyncsData(local_state, SyncData::kHistory));
  EXPECT_EQ(local_state.GetList(kSyncOffPref).size(), 1u);
}

TEST(SyncDataTest, ForgettingTheGroupForgetsWhatItLeft) {
  TestingPrefServiceSimple local_state;
  RegisterLocalStatePrefs(local_state.registry());
  local_state.SetString(kSyncReplacingPref, "{}");
  SetLastSynced(local_state, base::Time::Now());
  SetSyncsData(local_state, SyncData::kHistory, false);
  ForgetSyncGroup(local_state);
  EXPECT_TRUE(local_state.GetString(kSyncReplacingPref).empty());
  EXPECT_TRUE(LastSynced(local_state).is_null());
  EXPECT_FALSE(SyncsData(local_state, SyncData::kHistory));  // the switches stay
}

TEST(SyncDataTest, ReplacingStartsAfreshAndKeepingClearsIt) {
  TestingPrefServiceSimple local_state;
  RegisterLocalStatePrefs(local_state.registry());
  local_state.SetString(kSyncReplacingPref, R"({"profiles":["p"],"taken":["profile"]})");
  // Back after a year with a replace still noted: every mirror takes the group's copy again.
  SetReplacingOwnCopy(local_state, true);
  EXPECT_EQ(local_state.GetString(kSyncReplacingPref), "{}");
  SetReplacingOwnCopy(local_state, false);
  EXPECT_TRUE(local_state.GetString(kSyncReplacingPref).empty());
}

TEST(SyncDataTest, PrefsWhoseFileCouldntBeReadAreLost) {
  base::test::TaskEnvironment task_environment;
  base::ScopedTempDir dir;
  ASSERT_TRUE(dir.CreateUniqueTempDir());
  const base::FilePath file = dir.GetPath().AppendASCII("Local State");
  const auto lost = [&file] {
    auto registry = base::MakeRefCounted<PrefRegistrySimple>();
    PrefServiceFactory factory;
    factory.set_user_prefs(base::MakeRefCounted<JsonPrefStore>(file));
    return PrefsLost(*factory.Create(registry));
  };
  EXPECT_TRUE(lost());  // no file
  ASSERT_TRUE(base::WriteFile(file, R"({"lb": {"spaces": []}})"));
  EXPECT_FALSE(lost());
  ASSERT_TRUE(base::WriteFile(file, R"({"lb": {"spa)"));  // cut off
  EXPECT_TRUE(lost());
}

TEST(SyncDataTest, ThePlatformsKinds) {
  TestingPrefServiceSimple local_state;
  RegisterLocalStatePrefs(local_state.registry());
  SetSyncsData(local_state, SyncData::kExtensions, true);
#if BUILDFLAG(IS_ANDROID)
  // Android has no extensions, so their list never syncs there.
  EXPECT_EQ(kSyncData.size(), 6u);
  EXPECT_FALSE(SyncsData(local_state, SyncData::kExtensions));
#else
  EXPECT_EQ(kSyncData.size(), 7u);
  EXPECT_TRUE(SyncsData(local_state, SyncData::kExtensions));
#endif
}

TEST(SyncDataTest, TurningAKindOnOrOffTwiceKeepsOneEntry) {
  TestingPrefServiceSimple local_state;
  RegisterLocalStatePrefs(local_state.registry());
  SetSyncsData(local_state, SyncData::kSettings, false);
  SetSyncsData(local_state, SyncData::kSettings, false);
  EXPECT_EQ(local_state.GetList(kSyncOffPref).size(), 1u);
  SetSyncsData(local_state, SyncData::kSettings, true);
  SetSyncsData(local_state, SyncData::kSettings, true);
  EXPECT_TRUE(SyncsData(local_state, SyncData::kSettings));
  EXPECT_TRUE(local_state.GetList(kSyncOffPref).empty());
}

TEST(SyncDataTest, EachKindHasItsOwnNameAndAndroidsValue) {
  for (SyncData data : kSyncData) {
    EXPECT_FALSE(SyncDataName(data).empty());
    EXPECT_EQ(SyncDataFromValue(static_cast<int>(data)), data);
    for (SyncData other : kSyncData) {
      if (other != data) {
        EXPECT_NE(SyncDataName(data), SyncDataName(other));
      }
    }
  }
  EXPECT_EQ(SyncDataFromValue(0), SyncData::kBookmarks);
  EXPECT_EQ(SyncDataFromValue(3), SyncData::kSettings);
  EXPECT_EQ(SyncDataFromValue(5), SyncData::kHistory);
  EXPECT_EQ(SyncDataFromValue(-1), std::nullopt);
  EXPECT_EQ(SyncDataFromValue(7), std::nullopt);
}

TEST(SyncDataTest, LastSyncedIsKeptUntilCleared) {
  TestingPrefServiceSimple local_state;
  RegisterLocalStatePrefs(local_state.registry());
  EXPECT_TRUE(LastSynced(local_state).is_null());
  const base::Time when = base::Time::FromMillisecondsSinceUnixEpoch(1'780'000'000'000);
  SetLastSynced(local_state, when);
  EXPECT_EQ(LastSynced(local_state), when);
  SetLastSynced(local_state, base::Time());
  EXPECT_TRUE(LastSynced(local_state).is_null());
}

TEST(SyncDataTest, ThisDeviceShowsItsLatestSync) {
  const base::Time when = base::Time::FromMillisecondsSinceUnixEpoch(2'000);
  EXPECT_EQ(ThisDeviceLastSyncedMs(std::nullopt, base::Time()), std::nullopt);
  EXPECT_EQ(ThisDeviceLastSyncedMs(1'000, base::Time()), 1'000);
  EXPECT_EQ(ThisDeviceLastSyncedMs(std::nullopt, when), 2'000);
  EXPECT_EQ(ThisDeviceLastSyncedMs(1'000, when), 2'000);
  EXPECT_EQ(ThisDeviceLastSyncedMs(3'000, when), 3'000);
}

}  // namespace
}  // namespace lb

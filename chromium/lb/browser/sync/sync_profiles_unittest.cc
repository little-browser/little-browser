// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_profiles.h"

#include <string>

#include "components/prefs/testing_pref_service.h"
#include "build/build_config.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/sync/sync_data.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

TEST(SyncProfilesTest, EachProfileGetsOneLastingId) {
  TestingPrefServiceSimple local_state;
  RegisterLocalStatePrefs(local_state.registry());
  const std::string def = SyncProfileId(local_state, "Default");
  const std::string other = SyncProfileId(local_state, "Profile 1");
  EXPECT_EQ(def.size(), 32u);
  EXPECT_NE(def, other);
  EXPECT_EQ(SyncProfileId(local_state, "Default"), def);
  EXPECT_EQ(ProfileDirForSyncId(local_state, other), "Profile 1");
  EXPECT_EQ(ProfileDirForSyncId(local_state, "another device's"), std::nullopt);
}

// A profile takes the group's id, a new one, or none once deleted.
TEST(SyncProfilesTest, AnIdIsSetRenewedAndForgotten) {
  TestingPrefServiceSimple local_state;
  RegisterLocalStatePrefs(local_state.registry());
  const std::string mine = SyncProfileId(local_state, "Default");
  SetSyncProfileId(local_state, "Default", "the group's");
  EXPECT_EQ(SyncProfileId(local_state, "Default"), "the group's");
  EXPECT_EQ(ProfileDirForSyncId(local_state, "the group's"), "Default");
  EXPECT_EQ(ProfileDirForSyncId(local_state, mine), std::nullopt);
  const std::string renewed = NewSyncProfileId(local_state, "Default");
  EXPECT_EQ(renewed.size(), 32u);
  EXPECT_NE(renewed, "the group's");
  EXPECT_EQ(SyncProfileId(local_state, "Default"), renewed);
  ForgetSyncProfileId(local_state, "Default");
  EXPECT_EQ(ProfileDirForSyncId(local_state, renewed), std::nullopt);
  EXPECT_NE(SyncProfileId(local_state, "Default"), renewed);
}

// A profile sync made from another device's was set up there: what sync brings, it doesn't ask.
TEST(SyncProfilesTest, SyncAnswersAMadeProfilesQuestionsWhenWhatTheySetSyncs) {
  TestingPrefServiceSimple local_state;
  RegisterLocalStatePrefs(local_state.registry());
  EXPECT_FALSE(ProfileMadeBySync(local_state, "Profile 1"));
  EXPECT_FALSE(SyncAnswersSearchChoice(local_state, "Profile 1"));
  EXPECT_FALSE(SyncAnswersPasswordManagerChoice(local_state, "Profile 1"));

  MarkProfileMadeBySync(local_state, "Profile 1");
  MarkProfileMadeBySync(local_state, "Profile 1");
  EXPECT_EQ(local_state.GetList(kSyncMadeProfilesPref).size(), 1u);
  EXPECT_TRUE(ProfileMadeBySync(local_state, "Profile 1"));
  EXPECT_TRUE(SyncAnswersSearchChoice(local_state, "Profile 1"));
#if BUILDFLAG(IS_ANDROID)
  // No extensions there: the password manager is still asked.
  EXPECT_FALSE(SyncAnswersPasswordManagerChoice(local_state, "Profile 1"));
#else
  EXPECT_TRUE(SyncAnswersPasswordManagerChoice(local_state, "Profile 1"));
#endif
  // This device's own profiles are asked as before.
  EXPECT_FALSE(SyncAnswersSearchChoice(local_state, "Default"));

  // With the kind off, its answer doesn't come: the question is asked.
  SetSyncsData(local_state, SyncData::kSettings, false);
  SetSyncsData(local_state, SyncData::kExtensions, false);
  EXPECT_FALSE(SyncAnswersSearchChoice(local_state, "Profile 1"));
  EXPECT_FALSE(SyncAnswersPasswordManagerChoice(local_state, "Profile 1"));

  // Deleted, it is forgotten: a later profile in the same directory is this device's.
  ForgetSyncProfileId(local_state, "Profile 1");
  EXPECT_FALSE(ProfileMadeBySync(local_state, "Profile 1"));
}

// Looking an id up makes none: a deleted profile stays without one.
TEST(SyncProfilesTest, FindingAnIdMakesNone) {
  TestingPrefServiceSimple local_state;
  RegisterLocalStatePrefs(local_state.registry());
  EXPECT_EQ(FindSyncProfileId(local_state, "Default"), std::nullopt);
  EXPECT_TRUE(local_state.GetDict(kSyncProfilesPref).empty());
  const std::string id = SyncProfileId(local_state, "Default");
  EXPECT_EQ(FindSyncProfileId(local_state, "Default"), id);
}

// A mirror follows its profile to the group's id once, and knows its old records by it.
TEST(SyncProfilesTest, AScopeTakesItsProfilesNewId) {
  TestingPrefServiceSimple local_state;
  RegisterLocalStatePrefs(local_state.registry());
  SyncScope scope(local_state, "Profile 1");
  const std::string first = scope.id();
  EXPECT_EQ(SyncProfileId(local_state, "Profile 1"), first);
  EXPECT_TRUE(scope.current());
  EXPECT_FALSE(scope.Take());

  SetSyncProfileId(local_state, "Profile 1", "the group's");
  EXPECT_FALSE(scope.current());
  EXPECT_FALSE(scope.gone());
  EXPECT_EQ(scope.id(), first);
  EXPECT_TRUE(scope.Take());
  EXPECT_EQ(scope.id(), "the group's");
  EXPECT_TRUE(scope.current());
  EXPECT_FALSE(scope.Take());
}

// A deleted profile's mirror, which may outlive it, takes no new id: with one, what it had would
// go up again for a profile no device has, and its records would come back here.
TEST(SyncProfilesTest, ADeletedProfilesScopeIsGoneAndMakesNoId) {
  TestingPrefServiceSimple local_state;
  RegisterLocalStatePrefs(local_state.registry());
  SyncScope scope(local_state, "Profile 1");
  const std::string id = scope.id();
  EXPECT_FALSE(scope.gone());
  ForgetSyncProfileId(local_state, "Profile 1");
  EXPECT_TRUE(scope.gone());
  EXPECT_FALSE(scope.current());
  EXPECT_FALSE(scope.Take());
  EXPECT_EQ(scope.id(), id);
  EXPECT_TRUE(local_state.GetDict(kSyncProfilesPref).empty());
}

// A profile that couldn't be made leaves the list, but one sync was making stays: removing it
// would delete it on the devices that have it.
TEST(SyncProfilesTest, AProfileSyncCouldNotMakeStaysListed) {
  TestingPrefServiceSimple local_state;
  RegisterLocalStatePrefs(local_state.registry());
  MarkProfileMadeBySync(local_state, "Profile 1");
  EXPECT_FALSE(DropsProfileNotCreated(local_state, "Profile 1"));
  EXPECT_TRUE(DropsProfileNotCreated(local_state, "Profile 2"));
}

}  // namespace
}  // namespace lb

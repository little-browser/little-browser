// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/spaces/space_store.h"

#include <map>
#include <optional>
#include <set>
#include <string>
#include <vector>

#include "base/test/bind.h"
#include "components/prefs/pref_change_registrar.h"
#include "components/prefs/scoped_user_pref_update.h"
#include "components/prefs/testing_pref_service.h"
#include "chrome/common/chrome_constants.h"
#include "components/sync_preferences/testing_pref_service_syncable.h"
#include "lb/browser/spaces/archive_store.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "testing/gtest/include/gtest/gtest.h"
#include "url/gurl.h"

namespace lb {
namespace {

class SpaceStoreTest : public testing::Test {
 protected:
  SpaceStoreTest() { RegisterLocalStatePrefs(prefs_.registry()); }

  static Space MakeSpace(std::string id, std::string name) {
    Space space;
    space.id = std::move(id);
    space.name = std::move(name);
    space.icon = SpaceIcons()[0];
    space.profile = "Default";
    return space;
  }

  std::vector<std::string> Ids() {
    std::vector<std::string> ids;
    for (const Space& space : ReadSpaces(prefs_, "Default")) {
      ids.push_back(space.id);
    }
    return ids;
  }

  TestingPrefServiceSimple prefs_;
};

TEST_F(SpaceStoreTest, AppendedSpacesReadBackInOrder) {
  EXPECT_TRUE(ReadSpaces(prefs_, "Default").empty());
  AppendSpace(prefs_, MakeSpace("a", "Personal"));
  AppendSpace(prefs_, MakeSpace("b", "Work"));
  const std::vector<Space> spaces = ReadSpaces(prefs_, "Default");
  ASSERT_EQ(spaces.size(), 2u);
  EXPECT_EQ(spaces[0].id, "a");
  EXPECT_EQ(spaces[0].name, "Personal");
  EXPECT_EQ(spaces[1].name, "Work");
}

TEST_F(SpaceStoreTest, MoveSpaceReorders) {
  for (const char* id : {"a", "b", "c", "d"}) {
    AppendSpace(prefs_, MakeSpace(id, id));
  }
  MoveSpace(prefs_, "a", 2);  // down
  EXPECT_EQ(Ids(), (std::vector<std::string>{"b", "c", "a", "d"}));
  MoveSpace(prefs_, "d", 0);  // up, to the front
  EXPECT_EQ(Ids(), (std::vector<std::string>{"d", "b", "c", "a"}));
  MoveSpace(prefs_, "b", 99);  // past the end: last
  EXPECT_EQ(Ids(), (std::vector<std::string>{"d", "c", "a", "b"}));
  MoveSpace(prefs_, "c", 1);  // where it is
  MoveSpace(prefs_, "none", 0);
  EXPECT_EQ(Ids(), (std::vector<std::string>{"d", "c", "a", "b"}));
}

// Entries ReadSpaces skips stay, and don't count in the index.
TEST_F(SpaceStoreTest, MoveSpaceCountsOnlySpaces) {
  AppendSpace(prefs_, MakeSpace("a", "a"));
  ScopedListPrefUpdate(prefs_, kSpacesPref)->Append(base::Value("not a space"));
  AppendSpace(prefs_, MakeSpace("b", "b"));
  AppendSpace(prefs_, MakeSpace("c", "c"));
  MoveSpace(prefs_, "c", 1);
  EXPECT_EQ(Ids(), (std::vector<std::string>{"a", "c", "b"}));
  MoveSpace(prefs_, "a", 2);
  EXPECT_EQ(Ids(), (std::vector<std::string>{"c", "b", "a"}));
  EXPECT_EQ(prefs_.GetList(kSpacesPref).size(), 4u);
}

// A removed space's closing window saves its tabs too late: they aren't kept.
TEST_F(SpaceStoreTest, TabsOfAMissingSpaceAreNotWritten) {
  AppendSpace(prefs_, MakeSpace("a", "a"));
  RemoveSpace(prefs_, "a");
  EXPECT_FALSE(WriteSpaceTabs(prefs_, "a", {{GURL("https://example.org/"), u"Example"}}));
  AddSpaceTabs(prefs_, "a", {{GURL("https://example.org/"), u"Example"}});
  EXPECT_FALSE(WriteSpaceTabs(prefs_, "", {{GURL("https://example.org/"), u"Example"}}));
  EXPECT_TRUE(prefs_.GetDict(kSpaceTabsPref).empty());
}

// An entry with an empty id isn't a space for ReadSpaces, so it doesn't count for MoveSpace either.
TEST_F(SpaceStoreTest, MoveSpaceSkipsEntriesWithAnEmptyId) {
  ScopedListPrefUpdate(prefs_, kSpacesPref)->Append(base::DictValue().Set("id", ""));
  AppendSpace(prefs_, MakeSpace("a", "a"));
  AppendSpace(prefs_, MakeSpace("b", "b"));
  MoveSpace(prefs_, "a", 1);
  EXPECT_EQ(Ids(), (std::vector<std::string>{"b", "a"}));
  MoveSpace(prefs_, "", 1);
  EXPECT_EQ(prefs_.GetList(kSpacesPref)[0].GetDict().FindString("id")->size(), 0u);
}

// Malformed entries (not a dict, no id) are skipped; a space without a profile gets the fallback.
TEST_F(SpaceStoreTest, ReadSkipsMalformedEntriesAndFillsTheProfile) {
  {
    ScopedListPrefUpdate update(prefs_, kSpacesPref);
    update->Append(base::Value("not a space"));
    update->Append(base::DictValue().Set("name", "no id"));
    update->Append(base::DictValue().Set("id", "c").Set("name", "Kept"));
  }
  const std::vector<Space> spaces = ReadSpaces(prefs_, "Profile 2");
  ASSERT_EQ(spaces.size(), 1u);
  EXPECT_EQ(spaces[0].id, "c");
  EXPECT_EQ(spaces[0].profile, "Profile 2");
}

TEST_F(SpaceStoreTest, SetFieldChangesOnlyThatSpace) {
  AppendSpace(prefs_, MakeSpace("a", "Personal"));
  AppendSpace(prefs_, MakeSpace("b", "Work"));
  SetSpaceField(prefs_, "b", "name", base::Value("Office"));
  SetSpaceField(prefs_, "b", "hue", base::Value(120));
  SetSpaceField(prefs_, "missing", "name", base::Value("Nobody"));
  const std::vector<Space> spaces = ReadSpaces(prefs_, "Default");
  EXPECT_EQ(spaces[0].name, "Personal");
  EXPECT_EQ(spaces[1].name, "Office");
  EXPECT_EQ(spaces[1].hue, 120);
}

TEST_F(SpaceStoreTest, RemoveTakesTheSpaceAndItsTabs) {
  AppendSpace(prefs_, MakeSpace("a", "Personal"));
  AppendSpace(prefs_, MakeSpace("b", "Work"));
  WriteSpaceTabs(prefs_, "b", {{GURL("https://example.org/"), u"Example"}});
  RemoveSpace(prefs_, "b");
  EXPECT_EQ(Ids(), std::vector<std::string>{"a"});
  EXPECT_TRUE(ReadSpaceTabs(prefs_, "b").empty());
  EXPECT_FALSE(prefs_.GetDict(kSpaceTabsPref).contains("b"));
}

namespace {

SavedTab WithSyncId(const char* url, const char* sync_id) {
  SavedTab tab{GURL(url), u""};
  tab.custom.sync_id = sync_id;
  return tab;
}

}  // namespace

// What sync closed while no window had the space is taken once, however often sync changed it; a
// tab that came back since isn't closed.
TEST_F(SpaceStoreTest, WhatSyncClosedUnshownIsTakenOnce) {
  AppendSpace(prefs_, MakeSpace("a", "Personal"));
  EXPECT_EQ(TakeSyncedUnshown(prefs_, "a"), std::nullopt);
  const SavedTab one = WithSyncId("https://one.example/", "1");
  const SavedTab two = WithSyncId("https://two.example/", "2");
  const SavedTab three = WithSyncId("https://three.example/", "3");
  WriteSpaceTabs(prefs_, "a", {three});
  NoteSyncedUnshown(prefs_, "a", {one, two, three, {GURL("https://no-id.example/"), u""}});
  WriteSpaceTabs(prefs_, "a", {two});
  NoteSyncedUnshown(prefs_, "a", {three});
  EXPECT_EQ(TakeSyncedUnshown(prefs_, "a"), (std::set<std::string>{"1", "3"}));
  EXPECT_EQ(TakeSyncedUnshown(prefs_, "a"), std::nullopt);
  // A change that closed nothing (a tab added, or moved) is one to show too.
  NoteSyncedUnshown(prefs_, "a", {});
  EXPECT_EQ(TakeSyncedUnshown(prefs_, "a"), std::set<std::string>());
}

TEST_F(SpaceStoreTest, WindowTabsAreKeptByChromiumsTabId) {
  AppendSpace(prefs_, MakeSpace("a", "Personal"));
  WriteWindowTabs(prefs_, "missing", {{1, "x"}});
  EXPECT_TRUE(ReadWindowTabs(prefs_, "missing").empty());
  const std::map<int, std::string> tabs = {{7, "seven"}, {12, "twelve"}};
  WriteWindowTabs(prefs_, "a", tabs);
  EXPECT_EQ(ReadWindowTabs(prefs_, "a"), tabs);
  WriteWindowTabs(prefs_, "a", {{12, "twelve"}});
  EXPECT_EQ(ReadWindowTabs(prefs_, "a"), (std::map<int, std::string>{{12, "twelve"}}));
}

// Both follow a space that takes another id, and go with one that is removed.
TEST_F(SpaceStoreTest, WhatWindowsNeedOfASpaceFollowsIt) {
  AppendSpace(prefs_, MakeSpace("a", "Personal"));
  NoteSyncedUnshown(prefs_, "a", {WithSyncId("https://one.example/", "1")});
  WriteWindowTabs(prefs_, "a", {{7, "seven"}});
  ASSERT_TRUE(RenameSpace(prefs_, "a", "g"));
  EXPECT_TRUE(ReadWindowTabs(prefs_, "a").empty());
  EXPECT_EQ(ReadWindowTabs(prefs_, "g").size(), 1u);
  EXPECT_TRUE(prefs_.GetDict(kSyncedUnshownPref).contains("g"));
  RemoveSpace(prefs_, "g");
  EXPECT_TRUE(prefs_.GetDict(kSyncedUnshownPref).empty());
  EXPECT_TRUE(prefs_.GetDict(kWindowTabsPref).empty());
}

TEST_F(SpaceStoreTest, RenameGivesTheSpaceAndItsTabsTheNewId) {
  AppendSpace(prefs_, MakeSpace("a", "Personal"));
  AppendSpace(prefs_, MakeSpace("b", "Work"));
  AppendSpace(prefs_, MakeSpace("c", "Games"));
  WriteSpaceTabs(prefs_, "b", {{GURL("https://example.org/"), u"Example"}});
  EXPECT_TRUE(RenameSpace(prefs_, "b", "g"));
  EXPECT_EQ(Ids(), (std::vector<std::string>{"a", "g", "c"}));
  EXPECT_EQ(ReadSpaces(prefs_, "")[1].name, "Work");
  ASSERT_EQ(ReadSpaceTabs(prefs_, "g").size(), 1u);
  EXPECT_FALSE(prefs_.GetDict(kSpaceTabsPref).contains("b"));
  // One without saved tabs is renamed too.
  EXPECT_TRUE(RenameSpace(prefs_, "c", "h"));
  EXPECT_EQ(Ids(), (std::vector<std::string>{"a", "g", "h"}));
}

TEST_F(SpaceStoreTest, RenameTakesTheSpacesArchivedTabsAlong) {
  // Archived tabs of the old id would never sync, drop out of search and restore elsewhere.
  AppendSpace(prefs_, MakeSpace("a", "Personal"));
  AppendSpace(prefs_, MakeSpace("b", "Work"));
  const base::Time now = base::Time::Now();
  ArchivedTab of_b;
  of_b.id = "t1";
  of_b.url = GURL("https://b.example/");
  of_b.space = "b";
  of_b.archived = now;
  ArchivedTab of_a = of_b;
  of_a.id = "t2";
  of_a.space = "a";
  AddToArchive(prefs_, {of_b, of_a}, now);
  ASSERT_TRUE(RenameSpace(prefs_, "b", "g"));
  const std::vector<ArchivedTab> archive = ReadArchive(prefs_, now);
  ASSERT_EQ(archive.size(), 2u);
  for (const ArchivedTab& tab : archive) {
    EXPECT_EQ(tab.space, tab.id == "t1" ? "g" : "a") << tab.id;
  }
}

TEST_F(SpaceStoreTest, AProfilesLastActiveSpaceFollowsARename) {
  sync_preferences::TestingPrefServiceSyncable profile_prefs;
  RegisterProfilePrefs(profile_prefs.registry());
  profile_prefs.SetString(kActiveSpacePref, "b");
  EXPECT_FALSE(FollowRenamedSpace(profile_prefs, "a", "g"));
  EXPECT_EQ(profile_prefs.GetString(kActiveSpacePref), "b");
  EXPECT_FALSE(FollowRenamedSpace(profile_prefs, "b", ""));
  EXPECT_TRUE(FollowRenamedSpace(profile_prefs, "b", "g"));
  EXPECT_EQ(profile_prefs.GetString(kActiveSpacePref), "g");
}

TEST_F(SpaceStoreTest, ASpaceSavedWithoutAProfileIsTheFirstProfilesForSync) {
  // Sync must neither skip nor remove it: it is shown as the first profile's everywhere.
  AppendSpace(prefs_, MakeSpace("a", "Personal"));
  ScopedListPrefUpdate(prefs_, kSpacesPref)->Append(
      base::DictValue().Set("id", "b").Set("name", "Old").Set("icon", SpaceIcons()[0]));
  const std::vector<Space> spaces = ReadSpacesWithProfiles(prefs_);
  ASSERT_EQ(spaces.size(), 2u);
  EXPECT_EQ(spaces[1].id, "b");
  EXPECT_EQ(spaces[1].profile, chrome::kInitialProfile);
}

TEST_F(SpaceStoreTest, RenameNeedsTheSpaceAndAFreeId) {
  AppendSpace(prefs_, MakeSpace("a", "Personal"));
  AppendSpace(prefs_, MakeSpace("b", "Work"));
  EXPECT_FALSE(RenameSpace(prefs_, "missing", "g"));
  EXPECT_FALSE(RenameSpace(prefs_, "a", "b"));
  EXPECT_FALSE(RenameSpace(prefs_, "a", ""));
  EXPECT_EQ(Ids(), (std::vector<std::string>{"a", "b"}));
}

TEST_F(SpaceStoreTest, RemoveSpacesOfProfileTakesOnlyItsSpaces) {
  AppendSpace(prefs_, MakeSpace("a", "Personal"));
  Space work = MakeSpace("b", "Work");
  work.profile = "Profile 1";
  AppendSpace(prefs_, work);
  work.id = "c";
  AppendSpace(prefs_, work);
  WriteSpaceTabs(prefs_, "c", {{GURL("https://example.org/"), u"Example"}});
  RemoveSpacesOfProfile(prefs_, "Profile 1");
  EXPECT_EQ(Ids(), std::vector<std::string>{"a"});
  EXPECT_FALSE(prefs_.GetDict(kSpaceTabsPref).contains("c"));
  RemoveSpacesOfProfile(prefs_, "Default");
  EXPECT_TRUE(Ids().empty());
}

TEST_F(SpaceStoreTest, ADeletedProfileTakesItsArchivedTabs) {
  auto add_space = [&](const std::string& id, const std::string& profile) {
    Space space = MakeSpace(id, id);
    space.profile = profile;
    AppendSpace(prefs_, space);
  };
  add_space("a", "Default");
  add_space("a2", "Default");
  add_space("b", "Profile 1");
  add_space("c", "Profile 1");
  add_space("moved", "Profile 1");
  const base::Time now = base::Time::Now();
  auto archive = [&](const std::string& space, const std::string& profile = "") {
    ArchivedTab tab;
    tab.profile = profile;
    tab.id = "of " + space;
    tab.url = GURL("https://" + space + ".example/");
    tab.space = space;
    tab.archived = now;
    AddToArchive(prefs_, {tab}, now);
  };
  for (const char* space : {"a", "a2", "b", "c", "unknown"}) {
    archive(space);
  }
  // Archived in, or synced by, the profile its space was in then.
  archive("moved", "Profile 1");
  auto archived = [&] {
    std::set<std::string> ids;
    for (const ArchivedTab& tab : ReadArchive(prefs_, now)) {
      ids.insert(tab.id);
    }
    return ids;
  };
  SetSpaceField(prefs_, "moved", "profile", base::Value("Default"));
  // A deleted space's archived tabs stay, as its profile's at the time.
  RemoveSpace(prefs_, "a2");
  RemoveSpace(prefs_, "c");
  RemoveSpace(prefs_, "moved");
  EXPECT_EQ(archived().size(), 6u);

  RemoveSpacesOfProfile(prefs_, "Profile 1");
  EXPECT_EQ(Ids(), std::vector<std::string>{"a"});
  // The other profile's stay, also of a space it had at the end, and one whose profile nothing
  // tells.
  EXPECT_EQ(archived(), (std::set<std::string>{"of a", "of a2", "of moved", "of unknown"}));
}

TEST_F(SpaceStoreTest, ASpaceSavedWithoutAProfileGoesWithTheFirst) {
  prefs_.SetList(kSpacesPref, base::ListValue().Append(
                                  base::DictValue().Set("id", "old").Set("name", "Old")));
  ASSERT_EQ(Ids(), std::vector<std::string>{"old"});
  RemoveSpacesOfProfile(prefs_, "Profile 1");
  EXPECT_EQ(Ids(), std::vector<std::string>{"old"});
  RemoveSpacesOfProfile(prefs_, "Default");
  EXPECT_TRUE(Ids().empty());
}

TEST_F(SpaceStoreTest, WhoHearsOfADeletedSpacesArchivedTabsFindsItGone) {
  AppendSpace(prefs_, MakeSpace("a", "Personal"));
  ArchivedTab tab;
  tab.id = "t";
  tab.url = GURL("https://a.example/");
  tab.space = "a";
  tab.archived = base::Time::Now();
  AddToArchive(prefs_, {tab}, tab.archived);
  std::vector<std::string> then = {"not heard"};
  PrefChangeRegistrar registrar;
  registrar.Init(&prefs_);
  registrar.Add(kArchivePref, base::BindLambdaForTesting([&] { then = Ids(); }));
  RemoveSpace(prefs_, "a");
  EXPECT_TRUE(then.empty());
}

TEST_F(SpaceStoreTest, TabsRoundTripPerSpace) {
  SavedTab pinned{GURL("https://mail.example/"), u"Mail", /*pinned=*/true};
  SavedTab today{GURL("https://news.example/"), u"News"};
  today.active = true;
  AppendSpace(prefs_, MakeSpace("a", "a"));
  AppendSpace(prefs_, MakeSpace("b", "b"));
  WriteSpaceTabs(prefs_, "a", {pinned, today});
  WriteSpaceTabs(prefs_, "b", {today});
  const std::vector<SavedTab> a = ReadSpaceTabs(prefs_, "a");
  ASSERT_EQ(a.size(), 2u);
  EXPECT_EQ(a[0].url, pinned.url);
  EXPECT_TRUE(a[0].pinned);
  EXPECT_TRUE(a[1].active);
  EXPECT_EQ(ReadSpaceTabs(prefs_, "b").size(), 1u);
  EXPECT_TRUE(ReadSpaceTabs(prefs_, "none").empty());
}

// Writing the list a space already has changes nothing, so Local State's observers stay asleep.
TEST_F(SpaceStoreTest, AnUnchangedListIsNotWrittenAgain) {
  const std::vector<SavedTab> tabs = {{GURL("https://example.org/"), u"Example"}};
  int changes = 0;
  PrefChangeRegistrar registrar;
  registrar.Init(&prefs_);
  AppendSpace(prefs_, MakeSpace("a", "a"));
  registrar.Add(kSpaceTabsPref, base::BindRepeating([](int* n) { ++*n; }, &changes));
  EXPECT_TRUE(WriteSpaceTabs(prefs_, "a", tabs));
  EXPECT_FALSE(WriteSpaceTabs(prefs_, "a", tabs));
  EXPECT_EQ(changes, 1);
  EXPECT_TRUE(WriteSpaceTabs(prefs_, "a", {}));
  EXPECT_EQ(changes, 2);
}

// Added tabs go where MergeSavedTabs puts them: pinned after the pinned, the rest at the end.
TEST_F(SpaceStoreTest, AddedTabsMergeIntoTheSavedOnes) {
  AppendSpace(prefs_, MakeSpace("a", "a"));
  AppendSpace(prefs_, MakeSpace("empty", "empty"));
  WriteSpaceTabs(prefs_, "a", {{GURL("https://pinned.example/"), u"P", true},
                               {GURL("https://today.example/"), u"T"}});
  AddSpaceTabs(prefs_, "a", {{GURL("https://new-pinned.example/"), u"NP", true},
                             {GURL("https://new-today.example/"), u"NT"}});
  std::vector<std::string> hosts;
  for (const SavedTab& tab : ReadSpaceTabs(prefs_, "a")) {
    hosts.emplace_back(tab.url.host());
  }
  EXPECT_EQ(hosts, (std::vector<std::string>{"pinned.example", "new-pinned.example",
                                              "today.example", "new-today.example"}));
  AddSpaceTabs(prefs_, "empty", {{GURL("https://only.example/"), u"O"}});
  EXPECT_EQ(ReadSpaceTabs(prefs_, "empty").size(), 1u);
}

// Tabs moved into a space go after their kind, and the first of them is the one it opens on.
TEST_F(SpaceStoreTest, MovedTabsGoAfterTheirKindAndTheFirstIsShown) {
  AppendSpace(prefs_, MakeSpace("a", "a"));
  WriteSpaceTabs(prefs_, "a", {{GURL("https://pinned.example/"), u"P", true},
                               {GURL("https://today.example/"), u"T", false, /*active=*/true}});
  MoveIntoSpaceTabs(prefs_, "a", {{GURL("https://moved.example/"), u"M"},
                                  {GURL("https://moved-pinned.example/"), u"MP", true}});
  const std::vector<SavedTab> tabs = ReadSpaceTabs(prefs_, "a");
  std::vector<std::string> hosts;
  for (const SavedTab& tab : tabs) {
    hosts.emplace_back(tab.url.host());
  }
  EXPECT_EQ(hosts, (std::vector<std::string>{"pinned.example", "moved-pinned.example",
                                              "today.example", "moved.example"}));
  EXPECT_EQ(ActiveSavedTab(tabs), 3u);
  EXPECT_FALSE(tabs[2].active);
}

}  // namespace
}  // namespace lb

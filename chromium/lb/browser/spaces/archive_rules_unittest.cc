// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/spaces/archive_rules.h"

#include <string>
#include <vector>

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

Space SpaceOf(const std::string& id, const std::string& profile) {
  Space space;
  space.id = id;
  space.name = id;
  space.profile = profile;
  return space;
}

ArchivedTab TabIn(const std::string& id, const std::string& space) {
  ArchivedTab tab;
  tab.id = id;
  tab.space = space;
  return tab;
}

std::vector<std::string> Ids(const std::vector<ArchivedTab>& tabs) {
  std::vector<std::string> ids;
  for (const ArchivedTab& tab : tabs) {
    ids.push_back(tab.id);
  }
  return ids;
}

std::vector<Space> Spaces() {
  return {SpaceOf("home", "Default"), SpaceOf("work", "Profile 1"), SpaceOf("play", "Default")};
}

TEST(ArchiveRulesTest, ListsOnlyItsOwnProfilesSpaces) {
  EXPECT_TRUE(ListsArchivedTab(TabIn("a", "home"), Spaces(), "Default"));
  EXPECT_TRUE(ListsArchivedTab(TabIn("a", "play"), Spaces(), "Default"));
  // Another profile's tab would restore into this profile's window: it isn't listed here.
  EXPECT_FALSE(ListsArchivedTab(TabIn("a", "work"), Spaces(), "Default"));
  EXPECT_TRUE(ListsArchivedTab(TabIn("a", "work"), Spaces(), "Profile 1"));
  EXPECT_FALSE(ListsArchivedTab(TabIn("a", "home"), Spaces(), "Profile 1"));
}

TEST(ArchiveRulesTest, ADeletedSpacesTabIsListedInItsProfileAlone) {
  ArchivedTab tab = TabIn("a", "gone");
  tab.profile = "Profile 1";
  EXPECT_TRUE(ListsArchivedTab(tab, Spaces(), "Profile 1"));
  EXPECT_FALSE(ListsArchivedTab(tab, Spaces(), "Default"));
  EXPECT_FALSE(ListsArchivedTab(tab, {}, "Default"));
  // While its space is here, only that counts.
  tab.space = "home";
  EXPECT_TRUE(ListsArchivedTab(tab, Spaces(), "Default"));
  EXPECT_FALSE(ListsArchivedTab(tab, Spaces(), "Profile 1"));
}

TEST(ArchiveRulesTest, RecordsTakeATabUnlessItIsAnotherProfiles) {
  EXPECT_TRUE(TakesSyncedTab(TabIn("a", "work"), {}, Spaces(), "Profile 1"));
  EXPECT_FALSE(TakesSyncedTab(TabIn("a", "work"), {}, Spaces(), "Default"));
  const ArchivedTab gone = TabIn("a", "gone");
  ArchivedTab here = gone;
  EXPECT_TRUE(TakesSyncedTab(gone, {}, Spaces(), "Default"));
  EXPECT_TRUE(TakesSyncedTab(gone, {here}, Spaces(), "Default"));
  here.profile = "Profile 1";
  EXPECT_TRUE(TakesSyncedTab(gone, {here}, Spaces(), "Profile 1"));
  EXPECT_FALSE(TakesSyncedTab(gone, {here}, Spaces(), "Default"));
}

TEST(ArchiveRulesTest, ATabWhoseProfileNothingTellsIsListedInEveryProfile) {
  EXPECT_TRUE(ListsArchivedTab(TabIn("a", "gone"), Spaces(), "Default"));
  EXPECT_TRUE(ListsArchivedTab(TabIn("a", "gone"), Spaces(), "Profile 1"));
  EXPECT_TRUE(ListsArchivedTab(TabIn("a", "gone"), {}, "Default"));
}

TEST(ArchiveRulesTest, ArchiveOfProfileKeepsTheOrder) {
  const std::vector<ArchivedTab> archive = {TabIn("1", "home"), TabIn("2", "work"),
                                            TabIn("3", "gone"), TabIn("4", "play"),
                                            TabIn("5", "work")};
  EXPECT_EQ(Ids(ArchiveOfProfile(archive, Spaces(), "Default")),
            (std::vector<std::string>{"1", "3", "4"}));
  EXPECT_EQ(Ids(ArchiveOfProfile(archive, Spaces(), "Profile 1")),
            (std::vector<std::string>{"2", "3", "5"}));
  EXPECT_TRUE(ArchiveOfProfile({}, Spaces(), "Default").empty());
}

TEST(ArchiveRulesTest, AnArchivedTabIsItsSpacesProfiles) {
  ArchivedTab tab = TabIn("a", "work");
  EXPECT_TRUE(IsArchivedTabOf(tab, Spaces(), "Profile 1"));
  EXPECT_FALSE(IsArchivedTabOf(tab, Spaces(), "Default"));
  // The space moved to another profile since: where it is now counts.
  tab.profile = "Default";
  EXPECT_TRUE(IsArchivedTabOf(tab, Spaces(), "Profile 1"));
  EXPECT_FALSE(IsArchivedTabOf(tab, Spaces(), "Default"));
}

TEST(ArchiveRulesTest, OnceItsSpaceIsGoneItIsTheProfilesItWasKeptWith) {
  ArchivedTab tab = TabIn("a", "gone");
  tab.profile = "Profile 1";
  EXPECT_TRUE(IsArchivedTabOf(tab, Spaces(), "Profile 1"));
  EXPECT_FALSE(IsArchivedTabOf(tab, Spaces(), "Default"));
  // An older version kept none: it is nobody's, not everybody's.
  tab.profile.clear();
  EXPECT_FALSE(IsArchivedTabOf(tab, Spaces(), "Profile 1"));
  EXPECT_FALSE(IsArchivedTabOf(tab, Spaces(), ""));
}

TEST(ArchiveRulesTest, AnUnusedTabIsNotInUse) {
  EXPECT_FALSE(TodayTabInUse({}));
}

TEST(ArchiveRulesTest, ShownSplitOrAudibleTabsAreInUse) {
  EXPECT_TRUE(TodayTabInUse({.shown = true}));
  EXPECT_TRUE(TodayTabInUse({.in_shown_split = true}));
  EXPECT_TRUE(TodayTabInUse({.audible = true}));
}

TEST(ArchiveRulesTest, APageThatMayAskBeforeLeavingStays) {
  // Closing it could ask "Leave site?" at every pass, and keep it open while it is archived.
  EXPECT_TRUE(TodayTabInUse({.asks_before_leaving = true}));
}

}  // namespace
}  // namespace lb

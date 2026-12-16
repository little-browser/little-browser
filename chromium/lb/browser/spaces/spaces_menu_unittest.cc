// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/spaces/spaces_menu.h"

#include "testing/gtest/include/gtest/gtest.h"
#include "url/gurl.h"

namespace lb {
namespace {

using Kind = SpacesMenuEntry::Kind;

Space MakeSpace(std::string name,
                std::string icon,
                std::string profile = "Default",
                std::u16string profile_name = u"Personal") {
  Space space;
  space.id = name;
  space.name = std::move(name);
  space.icon = std::move(icon);
  space.profile = std::move(profile);
  space.profile_name = std::move(profile_name);
  return space;
}

TEST(SpacesMenuTest, EverySpaceThenArchivedTabsNewAndManage) {
  const std::vector<SpacesMenuEntry> entries =
      SpacesMenuEntries({MakeSpace("Personal", "🏠"), MakeSpace("Work", "💼")}, 1, false);
  ASSERT_EQ(entries.size(), 6u);
  EXPECT_EQ(entries[0], (SpacesMenuEntry{Kind::kSpace, "Personal", u"🏠  Personal", false, 1}));
  EXPECT_EQ(entries[1], (SpacesMenuEntry{Kind::kSpace, "Work", u"💼  Work", true, 2}));
  EXPECT_EQ(entries[2].kind, Kind::kSeparator);
  EXPECT_EQ(entries[3].kind, Kind::kArchivedTabs);
  EXPECT_EQ(entries[3].label, u"Archived Tabs…");
  EXPECT_EQ(entries[4].kind, Kind::kNewSpace);
  EXPECT_EQ(entries[4].label, u"New Space…");
  EXPECT_EQ(entries[5].kind, Kind::kManageSpaces);
  EXPECT_EQ(entries[5].label, u"Manage Spaces…");
}

TEST(SpacesMenuTest, AnotherProfilesSpaceNamesItsProfile) {
  const std::vector<SpacesMenuEntry> entries = SpacesMenuEntries(
      {MakeSpace("Personal", "🏠"), MakeSpace("Clients", "📁", "Profile 1", u"Work")}, 0, false);
  EXPECT_EQ(entries[0].label, u"🏠  Personal");
  EXPECT_EQ(entries[1].label, u"📁  Clients (Work)");
}

// Move Tab to Space ▸ names a space as the Spaces menu does, its profile too.
TEST(SpacesMenuTest, ASpacesLabelNamesItsProfileOutsideTheDefault) {
  EXPECT_EQ(SpaceMenuLabel(MakeSpace("Personal", "🏠")), u"🏠  Personal");
  EXPECT_EQ(SpaceMenuLabel(MakeSpace("Clients", "📁", "Profile 1", u"Work")),
            u"📁  Clients (Work)");
  // A profile whose name isn't known yet adds nothing.
  EXPECT_EQ(SpaceMenuLabel(MakeSpace("Clients", "📁", "Profile 1", u"")), u"📁  Clients");
}

TEST(SpacesMenuTest, OnlyTheFirstNineHaveKeys) {
  std::vector<Space> spaces;
  for (int i = 0; i < 11; ++i) {
    spaces.push_back(MakeSpace("S" + std::to_string(i), "•"));
  }
  const std::vector<SpacesMenuEntry> entries = SpacesMenuEntries(spaces, 10, false);
  EXPECT_EQ(entries[0].number, 1);
  EXPECT_EQ(entries[8].number, 9);
  EXPECT_EQ(entries[9].number, 0);
  EXPECT_EQ(entries[10].number, 0);
  EXPECT_TRUE(entries[10].checked);
}

TEST(SpacesMenuTest, APrivateWindowHasItsSpaceAlone) {
  const std::vector<SpacesMenuEntry> entries =
      SpacesMenuEntries({MakeSpace("Private", "🕶️", "", u"")}, 0, true);
  ASSERT_EQ(entries.size(), 1u);
  EXPECT_TRUE(entries[0].checked);
}

TEST(SpacesMenuTest, ANewSpaceStartsOnTheWelcomePage) {
  const std::vector<SavedTab> tabs = NewSpaceTabs();
  ASSERT_EQ(tabs.size(), 1u);
  EXPECT_EQ(tabs[0].url, GURL("chrome://welcome/"));
  EXPECT_TRUE(tabs[0].active);
  EXPECT_FALSE(tabs[0].pinned);
  // An import may still fill it, and New Space may reuse it.
  EXPECT_TRUE(AreUntouchedTabs(tabs));
}

// A menu stays open while the spaces may change (a profile's spaces go as it is deleted): the
// chosen one is found by its id.
TEST(SpacesMenuTest, TheChosenSpaceIsFoundByItsId) {
  const std::vector<Space> before = {MakeSpace("Personal", "🏠"), MakeSpace("Work", "💼"),
                                     MakeSpace("Home", "🏡")};
  const std::vector<SpacesMenuEntry> entries = SpacesMenuEntries(before, 0, false);
  const std::vector<Space> after = {before[0], before[2]};
  EXPECT_EQ(SpaceIndex(after, entries[2].space), 1u);
  EXPECT_EQ(SpaceIndex(after, entries[1].space), std::nullopt);
  EXPECT_EQ(SpaceIndex(after, ""), std::nullopt);
}

}  // namespace
}  // namespace lb

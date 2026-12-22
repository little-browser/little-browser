// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/spaces/archive_store.h"

#include <string>
#include <vector>

#include "base/strings/utf_string_conversions.h"
#include "base/test/bind.h"
#include "components/prefs/pref_change_registrar.h"
#include "components/prefs/testing_pref_service.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/spaces/space_store.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

class ArchiveStoreTest : public testing::Test {
 protected:
  ArchiveStoreTest() {
    RegisterLocalStatePrefs(prefs_.registry());
    Space space;
    space.id = "s";
    space.name = "Personal";
    space.icon = SpaceIcons()[0];
    space.profile = "Default";
    AppendSpace(prefs_, space);
  }

  static ArchivedTab Archived(std::string id, base::Time at, std::string group = "") {
    ArchivedTab tab;
    tab.id = id;
    tab.url = GURL("https://" + id + ".example/");
    tab.title = base::UTF8ToUTF16(id);
    tab.space = "s";
    tab.group_id = group;
    tab.group_title = group.empty() ? u"" : u"Trip";
    tab.group_color = group.empty() ? 0 : 3;
    tab.archived = at;
    return tab;
  }

  std::vector<std::string> Ids(base::Time now) {
    std::vector<std::string> ids;
    for (const ArchivedTab& tab : ReadArchive(prefs_, now)) {
      ids.push_back(tab.id);
    }
    return ids;
  }

  static SavedTab Today(std::string url, base::Time used, std::string group = "") {
    SavedTab tab;
    tab.url = GURL(url);
    tab.title = u"T";
    tab.last_used = used;
    tab.group_id = group;
    return tab;
  }

  const base::Time now_ = base::Time::FromMillisecondsSinceUnixEpoch(1'800'000'000'000);
  TestingPrefServiceSimple prefs_;
};

TEST_F(ArchiveStoreTest, TheSettingIsAWeekUntilChanged) {
  EXPECT_EQ(GetAutoArchive(prefs_), AutoArchive::kWeek);
  SetAutoArchive(prefs_, AutoArchive::kNever);
  EXPECT_EQ(GetAutoArchive(prefs_), AutoArchive::kNever);
  // A value this version doesn't know is the default.
  prefs_.SetInteger(kAutoArchivePref, 9);
  EXPECT_EQ(GetAutoArchive(prefs_), AutoArchive::kWeek);
}

TEST_F(ArchiveStoreTest, TheQuestionIsAskedOnceOnANewInstall) {
  EXPECT_TRUE(ShouldAskAutoArchive(prefs_, /*off_the_record=*/false));
  MarkAutoArchiveAsked(prefs_);
  EXPECT_FALSE(ShouldAskAutoArchive(prefs_, /*off_the_record=*/false));
  // Asking leaves the setting as it was until the user picks one.
  EXPECT_EQ(GetAutoArchive(prefs_), AutoArchive::kWeek);
}

TEST_F(ArchiveStoreTest, TheQuestionIsAskedAfterTheUpdateThatBringsIt) {
  // A browser set up before auto-archive existed: its spaces (the fixture's) and saved tabs and
  // its filter lists are there, the question was never recorded. It is asked as on a new install.
  SavedTab saved;
  saved.url = GURL("https://a.example/");
  AddSpaceTabs(prefs_, "s", {saved});
  prefs_.SetTime(kFilterListsUpdatedPref, base::Time::Now());
  EXPECT_TRUE(ShouldAskAutoArchive(prefs_, /*off_the_record=*/false));
}

TEST_F(ArchiveStoreTest, TheQuestionIsNotAskedInAPrivateWindow) {
  EXPECT_FALSE(ShouldAskAutoArchive(prefs_, /*off_the_record=*/true));
  // ...and isn't recorded there, so the next normal window asks it.
  EXPECT_TRUE(ShouldAskAutoArchive(prefs_, /*off_the_record=*/false));
}

TEST_F(ArchiveStoreTest, AddedTabsGoOnTopAndRoundTripEveryField) {
  ArchivedTab named = Archived("a", now_ - base::Days(1));
  named.name = u"Mine";
  named.profile = "Profile 1";
  AddToArchive(prefs_, {named}, now_);
  AddToArchive(prefs_, {Archived("b", now_, "g"), Archived("c", now_, "g")}, now_);
  EXPECT_EQ(Ids(now_), (std::vector<std::string>{"b", "c", "a"}));
  const std::vector<ArchivedTab> archive = ReadArchive(prefs_, now_);
  EXPECT_EQ(archive[2].name, u"Mine");
  EXPECT_EQ(archive[2].DisplayTitle(), u"Mine");
  EXPECT_EQ(archive[2].profile, "Profile 1");
  EXPECT_EQ(archive[0].profile, "");
  EXPECT_EQ(archive[0].DisplayTitle(), u"b");
  EXPECT_EQ(archive[0].group_id, "g");
  EXPECT_EQ(archive[0].group_title, u"Trip");
  EXPECT_EQ(archive[0].group_color, 3);
  EXPECT_EQ(archive[0].archived, now_);
  EXPECT_EQ(archive[2].url, GURL("https://a.example/"));
}

TEST_F(ArchiveStoreTest, ATabArchivedAgainIsListedOnce) {
  AddToArchive(prefs_, {Archived("a", now_ - base::Days(2))}, now_);
  AddToArchive(prefs_, {Archived("a", now_)}, now_);
  const std::vector<ArchivedTab> archive = ReadArchive(prefs_, now_);
  ASSERT_EQ(archive.size(), 1u);
  EXPECT_EQ(archive[0].archived, now_);
}

TEST_F(ArchiveStoreTest, TheArchiveKeepsThirtyDays) {
  AddToArchive(prefs_, {Archived("old", now_ - base::Days(31)), Archived("new", now_ - base::Days(29))},
               now_ - base::Days(1));
  EXPECT_EQ(Ids(now_), (std::vector<std::string>{"new"}));
  // Adding drops what is no longer kept.
  AddToArchive(prefs_, {Archived("x", now_)}, now_);
  EXPECT_EQ(prefs_.GetList(kArchivePref).size(), 2u);
}

TEST_F(ArchiveStoreTest, RemovingAndClearing) {
  AddToArchive(prefs_, {Archived("a", now_), Archived("b", now_), Archived("c", now_)}, now_);
  RemoveFromArchive(prefs_, {"a", "c", "missing"});
  EXPECT_EQ(Ids(now_), (std::vector<std::string>{"b"}));
  ClearArchive(prefs_);
  EXPECT_TRUE(Ids(now_).empty());
}

TEST_F(ArchiveStoreTest, WriteArchiveReplacesItWhole) {
  AddToArchive(prefs_, {Archived("a", now_)}, now_);
  WriteArchive(prefs_, {Archived("b", now_ - base::Days(1)), Archived("c", now_)});
  EXPECT_EQ(Ids(now_), (std::vector<std::string>{"c", "b"}));
}

TEST_F(ArchiveStoreTest, ARowIsATabOrAGroupArchivedTogether) {
  const std::vector<ArchivedTab> archive = {Archived("a", now_), Archived("g1", now_, "g"),
                                            Archived("g2", now_, "g"),
                                            Archived("b", now_ - base::Days(3))};
  const std::vector<ArchiveRow> rows = ArchiveRows(archive, now_);
  ASSERT_EQ(rows.size(), 3u);
  EXPECT_EQ(rows[0].tabs, (std::vector<size_t>{0}));
  EXPECT_EQ(rows[1].tabs, (std::vector<size_t>{1, 2}));
  EXPECT_EQ(rows[2].tabs, (std::vector<size_t>{3}));
  EXPECT_EQ(rows[0].days_ago, 0);
  // Three days, give or take a day for where midnight falls in the local time zone.
  EXPECT_GE(rows[2].days_ago, 2);
  EXPECT_LE(rows[2].days_ago, 4);
}

TEST_F(ArchiveStoreTest, TodayTabsGoAfterTheSettingAndGroupsGoWhole) {
  const std::vector<TodayTabUse> tabs = {{"", now_ - base::Days(8), false},
                                         {"", now_ - base::Days(8), true},
                                         {"", base::Time(), false},
                                         {"g", now_ - base::Days(8), false},
                                         {"g", now_ - base::Days(2), false}};
  EXPECT_EQ(TodayTabsToArchive(tabs, now_, AutoArchive::kWeek),
            (std::vector<bool>{true, false, false, false, false}));
  EXPECT_EQ(TodayTabsToArchive(tabs, now_, AutoArchive::kDay),
            (std::vector<bool>{true, false, false, true, true}));
  EXPECT_EQ(TodayTabsToArchive(tabs, now_, AutoArchive::kNever),
            (std::vector<bool>(5, false)));
}

TEST_F(ArchiveStoreTest, ArchiveNowTakesEveryTabNotInUseAndGroupsWhole) {
  const std::vector<TodayTabUse> tabs = {{"", now_, false},
                                         {"", now_, true},
                                         {"", base::Time(), false},
                                         {"g", now_, false},
                                         {"g", now_, true},
                                         {"h", now_, false}};
  EXPECT_EQ(TodayTabsToArchiveNow(tabs),
            (std::vector<bool>{true, false, true, false, false, true}));
}

TEST_F(ArchiveStoreTest, ATabArchivesWithItsIdAndComesBackUnderANewOne) {
  SavedTab tab = Today("https://a.example/", now_, "g");
  tab.custom.name = u"Mine";
  tab.custom.sync_id = "id1";
  tab.group_title = u"Trip";
  tab.group_color = 2;
  const ArchivedTab archived = ArchivedTabOf(tab, "s", "Profile 1", now_);
  EXPECT_EQ(archived.id, "id1");
  EXPECT_EQ(archived.space, "s");
  EXPECT_EQ(archived.profile, "Profile 1");
  EXPECT_EQ(archived.name, u"Mine");
  EXPECT_EQ(archived.group_title, u"Trip");
  EXPECT_EQ(archived.archived, now_);
  const SavedTab back = RestoredTabOf(archived);
  EXPECT_EQ(back.url, tab.url);
  // Its record was deleted as it was archived: it comes back as a new tab, with a new id and a
  // new group id.
  EXPECT_EQ(back.custom.sync_id.size(), 36u);
  EXPECT_NE(back.custom.sync_id, "id1");
  EXPECT_EQ(back.custom.name, u"Mine");
  EXPECT_FALSE(back.group_id.empty());
  EXPECT_NE(back.group_id, "g");
  EXPECT_EQ(back.group_title, u"Trip");
  EXPECT_EQ(back.group_color, 2);
  EXPECT_FALSE(back.pinned);
  // A tab without a sync id gets a new one.
  tab.custom.sync_id.clear();
  EXPECT_EQ(ArchivedTabOf(tab, "s", "Profile 1", now_).id.size(), 32u);
}

TEST_F(ArchiveStoreTest, AGroupRestoredTogetherStaysOneGroup) {
  const std::vector<SavedTab> back = RestoredTabsOf(
      {Archived("a", now_, "g"), Archived("b", now_, "g"), Archived("c", now_, "h"),
       Archived("d", now_)});
  ASSERT_EQ(back.size(), 4u);
  EXPECT_EQ(back[0].group_id, back[1].group_id);
  EXPECT_NE(back[0].group_id, "g");
  EXPECT_NE(back[2].group_id, back[0].group_id);
  EXPECT_NE(back[2].group_id, "h");
  EXPECT_TRUE(back[3].group_id.empty());
  EXPECT_NE(back[0].custom.sync_id, back[1].custom.sync_id);
  EXPECT_NE(back[0].custom.sync_id, "a");
  // Restored twice (archived again in between): new ids again.
  EXPECT_NE(RestoredTabOf(Archived("a", now_, "g")).custom.sync_id,
            RestoredTabOf(Archived("a", now_, "g")).custom.sync_id);
}

TEST_F(ArchiveStoreTest, NothingIsArchivedBeforeTheQuestionIsAnswered) {
  // "Tidy up unused tabs?" is asked, never assumed (docs/ux.md §12).
  EXPECT_EQ(AutoArchiveInEffect(prefs_), AutoArchive::kNever);
  WriteSpaceTabs(prefs_, "s", {Today("https://old.example/", now_ - base::Days(60))});
  EXPECT_EQ(ArchiveSavedTabs(prefs_, "s", now_), 0u);
  EXPECT_EQ(ReadSpaceTabs(prefs_, "s").size(), 1u);
  MarkAutoArchiveAsked(prefs_);
  EXPECT_EQ(AutoArchiveInEffect(prefs_), AutoArchive::kWeek);
  SetAutoArchive(prefs_, AutoArchive::kDay);
  EXPECT_EQ(AutoArchiveInEffect(prefs_), AutoArchive::kDay);
  EXPECT_EQ(ArchiveSavedTabs(prefs_, "s", now_), 1u);
}

TEST_F(ArchiveStoreTest, ASavedSpacesUnusedTodayTabsGoAndPinnedOnesStay) {
  MarkAutoArchiveAsked(prefs_);
  SavedTab pinned = Today("https://p.example/", now_ - base::Days(60));
  pinned.pinned = true;
  SavedTab old = Today("https://old.example/", now_ - base::Days(8));
  old.active = true;
  WriteSpaceTabs(prefs_, "s",
                 {pinned, old, Today("https://new.example/", now_ - base::Days(1)),
                  Today("https://unknown.example/", base::Time())});
  EXPECT_EQ(ArchiveSavedTabs(prefs_, "s", now_), 1u);
  const std::vector<SavedTab> left = ReadSpaceTabs(prefs_, "s");
  ASSERT_EQ(left.size(), 3u);
  EXPECT_EQ(left[0].url, GURL("https://p.example/"));
  // The active tab went: the first one left is the space's active tab.
  EXPECT_TRUE(left[0].active);
  EXPECT_EQ(left[1].url, GURL("https://new.example/"));
  // A tab with no last use starts counting now.
  EXPECT_EQ(left[2].last_used, now_);
  const std::vector<ArchivedTab> archive = ReadArchive(prefs_, now_);
  ASSERT_EQ(archive.size(), 1u);
  EXPECT_EQ(archive[0].url, GURL("https://old.example/"));
  EXPECT_EQ(archive[0].space, "s");
  // Nothing more is due.
  EXPECT_EQ(ArchiveSavedTabs(prefs_, "s", now_), 0u);
}

TEST_F(ArchiveStoreTest, ArchiveNowTakesAllOfASavedSpacesTodayTabs) {
  // Asked for by the user: however lately used, and whatever auto-archive's setting.
  SavedTab pinned = Today("https://p.example/", now_);
  pinned.pinned = true;
  SavedTab active = Today("https://active.example/", now_);
  active.active = true;
  SavedTab grouped = Today("https://grouped.example/", base::Time());
  grouped.group_id = "g";
  WriteSpaceTabs(prefs_, "s", {pinned, active, grouped});
  Space other;
  other.id = "other";
  AppendSpace(prefs_, other);
  WriteSpaceTabs(prefs_, "other", {Today("https://other.example/", now_)});
  EXPECT_EQ(ArchiveSavedTabsNow(prefs_, "s", now_), 2u);
  const std::vector<SavedTab> left = ReadSpaceTabs(prefs_, "s");
  ASSERT_EQ(left.size(), 1u);
  EXPECT_EQ(left[0].url, GURL("https://p.example/"));
  EXPECT_TRUE(left[0].active);
  const std::vector<ArchivedTab> archive = ReadArchive(prefs_, now_);
  ASSERT_EQ(archive.size(), 2u);
  EXPECT_EQ(archive[0].space, "s");
  EXPECT_EQ(archive[1].space, "s");
  EXPECT_EQ(ReadSpaceTabs(prefs_, "other").size(), 1u);
  EXPECT_EQ(ArchiveSavedTabsNow(prefs_, "s", now_), 0u);
}

TEST_F(ArchiveStoreTest, ASavedBlankTabStaysAndKeepsNoGroup) {
  MarkAutoArchiveAsked(prefs_);
  const base::Time old = now_ - base::Days(60);
  SavedTab blank = Today("about:blank", old, "g");
  blank.custom.sync_id = "id1";
  for (auto* archive : {&ArchiveSavedTabs, &ArchiveSavedTabsNow}) {
    WriteSpaceTabs(prefs_, "s", {blank, Today("https://a.example/", old, "g")});
    EXPECT_EQ(archive(prefs_, "s", now_), 1u);
    const std::vector<SavedTab> left = ReadSpaceTabs(prefs_, "s");
    ASSERT_EQ(left.size(), 1u);
    EXPECT_EQ(left[0].url, GURL("about:blank"));
  }
}

TEST_F(ArchiveStoreTest, TheArchiveGoesToSyncItemsAndBack) {
  ArchivedTab named = Archived("a", now_ - base::Hours(1));
  named.name = u"Mine";
  named.profile = "Profile 1";
  const std::vector<ArchivedTab> archive = {named, Archived("b", now_ - base::Days(2), "g")};
  const base::DictValue items = ArchiveItems(archive);
  ASSERT_EQ(items.size(), 2u);
  EXPECT_TRUE(items.Find("a"));
  EXPECT_TRUE(items.Find("b"));
  const std::vector<ArchivedTab> back = ArchiveFromItems(items);
  ASSERT_EQ(back.size(), 2u);
  // Newest first, as read.
  EXPECT_EQ(back[0].id, "a");
  EXPECT_EQ(back[0].name, u"Mine");
  EXPECT_EQ(back[0].url, GURL("https://a.example/"));
  EXPECT_EQ(back[0].space, "s");
  EXPECT_EQ(back[0].archived, named.archived);
  EXPECT_EQ(back[0].profile, "");  // this device's name for it, which says nothing elsewhere
  EXPECT_EQ(back[1].id, "b");
  EXPECT_EQ(back[1].group_id, "g");
  EXPECT_EQ(back[1].group_title, u"Trip");
  EXPECT_EQ(back[1].group_color, 3);
}

TEST_F(ArchiveStoreTest, AnItemThatIsNotATabIsLeftOut) {
  base::DictValue items = ArchiveItems({Archived("a", now_)});
  items.Set("junk", 4);
  const std::vector<ArchivedTab> back = ArchiveFromItems(items);
  ASSERT_EQ(back.size(), 1u);
  EXPECT_EQ(back[0].id, "a");
}

TEST_F(ArchiveStoreTest, ASavedTabsLastUseSurvivesSaving) {
  WriteSpaceTabs(prefs_, "s", {Today("https://a.example/", now_)});
  EXPECT_EQ(ReadSpaceTabs(prefs_, "s")[0].last_used, now_);
}

// What archive_sync.cc's mirror does with a profile's records.
class SyncedArchiveTest : public ArchiveStoreTest {
 protected:
  void AddSpace(const std::string& id, const std::string& profile) {
    Space space;
    space.id = id;
    space.name = id;
    space.profile = profile;
    AppendSpace(prefs_, space);
  }

  ArchivedTab In(const std::string& id, const std::string& space, const std::string& profile = "") {
    ArchivedTab tab = Archived(id, now_);
    tab.space = space;
    tab.profile = profile;
    return tab;
  }

  std::vector<std::string> ItemsOf(const std::string& profile) {
    std::vector<std::string> ids;
    for (const auto [id, item] : ArchiveItemsOf(prefs_, profile, now_)) {
      ids.push_back(id);
    }
    return ids;
  }

  std::string ProfileOf(const std::string& id) {
    for (const ArchivedTab& tab : ReadArchive(prefs_, now_)) {
      if (tab.id == id) {
        return tab.profile;
      }
    }
    return "not here";
  }
};

TEST_F(SyncedArchiveTest, ADeletedSpacesTabsStayInTheirProfilesItems) {
  AddSpace("home", "Default");
  AddSpace("work", "Profile 1");
  AddToArchive(prefs_, {In("a", "home"), In("b", "work"), In("c", "unknown")}, now_);
  EXPECT_EQ(ItemsOf("Default"), std::vector<std::string>{"a"});
  EXPECT_EQ(ItemsOf("Profile 1"), std::vector<std::string>{"b"});
  // Leaving the items would delete its record, and the tab on every other device.
  RemoveSpace(prefs_, "work");
  EXPECT_EQ(ItemsOf("Profile 1"), std::vector<std::string>{"b"});
  EXPECT_EQ(ItemsOf("Default"), std::vector<std::string>{"a"});
}

TEST_F(SyncedArchiveTest, ATabOfASpaceNotHereIsTheProfilesWhoseRecordsBroughtIt) {
  AddSpace("home", "Default");
  SetArchiveItems(prefs_, "Profile 1", ArchiveItems({In("a", "elsewhere")}), now_);
  EXPECT_EQ(ProfileOf("a"), "Profile 1");
  EXPECT_EQ(ItemsOf("Profile 1"), std::vector<std::string>{"a"});
  EXPECT_TRUE(ItemsOf("Default").empty());
  RemoveSpacesOfProfile(prefs_, "Profile 1");
  EXPECT_TRUE(Ids(now_).empty());
}

TEST_F(SyncedArchiveTest, OutdatedRecordsTakeNoOtherProfilesTab) {
  // The space moved to Default while Profile 1 wasn't running, which left its records behind.
  AddSpace("moved", "Default");
  const base::DictValue records = ArchiveItems({In("a", "moved"), In("b", "gone")});
  AddToArchive(prefs_, {In("b", "gone", "Default")}, now_);
  SetArchiveItems(prefs_, "Profile 1", records, now_);
  // Not "a", which the user removed or restored here; and "b" stays Default's.
  EXPECT_EQ(Ids(now_), std::vector<std::string>{"b"});
  EXPECT_EQ(ProfileOf("b"), "Default");
  SetArchiveItems(prefs_, "Default", records, now_);
  EXPECT_EQ(ItemsOf("Default"), (std::vector<std::string>{"a", "b"}));
}

TEST_F(SyncedArchiveTest, TabsArchivedTogetherKeepTheirOrderAndAreWrittenOnce) {
  AddSpace("work", "Profile 1");
  AddToArchive(prefs_, {In("z", "home", "Default")}, now_ - base::Hours(1));
  const base::DictValue records =
      ArchiveItems({In("c", "work"), In("a", "work"), In("b", "work")});
  int writes = 0;
  PrefChangeRegistrar registrar;
  registrar.Init(&prefs_);
  registrar.Add(kArchivePref, base::BindLambdaForTesting([&] { ++writes; }));
  SetArchiveItems(prefs_, "Profile 1", records, now_);
  EXPECT_EQ(Ids(now_), (std::vector<std::string>{"c", "a", "b", "z"}));
  EXPECT_EQ(ArchiveItemsOf(prefs_, "Profile 1", now_), records);
  EXPECT_EQ(writes, 1);
  SetArchiveItems(prefs_, "Profile 1", records, now_);
  EXPECT_EQ(writes, 1);
  EXPECT_EQ(ProfileOf("z"), "Default");
}

TEST_F(SyncedArchiveTest, ASavedSpacesTabsAreKeptWithItsProfile) {
  MarkAutoArchiveAsked(prefs_);
  AddSpace("work", "Profile 1");
  SavedTab old = Today("https://old.example/", now_ - base::Days(60));
  old.custom.sync_id = "old";
  WriteSpaceTabs(prefs_, "work", {old});
  EXPECT_EQ(ArchiveSavedTabs(prefs_, "work", now_), 1u);
  EXPECT_EQ(ProfileOf("old"), "Profile 1");
}

}  // namespace
}  // namespace lb

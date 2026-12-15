// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/pinned_records.h"

#include <map>
#include <optional>
#include <string>
#include <vector>

#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/values.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

SavedTab Pinned(const std::string& url, const std::string& group = std::string()) {
  SavedTab tab{GURL(url), u"Title of " + std::u16string(url.begin(), url.end()), /*pinned=*/true};
  if (!group.empty()) {
    tab.group_id = group;
    tab.group_title = u"Work";
    tab.group_color = 3;
  }
  return tab;
}

SavedTab Today(const std::string& url) {
  return SavedTab{GURL(url), u"Today", /*pinned=*/false};
}

base::ListValue Nodes(const std::string& json) {
  std::optional<base::Value> value = base::JSONReader::Read(json, base::JSON_PARSE_RFC);
  EXPECT_TRUE(value && value->is_list()) << json;
  return value ? std::move(*value).TakeList() : base::ListValue();
}

// The nodes another device would send for `tabs`, with an edit.
std::string Edited(const std::vector<SavedTab>& tabs,
                   void (*edit)(base::ListValue&) = [](base::ListValue&) {}) {
  base::ListValue nodes = Nodes(PinnedNodesJson("s1", tabs));
  edit(nodes);
  return base::WriteJson(nodes).value_or("");
}

std::vector<std::string> Urls(const std::vector<SavedTab>& tabs) {
  std::vector<std::string> urls;
  for (const SavedTab& tab : tabs) {
    urls.push_back(tab.url.spec());
  }
  return urls;
}

TEST(PinnedRecordsTest, PinnedTabsBecomeNodesWithIdsAndTheirGroups) {
  SavedTab mail = Pinned("https://mail.example/inbox");
  mail.custom.pinned_url = GURL("https://mail.example/");
  mail.custom.pinned_title = u"Mail";
  mail.custom.name = u"Work mail";
  const base::ListValue nodes = Nodes(PinnedNodesJson(
      "s1", {mail, Pinned("https://a.example/", "g1"), Today("https://today.example/")}));
  ASSERT_EQ(nodes.size(), 3u);  // the tab, the group, its tab; no today tab
  const base::DictValue& first = nodes[0].GetDict();
  EXPECT_EQ(*first.FindString("kind"), "pinned_tab");
  EXPECT_TRUE(first.FindString("id")->starts_with("pin-"));
  const base::DictValue* fields = first.FindDict("fields");
  EXPECT_EQ(*fields->FindString("link"), "https://mail.example/");
  EXPECT_EQ(*fields->FindString("title"), "Mail");
  EXPECT_EQ(*fields->FindString("name"), "Work mail");
  EXPECT_EQ(*fields->FindString("space"), "s1");
  EXPECT_EQ(*nodes[1].GetDict().FindString("kind"), "pinned_group");
  EXPECT_EQ(*nodes[1].GetDict().FindString("id"), "g1");
  EXPECT_EQ(*nodes[1].GetDict().FindDict("fields")->FindString("title"), "Work");
  EXPECT_EQ(*nodes[2].GetDict().FindString("parent"), "g1");
  // The same tab in another space is another record.
  EXPECT_NE(*Nodes(PinnedNodesJson("s2", {mail}))[0].GetDict().FindString("id"),
            *first.FindString("id"));
}

TEST(PinnedRecordsTest, TheSameTargetChangesNothing) {
  SavedTab a = Pinned("https://a.example/", "g1");
  a.active = true;
  a.group_collapsed = true;
  a.custom.pinned_title = u"A";
  const std::vector<SavedTab> tabs = {a, Pinned("https://b.example/"),
                                      Today("https://today.example/")};
  const std::vector<SavedTab> applied = WithSyncedPinnedTabs(tabs, Edited(tabs));
  EXPECT_EQ(Urls(applied), Urls(tabs));
  EXPECT_TRUE(applied[0].active);
  EXPECT_TRUE(applied[0].group_collapsed);
  EXPECT_EQ(applied[0].group_id, "g1");
  // And what goes up again is what came down.
  EXPECT_EQ(PinnedNodesJson("s1", applied), PinnedNodesJson("s1", tabs));
}

TEST(PinnedRecordsTest, SyncedTabsComeInTheirOrderAndKeepWhatStaysHere) {
  SavedTab a = Pinned("https://a.example/page");
  a.custom.pinned_url = GURL("https://a.example/");
  a.custom.wakes_at_link = true;
  a.active = true;
  const std::vector<SavedTab> here = {a, Pinned("https://b.example/"), Pinned("https://c.example/"),
                                      Today("https://today.example/")};
  // Another device has b, then a renamed, then a new d; c is gone.
  SavedTab theirs_a = Pinned("https://a.example/");
  theirs_a.custom.name = u"Renamed";
  SavedTab d = Pinned("https://d.example/");
  d.custom.name = u"D";
  const std::vector<SavedTab> applied = WithSyncedPinnedTabs(
      here, PinnedNodesJson("s1", {Pinned("https://b.example/"), theirs_a, d}));
  EXPECT_EQ(Urls(applied),
            (std::vector<std::string>{"https://b.example/", "https://a.example/page",
                                      "https://d.example/", "https://today.example/"}));
  // a: still showing its page, awake where it was, active; with the synced name.
  EXPECT_TRUE(applied[1].active);
  EXPECT_TRUE(applied[1].custom.wakes_at_link);
  EXPECT_EQ(applied[1].custom.name, u"Renamed");
  // d: new, asleep at its link, with its name and title, not active.
  EXPECT_TRUE(applied[2].pinned);
  EXPECT_FALSE(applied[2].active);
  EXPECT_EQ(applied[2].custom.pinned_url, GURL("https://d.example/"));
  EXPECT_EQ(applied[2].custom.name, u"D");
  EXPECT_EQ(applied[2].title, u"Title of https://d.example/");
  EXPECT_FALSE(applied[3].pinned);
}

TEST(PinnedRecordsTest, GroupsTakeTheSyncedTitleAndColourKeepCollapsedHereAndComeCollapsed) {
  SavedTab a = Pinned("https://a.example/", "g1");
  a.group_collapsed = true;
  const std::string target =
      Edited({Pinned("https://a.example/", "g1"), Pinned("https://b.example/", "g1"),
              Pinned("https://c.example/", "g2")},
             [](base::ListValue& nodes) {
               nodes[0].GetDict().FindDict("fields")->Set("title", "Renamed");
               nodes[0].GetDict().FindDict("fields")->Set("color", 5);
             });
  const std::vector<SavedTab> applied = WithSyncedPinnedTabs({a, Pinned("https://c.example/")},
                                                             target);
  ASSERT_EQ(applied.size(), 3u);
  for (size_t i : {0u, 1u}) {
    EXPECT_EQ(applied[i].group_id, "g1");
    EXPECT_EQ(applied[i].group_title, u"Renamed");
    EXPECT_EQ(applied[i].group_color, 5);
    EXPECT_TRUE(applied[i].group_collapsed);
  }
  EXPECT_EQ(applied[2].group_id, "g2");
  EXPECT_TRUE(applied[2].group_collapsed);  // a group new here comes collapsed
}

TEST(PinnedRecordsTest, AGroupOpenHereStaysOpen) {
  // Its tab here is expanded; another device collapsed the group and added a tab to it.
  const std::vector<SavedTab> here = {Pinned("https://a.example/", "g1")};
  SavedTab b = Pinned("https://b.example/", "g1");
  b.group_collapsed = true;
  const std::vector<SavedTab> applied =
      WithSyncedPinnedTabs(here, Edited({Pinned("https://a.example/", "g1"), b}));
  ASSERT_EQ(applied.size(), 2u);
  EXPECT_FALSE(applied[0].group_collapsed);
  EXPECT_FALSE(applied[1].group_collapsed);
}

TEST(PinnedRecordsTest, ATabOutOfItsGroupLosesIt) {
  const std::vector<SavedTab> applied = WithSyncedPinnedTabs(
      {Pinned("https://a.example/", "g1")}, PinnedNodesJson("s1", {Pinned("https://a.example/")}));
  ASSERT_EQ(applied.size(), 1u);
  EXPECT_TRUE(applied[0].group_id.empty());
  EXPECT_TRUE(applied[0].group_title.empty());
}

TEST(PinnedRecordsTest, AnEmptyTargetLeavesOnlyTheTodayTabsAndABadOneNothingChanged) {
  const std::vector<SavedTab> tabs = {Pinned("https://a.example/"),
                                      Today("https://today.example/")};
  EXPECT_EQ(Urls(WithSyncedPinnedTabs(tabs, "[]")),
            (std::vector<std::string>{"https://today.example/"}));
  for (const char* bad : {"", "{}", "not json"}) {
    EXPECT_EQ(Urls(WithSyncedPinnedTabs(tabs, bad)), Urls(tabs)) << bad;
  }
}

TEST(PinnedRecordsTest, TabsMatchByLinkAndWhichWithItTheyAre) {
  const GURL a("https://a.example/"), b("https://b.example/"), c("https://c.example/");
  EXPECT_EQ(MatchPinnedTabs({a, b, a}, {b, a, c, a, a}), (std::vector<int>{1, 0, -1, 2, -1}));
  EXPECT_TRUE(MatchPinnedTabs({a}, {}).empty());
}

SavedTab Grouped(const std::string& url,
                 const std::string& group,
                 const std::u16string& title = u"Trip",
                 const std::string& sync_id = "") {
  SavedTab tab{GURL(url), u"Page", /*pinned=*/false};
  tab.group_id = group;
  tab.group_title = title;
  tab.group_color = 4;
  tab.custom.sync_id = sync_id.empty() ? "id " + url : sync_id;
  return tab;
}

std::vector<std::string> Groups(const std::vector<SavedTab>& tabs) {
  std::vector<std::string> groups;
  for (const SavedTab& tab : tabs) {
    groups.push_back(tab.group_id);
  }
  return groups;
}

// A today tab in no group, with its sync id.
SavedTab Loose(const std::string& url, const std::string& sync_id = "") {
  SavedTab tab{GURL(url), u"Page", /*pinned=*/false};
  tab.custom.sync_id = sync_id.empty() ? "id " + url : sync_id;
  return tab;
}

std::vector<std::string> SyncIds(const std::vector<SavedTab>& tabs) {
  std::vector<std::string> ids;
  for (const SavedTab& tab : tabs) {
    ids.push_back(tab.custom.sync_id);
  }
  return ids;
}

TEST(PinnedRecordsTest, EveryTodayTabWithAnIdBecomesATodayNodeInOrder) {
  SavedTab loose = Loose("https://loose.example/");
  loose.last_used = base::Time::FromMillisecondsSinceUnixEpoch(5 * 3600000.0 + 1234);
  const base::ListValue nodes = Nodes(TodayNodesJson(
      "s1", {Pinned("https://pin.example/", "p1"), loose, Grouped("https://a.example/", "G1"),
             Grouped("https://b.example/", "G1")}));
  ASSERT_EQ(nodes.size(), 4u);  // the loose tab, the group, then its two tabs
  EXPECT_EQ(*nodes[0].GetDict().FindString("kind"), "today_tab");
  EXPECT_EQ(*nodes[0].GetDict().FindString("id"), "id https://loose.example/");
  const base::Value* parent = nodes[0].GetDict().Find("parent");
  EXPECT_TRUE(!parent || parent->is_none());
  // When it was last used, up to the hour.
  EXPECT_EQ(nodes[0].GetDict().FindDict("fields")->FindDouble("used"), 6 * 3600000.0);
  EXPECT_EQ(*nodes[1].GetDict().FindString("kind"), "today_group");
  EXPECT_EQ(*nodes[1].GetDict().FindString("id"), "G1");
  EXPECT_EQ(*nodes[1].GetDict().FindDict("fields")->FindString("title"), "Trip");
  EXPECT_EQ(*nodes[2].GetDict().FindString("kind"), "today_tab");
  EXPECT_EQ(*nodes[2].GetDict().FindString("parent"), "G1");
  EXPECT_EQ(*nodes[2].GetDict().FindString("id"), "id https://a.example/");
  EXPECT_EQ(*nodes[2].GetDict().FindDict("fields")->FindString("link"), "https://a.example/");
  // A tab without its id yet isn't synced until it has one.
  EXPECT_EQ(Nodes(TodayNodesJson("s1", {Today("https://no-id.example/")})).size(), 0u);
}

TEST(PinnedRecordsTest, TodayTabsWithoutAnIdOrWithAnEarlierTabsGetANewOne) {
  const std::vector<SavedTab> given = WithTodaySyncIds(
      {Pinned("https://pin.example/"), Today("https://new.example/"), Loose("https://a.example/"),
       Loose("https://copy.example/", "id https://a.example/")});
  EXPECT_TRUE(given[0].custom.sync_id.empty());  // a pinned tab's id comes from lb-core
  EXPECT_FALSE(given[1].custom.sync_id.empty());
  EXPECT_EQ(given[2].custom.sync_id, "id https://a.example/");
  EXPECT_FALSE(given[3].custom.sync_id.empty());
  EXPECT_NE(given[3].custom.sync_id, "id https://a.example/");
  EXPECT_NE(given[3].custom.sync_id, given[1].custom.sync_id);
  EXPECT_EQ(Urls(given), Urls({Pinned("https://pin.example/"), Today("https://new.example/"),
                               Today("https://a.example/"), Today("https://copy.example/")}));
}

TEST(PinnedRecordsTest, ASyncedGroupNewHereComesCollapsed) {
  EXPECT_TRUE(SyncedGroupCollapsed(std::nullopt, /*holds_shown_tab=*/false));
}

TEST(PinnedRecordsTest, ASyncedGroupKeepsHowItIsHere) {
  EXPECT_TRUE(SyncedGroupCollapsed(true, /*holds_shown_tab=*/false));
  EXPECT_FALSE(SyncedGroupCollapsed(false, /*holds_shown_tab=*/false));
}

TEST(PinnedRecordsTest, ASyncedGroupHoldingTheShownTabIsNeverCollapsed) {
  // Not when it is new here, nor when it was collapsed here and the shown tab joined it.
  EXPECT_FALSE(SyncedGroupCollapsed(std::nullopt, /*holds_shown_tab=*/true));
  EXPECT_FALSE(SyncedGroupCollapsed(true, /*holds_shown_tab=*/true));
}

TEST(PinnedRecordsTest, ANewGroupHoldingTheActiveTabComesExpanded) {
  // The shown tab here went into a new group on another device, beside one more new group.
  SavedTab shown = Loose("https://a.example/");
  shown.active = true;
  const std::vector<SavedTab> here = {shown, Loose("https://b.example/")};
  const std::vector<SavedTab> applied = WithSyncedTodayTabs(
      here, TodayNodesJson("s1", {Grouped("https://a.example/", "G1"),
                                  Grouped("https://new.example/", "G1"),
                                  Grouped("https://b.example/", "G2")}));
  ASSERT_EQ(applied.size(), 3u);
  EXPECT_TRUE(applied[0].active);
  EXPECT_FALSE(applied[0].group_collapsed);
  EXPECT_FALSE(applied[1].group_collapsed);
  EXPECT_TRUE(applied[2].group_collapsed);
}

TEST(PinnedRecordsTest, SyncedTodayTabsReplaceTheTodayTabsHereInTheirOrder) {
  SavedTab here_a = Grouped("https://a.example/", "G1");
  here_a.active = true;
  here_a.group_collapsed = true;
  here_a.title = u"A as loaded here";
  const std::vector<SavedTab> here = {
      Pinned("https://pin.example/"), Loose("https://loose1.example/"), here_a,
      Grouped("https://gone.example/", "G1"), Loose("https://loose2.example/"),
      Grouped("https://x.example/", "G2"), Today("https://unsynced.example/")};
  // Another device: G1 renamed with a tab added, loose2 moved first, loose1 into G1, G2 gone,
  // a new G3.
  const std::string target = TodayNodesJson(
      "s1", {Loose("https://loose2.example/"), Grouped("https://a.example/", "G1", u"Holiday"),
             Grouped("https://new.example/", "G1", u"Holiday"),
             Grouped("https://loose1.example/", "G1", u"Holiday"),
             Grouped("https://c.example/", "G3", u"Shop")});
  const std::vector<SavedTab> applied = WithSyncedTodayTabs(here, target);
  EXPECT_EQ(Urls(applied),
            (std::vector<std::string>{"https://pin.example/", "https://loose2.example/",
                                      "https://a.example/", "https://new.example/",
                                      "https://loose1.example/", "https://c.example/",
                                      "https://unsynced.example/"}));
  EXPECT_EQ(Groups(applied), (std::vector<std::string>{"", "", "G1", "G1", "G1", "G3", ""}));
  // The tab that was here keeps what stays on this device; the group takes the synced name.
  EXPECT_TRUE(applied[2].active);
  EXPECT_EQ(applied[2].title, u"A as loaded here");
  EXPECT_EQ(applied[2].group_title, u"Holiday");
  EXPECT_TRUE(applied[2].group_collapsed);
  EXPECT_TRUE(applied[3].group_collapsed);
  EXPECT_FALSE(applied[3].active);
  EXPECT_TRUE(applied[5].group_collapsed);   // a group new here comes collapsed
  EXPECT_FALSE(applied[1].group_collapsed);  // a tab in no group has no group to collapse
  EXPECT_EQ(applied[5].group_title, u"Shop");
  EXPECT_FALSE(applied[5].pinned);
  EXPECT_EQ(applied[3].custom.sync_id, "id https://new.example/");
  EXPECT_TRUE(applied[6].custom.sync_id.empty());
}

TEST(PinnedRecordsTest, AnEmptyTodayTargetClosesTheSyncedTabsAndABadOneNothing) {
  SavedTab active = Loose("https://loose.example/");
  active.active = true;
  const std::vector<SavedTab> here = {Pinned("https://pin.example/"),
                                      Grouped("https://a.example/", "G1"), active,
                                      Today("https://unsynced.example/")};
  const std::vector<SavedTab> emptied = WithSyncedTodayTabs(here, "[]");
  EXPECT_EQ(Urls(emptied),
            (std::vector<std::string>{"https://pin.example/", "https://unsynced.example/"}));
  // The active tab went: the first one is.
  EXPECT_TRUE(emptied[0].active);
  for (const char* bad : {"", "{}", "not json"}) {
    EXPECT_EQ(Urls(WithSyncedTodayTabs(here, bad)), Urls(here)) << bad;
  }
}

// The welcome page is the desktop's own page, which Android can't open: it stays on the device
// that opened it, never a today tab's record.
TEST(PinnedRecordsTest, TheWelcomePageStaysOnItsDevice) {
  // It doesn't go up, nor get an id to go up with, and an old id of its own is cleared.
  EXPECT_EQ(Nodes(TodayNodesJson("s1", {Loose("chrome://welcome/"), Loose("https://a.example/")}))
                .size(),
            1u);
  const std::vector<SavedTab> given =
      WithTodaySyncIds({Today("chrome://welcome/"), Loose("chrome://welcome", "old")});
  EXPECT_EQ(SyncIds(given), (std::vector<std::string>{"", ""}));

  // A synced target doesn't close it here: it stays, after the synced tabs.
  SavedTab welcome = Loose("chrome://welcome/", "old");
  welcome.active = true;
  const std::vector<SavedTab> applied = WithSyncedTodayTabs(
      {welcome}, TodayNodesJson("s1", {Loose("https://a.example/")}));
  ASSERT_EQ(Urls(applied),
            (std::vector<std::string>{"https://a.example/", "chrome://welcome/"}));
  EXPECT_TRUE(applied[1].active);

  // A welcome page record an older device sent opens nothing.
  base::ListValue nodes = Nodes(TodayNodesJson(
      "s1", {Loose("https://a.example/"), Loose("https://welcome.example/", "w")}));
  ASSERT_EQ(nodes.size(), 2u);
  nodes[1].GetDict().FindDict("fields")->Set("link", "chrome://welcome/");
  EXPECT_EQ(Urls(WithSyncedTodayTabs({}, base::WriteJson(nodes).value_or(""))),
            (std::vector<std::string>{"https://a.example/"}));
}

TEST(PinnedRecordsTest, ATabKeepsTheLaterOfItsOwnLastUseAndTheRecords) {
  const base::Time hour5 = base::Time::FromMillisecondsSinceUnixEpoch(5 * 3600000.0);
  const base::Time hour9 = base::Time::FromMillisecondsSinceUnixEpoch(9 * 3600000.0);
  SavedTab used_here = Loose("https://here.example/");
  used_here.last_used = hour9 + base::Minutes(3);
  SavedTab used_there = Loose("https://there.example/");
  used_there.last_used = hour5;
  const std::vector<SavedTab> here = {used_here, used_there};

  SavedTab here_elsewhere = used_here;
  here_elsewhere.last_used = hour5;
  SavedTab there_elsewhere = used_there;
  there_elsewhere.last_used = hour9 + base::Minutes(40);
  SavedTab new_tab = Loose("https://new.example/");
  new_tab.last_used = hour9;
  const std::vector<SavedTab> applied = WithSyncedTodayTabs(
      here, TodayNodesJson("s1", {here_elsewhere, there_elsewhere, new_tab}));
  ASSERT_EQ(applied.size(), 3u);
  EXPECT_EQ(applied[0].last_used, hour9 + base::Minutes(3));
  EXPECT_EQ(applied[1].last_used, hour9 + base::Hours(1));  // the record's, up to the hour
  EXPECT_EQ(applied[2].last_used, hour9);
  EXPECT_EQ(LaterUse(base::Time(), hour5), hour5);
  EXPECT_EQ(LaterUse(hour9, hour5), hour9);
}

TEST(PinnedRecordsTest, ASplitViewStaysWhileItsTabsStayNeighbours) {
  SavedTab a = Loose("https://a.example/"), b = Loose("https://b.example/");
  SavedTab c = Loose("https://c.example/"), d = Loose("https://d.example/");
  a.split_id = b.split_id = "split1";
  c.split_id = d.split_id = "split2";
  const std::vector<SavedTab> here = {a, b, c, d};
  // Elsewhere a tab came between c and d.
  const std::vector<SavedTab> applied = WithSyncedTodayTabs(
      here, TodayNodesJson("s1", {a, b, c, Loose("https://new.example/"), d}));
  ASSERT_EQ(applied.size(), 5u);
  EXPECT_EQ(applied[0].split_id, "split1");
  EXPECT_EQ(applied[1].split_id, "split1");
  EXPECT_TRUE(applied[2].split_id.empty());
  EXPECT_TRUE(applied[4].split_id.empty());
}

TEST(PinnedRecordsTest, TodayTabsMatchByTheirSyncIds) {
  EXPECT_EQ(MatchTodayTabs({"t1", "t2", "t3"}, {"t3", "t1", "t4", ""}),
            (std::vector<int>{2, 0, -1, -1}));
}

// The bug this fixes: following a link in a grouped tab on one device closed that tab on the
// others and opened a new one at the new page.
TEST(PinnedRecordsTest, ATodayTabThatFollowedALinkElsewhereStaysTheSameTabHere) {
  const std::vector<SavedTab> here = {
      Grouped("https://a.example/", "G1", u"Trip", "t1"),
      Grouped("https://b.example/", "G1", u"Trip", "t2")};
  const std::string target = TodayNodesJson(
      "s1", {Grouped("https://a.example/next", "G1", u"Trip", "t1"),
             Grouped("https://b.example/", "G1", u"Trip", "t2"),
             Grouped("https://c.example/", "G1", u"Trip", "t3")});
  const std::vector<SavedTab> applied = WithSyncedTodayTabs(here, target);
  // The first tab is still here and shows its own page; the new one opens at its record's link
  // under the record's id.
  EXPECT_EQ(Urls(applied), (std::vector<std::string>{"https://a.example/", "https://b.example/",
                                                     "https://c.example/"}));
  EXPECT_EQ(SyncIds(applied), (std::vector<std::string>{"t1", "t2", "t3"}));
}

TEST(PinnedRecordsTest, ATabMovedToAnotherSpaceKeepsItsRecord) {
  // Deleting it from the space it left would make its record a tombstone, and the other space's
  // copy would vanish at the next sync.
  const std::string a_before =
      TodayNodesJson("a", {Loose("https://x.example/", "x"), Loose("https://y.example/", "y")});
  const std::string a_now = TodayNodesJson("a", {Loose("https://y.example/", "y")});
  const std::string b_now = TodayNodesJson("b", {Loose("https://x.example/", "x")});
  EXPECT_TRUE(GoneRecords({{"a", a_before}, {"b", "[]"}}, {{"a", a_now}, {"b", b_now}}).empty());
  // Closed for good: its record goes.
  EXPECT_EQ(GoneRecords({{"a", a_before}}, {{"a", a_now}}),
            (std::map<std::string, std::string>{{"x", "today_tab"}}));
}

TEST(PinnedRecordsTest, ARemovedSpacesTabsGoUnlessAnotherSpaceHasThem) {
  const std::string a = TodayNodesJson("a", {Loose("https://x.example/", "x")});
  const std::string b = TodayNodesJson("b", {Loose("https://y.example/", "y")});
  EXPECT_EQ(GoneRecords({{"a", a}, {"b", b}}, {{"b", b}}),
            (std::map<std::string, std::string>{{"x", "today_tab"}}));
  const std::string b_with_x =
      TodayNodesJson("b", {Loose("https://y.example/", "y"), Loose("https://x.example/", "x")});
  EXPECT_TRUE(GoneRecords({{"a", a}, {"b", b}}, {{"b", b_with_x}}).empty());
}

}  // namespace
}  // namespace lb

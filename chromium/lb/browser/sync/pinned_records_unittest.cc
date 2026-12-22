// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/pinned_records.h"

#include <optional>
#include <string>
#include <vector>

#include "base/json/json_reader.h"
#include "base/json/json_writer.h"
#include "base/values.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

// A pinned tab, with its sync id ("id <url>" unless given; "-" for none).
SavedTab Pinned(const std::string& url,
                const std::string& group = std::string(),
                const std::string& sync_id = std::string()) {
  SavedTab tab{GURL(url), u"Title of " + std::u16string(url.begin(), url.end()), /*pinned=*/true};
  if (!group.empty()) {
    tab.group_id = group;
    tab.group_title = u"Work";
    tab.group_color = 3;
  }
  tab.custom.sync_id = sync_id == "-" ? std::string() : sync_id.empty() ? "id " + url : sync_id;
  return tab;
}

// A today tab without its sync id yet.
SavedTab Today(const std::string& url) {
  return SavedTab{GURL(url), u"Today", /*pinned=*/false};
}

base::ListValue List(const std::string& json) {
  std::optional<base::Value> value = base::JSONReader::Read(json, base::JSON_PARSE_RFC);
  EXPECT_TRUE(value && value->is_list()) << json;
  return value ? std::move(*value).TakeList() : base::ListValue();
}

// The target another device's pinned `tabs` would make, with an edit.
std::string Edited(const std::vector<SavedTab>& tabs,
                   void (*edit)(base::ListValue&) = [](base::ListValue&) {}) {
  base::ListValue list = List(PinnedTabsJson(tabs));
  edit(list);
  return base::WriteJson(list).value_or("");
}

std::vector<std::string> Urls(const std::vector<SavedTab>& tabs) {
  std::vector<std::string> urls;
  for (const SavedTab& tab : tabs) {
    urls.push_back(tab.url.spec());
  }
  return urls;
}

// The target of one part, the other part not syncing here.
std::vector<SavedTab> WithSyncedPinnedTabs(const std::vector<SavedTab>& tabs,
                                           const std::string& target) {
  return WithSyncedTabs(tabs, {.pinned = target});
}
std::vector<SavedTab> WithSyncedTodayTabs(const std::vector<SavedTab>& tabs,
                                          const std::string& target) {
  return WithSyncedTabs(tabs, {.today = target});
}

TEST(PinnedRecordsTest, PinnedTabsAreReportedWithTheirIdsAndGroups) {
  SavedTab mail = Pinned("https://mail.example/inbox", "", "-");
  mail.custom.pinned_url = GURL("https://mail.example/");
  mail.custom.pinned_title = u"Mail";
  mail.custom.name = u"Work mail";
  const base::ListValue tabs = List(PinnedTabsJson(
      {mail, Pinned("https://a.example/", "g1"), Today("https://today.example/")}));
  ASSERT_EQ(tabs.size(), 2u);  // no today tab
  const base::DictValue& first = tabs[0].GetDict();
  EXPECT_EQ(*first.FindString("id"), "");  // none yet: lb-core gives it one
  EXPECT_EQ(*first.FindString("link"), "https://mail.example/");
  EXPECT_EQ(*first.FindString("title"), "Mail");
  EXPECT_EQ(*first.FindString("name"), "Work mail");
  EXPECT_TRUE(first.Find("group")->is_none());
  const base::DictValue& second = tabs[1].GetDict();
  EXPECT_EQ(*second.FindString("id"), "id https://a.example/");
  EXPECT_EQ(*second.FindDict("group")->FindString("id"), "g1");
  EXPECT_EQ(*second.FindDict("group")->FindString("title"), "Work");
  EXPECT_EQ(second.FindDict("group")->FindInt("color"), 3);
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
  EXPECT_EQ(PinnedTabsJson(applied), PinnedTabsJson(tabs));
}

TEST(PinnedRecordsTest, SyncedTabsComeInTheirOrderAndKeepWhatStaysHere) {
  SavedTab a = Pinned("https://a.example/page", "", "a");
  a.custom.pinned_url = GURL("https://a.example/");
  a.custom.wakes_at_link = true;
  a.active = true;
  const std::vector<SavedTab> here = {a, Pinned("https://b.example/"), Pinned("https://c.example/"),
                                      Today("https://today.example/")};
  // Another device has b, then a renamed, then a new d; c is gone.
  SavedTab theirs_a = Pinned("https://a.example/", "", "a");
  theirs_a.custom.name = u"Renamed";
  SavedTab d = Pinned("https://d.example/");
  d.custom.name = u"D";
  const std::vector<SavedTab> applied =
      WithSyncedPinnedTabs(here, PinnedTabsJson({Pinned("https://b.example/"), theirs_a, d}));
  EXPECT_EQ(Urls(applied),
            (std::vector<std::string>{"https://b.example/", "https://a.example/page",
                                      "https://d.example/", "https://today.example/"}));
  // a: still showing its page, awake where it was, active; with the synced name.
  EXPECT_TRUE(applied[1].active);
  EXPECT_TRUE(applied[1].custom.wakes_at_link);
  EXPECT_EQ(applied[1].custom.name, u"Renamed");
  // d: new, asleep at its link, with its name, title and id, not active.
  EXPECT_TRUE(applied[2].pinned);
  EXPECT_FALSE(applied[2].active);
  EXPECT_EQ(applied[2].custom.pinned_url, GURL("https://d.example/"));
  EXPECT_EQ(applied[2].custom.name, u"D");
  EXPECT_EQ(applied[2].custom.sync_id, "id https://d.example/");
  EXPECT_EQ(applied[2].title, u"Title of https://d.example/");
  EXPECT_FALSE(applied[3].pinned);
}

TEST(PinnedRecordsTest, APinnedLinkEditedElsewhereReachesTheSameTab) {
  SavedTab a = Pinned("https://a.example/page", "", "a");
  a.custom.pinned_url = GURL("https://a.example/");
  const std::vector<SavedTab> applied =
      WithSyncedPinnedTabs({a}, PinnedTabsJson({Pinned("https://new.example/", "", "a")}));
  ASSERT_EQ(applied.size(), 1u);
  EXPECT_EQ(applied[0].url, GURL("https://a.example/page"));
  EXPECT_EQ(applied[0].custom.pinned_url, GURL("https://new.example/"));
  // What goes up next is the record's link, so the edit isn't undone.
  EXPECT_EQ(List(PinnedTabsJson(applied))[0].GetDict().FindString("link")->c_str(),
            std::string("https://new.example/"));
}

TEST(PinnedRecordsTest, APinnedTabSavedBeforeItHadAnIdIsTheSyncedOneWithItsLink) {
  // Two tabs on one link, saved before sync gave them ids: each takes one record, none is added.
  const std::vector<SavedTab> here = {Pinned("https://a.example/", "", "-"),
                                      Pinned("https://a.example/", "", "-")};
  const std::vector<SavedTab> applied = WithSyncedPinnedTabs(
      here, PinnedTabsJson({Pinned("https://a.example/", "", "r1"),
                            Pinned("https://a.example/", "", "r2")}));
  ASSERT_EQ(applied.size(), 2u);
  EXPECT_EQ(applied[0].custom.sync_id, "r1");
  EXPECT_EQ(applied[1].custom.sync_id, "r2");
}

TEST(PinnedRecordsTest, GroupsTakeTheSyncedTitleAndColourKeepCollapsedHereAndComeCollapsed) {
  SavedTab a = Pinned("https://a.example/", "g1");
  a.group_collapsed = true;
  const std::string target =
      Edited({Pinned("https://a.example/", "g1"), Pinned("https://b.example/", "g1"),
              Pinned("https://c.example/", "g2")},
             [](base::ListValue& tabs) {
               for (size_t i : {0u, 1u}) {
                 tabs[i].GetDict().FindDict("group")->Set("title", "Renamed");
                 tabs[i].GetDict().FindDict("group")->Set("color", 5);
               }
             });
  const std::vector<SavedTab> applied =
      WithSyncedPinnedTabs({a, Pinned("https://c.example/")}, target);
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
      {Pinned("https://a.example/", "g1")}, PinnedTabsJson({Pinned("https://a.example/")}));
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

TEST(PinnedRecordsTest, TodayTabsAreReportedInOrderWithTheirIdsGroupsAndLastUse) {
  SavedTab loose = Loose("https://loose.example/");
  loose.last_used = base::Time::FromMillisecondsSinceUnixEpoch(5 * 3600000.0 + 1234);
  const base::ListValue tabs = List(TodayTabsJson(
      {Pinned("https://pin.example/", "p1"), loose, Grouped("https://a.example/", "G1"),
       Today("https://no-id.example/")}));
  ASSERT_EQ(tabs.size(), 3u);  // no pinned tab
  EXPECT_EQ(*tabs[0].GetDict().FindString("id"), "id https://loose.example/");
  EXPECT_TRUE(tabs[0].GetDict().Find("group")->is_none());
  // To the next hour, so a tab in use doesn't change its record each time it is shown.
  EXPECT_EQ(tabs[0].GetDict().FindDouble("used"), 6 * 3600000.0);
  EXPECT_EQ(*tabs[1].GetDict().FindDict("group")->FindString("id"), "G1");
  EXPECT_EQ(*tabs[1].GetDict().FindDict("group")->FindString("title"), "Trip");
  EXPECT_EQ(*tabs[1].GetDict().FindString("link"), "https://a.example/");
  // A tab without its id yet goes up too: lb-core gives it one.
  EXPECT_EQ(*tabs[2].GetDict().FindString("id"), "");
}

SyncSpaceTabs Json(const std::vector<SavedTab>& tabs) {
  return {PinnedTabsJson(tabs), TodayTabsJson(tabs)};
}

TEST(PinnedRecordsTest, TheIdsSyncGaveTheReportedTabsAreSaved) {
  const std::vector<SavedTab> tabs = {Pinned("https://pin.example/", "", "-"),
                                      Today("https://a.example/"), Loose("https://b.example/")};
  const SyncSpaceTabs answer =
      Json({Pinned("https://pin.example/", "", "p"), Loose("https://a.example/", "new"),
            Loose("https://b.example/", "other")});
  const std::vector<SavedTab> with_ids = WithSyncIds(tabs, Json(tabs), answer);
  EXPECT_EQ(SyncIds(with_ids), (std::vector<std::string>{"p", "new", "other"}));
  EXPECT_EQ(SyncIdsOf(with_ids, /*pinned=*/false), (std::vector<std::string>{"new", "other"}));
  EXPECT_EQ(SyncIdsOf(with_ids, /*pinned=*/true), (std::vector<std::string>{"p"}));
  // A part that didn't sync, or no answer: its tabs stay as they are.
  EXPECT_EQ(SyncIds(WithSyncIds(tabs, {"", TodayTabsJson(tabs)}, {"", answer.today})),
            (std::vector<std::string>{"", "new", "other"}));
  EXPECT_EQ(SyncIds(WithSyncIds(tabs, Json(tabs), {"not json", "[]"})), SyncIds(tabs));
}

TEST(PinnedRecordsTest, ATabThatChangedSinceTheReportDoesntKeepTheOthersFromTheirIds) {
  const std::vector<SavedTab> sent = {Today("https://a.example/"), Today("https://b.example/"),
                                      Loose("https://c.example/", "c"),
                                      Loose("https://same.example/", "copy"),
                                      Loose("https://same.example/", "copy")};
  const SyncSpaceTabs answer =
      Json({Loose("https://a.example/", "a"), Loose("https://b.example/", "b"),
            Loose("https://c.example/", "taken over"), Loose("https://same.example/", "copy"),
            Loose("https://same.example/", "second")});
  // Meanwhile one tab closed, one followed a link, one opened, and one went first.
  const std::vector<SavedTab> now = {Today("https://opened.example/"), Today("https://b.example/"),
                                     Loose("https://c.example/next", "c"),
                                     Loose("https://same.example/", "copy"),
                                     Loose("https://same.example/", "copy")};
  EXPECT_EQ(SyncIds(WithSyncIds(now, Json(sent), answer)),
            (std::vector<std::string>{"", "b", "taken over", "copy", "second"}));
}

TEST(PinnedRecordsTest, ABlankTabGoesUpWithoutALinkOnceItSyncsAndNotBefore) {
  // One that never synced has no record.
  EXPECT_EQ(TodayTabsJson({Today("about:blank"), Today("chrome://newtab/")}), "[]");
  // One that does keeps its record: lb-core gives it the link it has.
  const base::ListValue tabs = List(TodayTabsJson({Loose("chrome://newtab/", "t")}));
  ASSERT_EQ(tabs.size(), 1u);
  EXPECT_EQ(*tabs[0].GetDict().FindString("id"), "t");
  EXPECT_EQ(*tabs[0].GetDict().FindString("link"), "");
  EXPECT_EQ(*tabs[0].GetDict().FindString("title"), "");
  // It stays the tab it is, on its blank page.
  EXPECT_EQ(Urls(WithSyncedTodayTabs({Loose("chrome://newtab/", "t")},
                                     TodayTabsJson({Loose("https://a.example/", "t")}))),
            (std::vector<std::string>{"chrome://newtab/"}));
  // Its id goes when the group doesn't know it.
  const SyncSpaceTabs unknown{"[]", R"([{"id": "", "link": ""}])"};
  EXPECT_EQ(SyncIds(WithSyncIds({Loose("about:blank", "t")}, Json({Loose("about:blank", "t")}),
                                unknown)),
            (std::vector<std::string>{""}));
}

TEST(PinnedRecordsTest, ABlankRecordOpensNothingButClosesNoTabItIs) {
  base::ListValue list = List(TodayTabsJson({Loose("https://x.example/", "t")}));
  list[0].GetDict().Set("link", "about:blank");
  const std::string target = base::WriteJson(list).value_or("");
  EXPECT_TRUE(WithSyncedTodayTabs({}, target).empty());
  EXPECT_EQ(Urls(WithSyncedTodayTabs({Loose("https://a.example/", "t")}, target)),
            (std::vector<std::string>{"https://a.example/"}));
  // Nor does a pinned one's take the tab's link.
  SavedTab pinned = Pinned("https://a.example/", "", "t");
  pinned.custom.pinned_url = GURL("https://a.example/");
  const std::vector<SavedTab> applied = WithSyncedPinnedTabs({pinned}, target);
  ASSERT_EQ(applied.size(), 1u);
  EXPECT_EQ(applied[0].custom.pinned_url, GURL("https://a.example/"));
  EXPECT_TRUE(WithSyncedPinnedTabs({}, target).empty());
}

TEST(PinnedRecordsTest, ATabPinnedOrUnpinnedElsewhereMovesAsItIs) {
  SavedTab reading = Loose("https://a.example/article", "a");
  reading.active = true;
  SavedTab mail = Pinned("https://mail.example/inbox", "g", "m");
  mail.custom.pinned_url = GURL("https://mail.example/");
  mail.custom.pinned_title = u"Mail";
  const std::vector<SavedTab> here = {mail, reading, Loose("https://b.example/", "b")};
  // Another device pinned the article and unpinned the mail.
  const std::vector<SavedTab> applied = WithSyncedTabs(
      here, Json({Pinned("https://a.example/", "", "a"), Loose("https://b.example/", "b"),
                  Loose("https://mail.example/", "m")}));
  EXPECT_EQ(SyncIds(applied), (std::vector<std::string>{"a", "b", "m"}));
  // Each shows the page it showed: it wasn't closed and opened again.
  EXPECT_EQ(Urls(applied),
            (std::vector<std::string>{"https://a.example/article", "https://b.example/",
                                      "https://mail.example/inbox"}));
  EXPECT_TRUE(applied[0].pinned);
  EXPECT_TRUE(applied[0].active);
  EXPECT_EQ(applied[0].custom.pinned_url, GURL("https://a.example/"));
  EXPECT_FALSE(applied[2].pinned);
  EXPECT_TRUE(applied[2].custom.pinned_url.is_empty());
  EXPECT_TRUE(applied[2].custom.pinned_title.empty());
  EXPECT_TRUE(applied[2].group_id.empty());
}

TEST(PinnedRecordsTest, ATabOfThePartThatDoesntSyncStaysThereAndIsntDoubled) {
  // Only pinned tabs sync here. Another device pinned a tab this one has among its today tabs.
  const std::vector<SavedTab> here = {Pinned("https://p.example/", "", "p"),
                                      Loose("https://a.example/", "a")};
  EXPECT_EQ(SyncIds(WithSyncedPinnedTabs(here, PinnedTabsJson({Pinned("https://a.example/", "", "a"),
                                                               Pinned("https://p.example/", "", "p")}))),
            (std::vector<std::string>{"p", "a"}));
  // And only today tabs: one unpinned elsewhere stays pinned.
  const std::vector<SavedTab> applied = WithSyncedTodayTabs(
      here, TodayTabsJson({Loose("https://a.example/", "a"), Loose("https://p.example/", "p")}));
  EXPECT_EQ(SyncIds(applied), (std::vector<std::string>{"p", "a"}));
  EXPECT_TRUE(applied[0].pinned);
}

TEST(PinnedRecordsTest, APinnedTabKeepsItsOwnTitleForItsLink) {
  // Two devices show other titles for one page (an unread count): neither takes the other's, or
  // each would send its own up again, for ever.
  SavedTab here = Pinned("https://mail.example/", "", "m");
  here.custom.pinned_url = GURL("https://mail.example/");
  here.custom.pinned_title = u"Inbox (3)";
  SavedTab theirs = here;
  theirs.custom.pinned_title = u"Inbox (4)";
  EXPECT_EQ(WithSyncedPinnedTabs({here}, PinnedTabsJson({theirs}))[0].custom.pinned_title,
            u"Inbox (3)");
  // One without a title for its link, or whose link was edited there, takes the record's.
  here.custom.pinned_title.clear();
  EXPECT_EQ(WithSyncedPinnedTabs({here}, PinnedTabsJson({theirs}))[0].custom.pinned_title,
            u"Inbox (4)");
  here.custom.pinned_title = u"Inbox (3)";
  theirs.custom.pinned_url = GURL("https://calendar.example/");
  theirs.custom.pinned_title = u"Calendar";
  EXPECT_EQ(WithSyncedPinnedTabs({here}, PinnedTabsJson({theirs}))[0].custom.pinned_title,
            u"Calendar");
}

TEST(PinnedRecordsTest, ATabWithoutItsIdYetStaysUnlessTheGroupsTabsReplaceThese) {
  const std::vector<SavedTab> here = {Pinned("https://p.example/", "", "-"),
                                      Pinned("chrome://welcome/", "", "-"),
                                      Today("https://t.example/")};
  const SyncSpaceTabs target =
      Json({Pinned("https://q.example/", "", "q"), Loose("https://u.example/", "u")});
  EXPECT_EQ(Urls(WithSyncedTabs(here, target)),
            (std::vector<std::string>{"https://q.example/", "https://p.example/",
                                      "chrome://welcome/", "https://u.example/",
                                      "https://t.example/"}));
  EXPECT_EQ(Urls(WithSyncedTabs(here, target, {.pinned = true, .today = true})),
            (std::vector<std::string>{"https://q.example/", "chrome://welcome/",
                                      "https://u.example/"}));
  // The pinned welcome page doesn't go up, as an unpinned one doesn't.
  EXPECT_EQ(List(PinnedTabsJson(here)).size(), 1u);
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
      here, TodayTabsJson({Grouped("https://a.example/", "G1"),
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
  const std::string target = TodayTabsJson({Loose("https://loose2.example/"),
             Grouped("https://a.example/", "G1", u"Holiday"),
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
  // It gets no sync id, and a window applying the records leaves it.
  EXPECT_FALSE(SyncsTodayTabAt(GURL("chrome://welcome/")));
  EXPECT_TRUE(SyncsTodayTabAt(GURL("https://a.example/")));
  // It doesn't go up.
  EXPECT_EQ(List(TodayTabsJson({Loose("chrome://welcome/"), Loose("https://a.example/")})).size(),
            1u);

  // A synced target doesn't close it here: it stays, after the synced tabs.
  SavedTab welcome = Loose("chrome://welcome/", "old");
  welcome.active = true;
  const std::vector<SavedTab> applied = WithSyncedTodayTabs(
      {welcome}, TodayTabsJson({Loose("https://a.example/")}));
  ASSERT_EQ(Urls(applied),
            (std::vector<std::string>{"https://a.example/", "chrome://welcome/"}));
  EXPECT_TRUE(applied[1].active);

  // A welcome page record an older device sent opens nothing.
  base::ListValue nodes =
      List(TodayTabsJson({Loose("https://a.example/"), Loose("https://welcome.example/", "w")}));
  ASSERT_EQ(nodes.size(), 2u);
  nodes[1].GetDict().Set("link", "chrome://welcome/");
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
      here, TodayTabsJson({here_elsewhere, there_elsewhere, new_tab}));
  ASSERT_EQ(applied.size(), 3u);
  EXPECT_EQ(applied[0].last_used, hour9 + base::Minutes(3));
  EXPECT_EQ(applied[1].last_used, hour9 + base::Hours(1));  // the record's, to the hour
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
      here, TodayTabsJson({a, b, c, Loose("https://new.example/"), d}));
  ASSERT_EQ(applied.size(), 5u);
  EXPECT_EQ(applied[0].split_id, "split1");
  EXPECT_EQ(applied[1].split_id, "split1");
  EXPECT_TRUE(applied[2].split_id.empty());
  EXPECT_TRUE(applied[4].split_id.empty());
}

TEST(PinnedRecordsTest, TabsMatchByTheirSyncIdsThenATabWithoutOneByItsLink) {
  const GURL a("https://a.example/"), b("https://b.example/"), c("https://c.example/");
  EXPECT_EQ(MatchSyncedTabs({"t1", "t2", "t3"}, {a, a, a}, {"t3", "t1", "t4"}, {a, a, b}),
            (std::vector<int>{2, 0, -1}));
  // A tab here that no synced tab is by id (without its id yet, or one sync replaced) is the
  // synced one on its link.
  EXPECT_EQ(MatchSyncedTabs({"t1", "x", ""}, {a, b, a}, {"r1", "r2", "t1"}, {b, a, c}),
            (std::vector<int>{1, 2, 0}));
  // A pinned link edited on another device: the same tab, by its id.
  EXPECT_EQ(MatchSyncedTabs({"p1", "p2"}, {a, b}, {"p1", "p2"}, {c, b}), (std::vector<int>{0, 1}));
  EXPECT_TRUE(MatchSyncedTabs({"p1"}, {a}, {}, {}).empty());
}

// The bug this fixes: following a link in a grouped tab on one device closed that tab on the
// others and opened a new one at the new page.
TEST(PinnedRecordsTest, ATodayTabThatFollowedALinkElsewhereStaysTheSameTabHere) {
  const std::vector<SavedTab> here = {
      Grouped("https://a.example/", "G1", u"Trip", "t1"),
      Grouped("https://b.example/", "G1", u"Trip", "t2")};
  const std::string target = TodayTabsJson({Grouped("https://a.example/next", "G1", u"Trip", "t1"),
             Grouped("https://b.example/", "G1", u"Trip", "t2"),
             Grouped("https://c.example/", "G1", u"Trip", "t3")});
  const std::vector<SavedTab> applied = WithSyncedTodayTabs(here, target);
  // The first tab is still here and shows its own page; the new one opens at its record's link
  // under the record's id.
  EXPECT_EQ(Urls(applied), (std::vector<std::string>{"https://a.example/", "https://b.example/",
                                                     "https://c.example/"}));
  EXPECT_EQ(SyncIds(applied), (std::vector<std::string>{"t1", "t2", "t3"}));
}

TEST(PinnedRecordsTest, ATodayTabSavedBeforeItHadAnIdIsTheSyncedOneWithItsLink) {
  // The tab here never had an id (saved by an older version, or before its first report): it is
  // the synced tab on its link, not doubled by a new one.
  SavedTab here = Today("https://a.example/");
  here.active = true;
  const std::vector<SavedTab> applied =
      WithSyncedTodayTabs({here}, TodayTabsJson({Loose("https://a.example/", "r1")}));
  ASSERT_EQ(applied.size(), 1u);
  EXPECT_EQ(applied[0].custom.sync_id, "r1");
  EXPECT_TRUE(applied[0].active);
}

TEST(PinnedRecordsTest, ATodayTabClosedElsewhereClosesHere) {
  const std::vector<SavedTab> applied = WithSyncedTodayTabs(
      {Loose("https://a.example/", "a"), Loose("https://b.example/", "b")},
      TodayTabsJson({Loose("https://b.example/", "b")}));
  EXPECT_EQ(Urls(applied), (std::vector<std::string>{"https://b.example/"}));
}

}  // namespace
}  // namespace lb

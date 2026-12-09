// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/mirror_rules.h"

#include <map>
#include <string>
#include <vector>

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

base::Value Visit(const std::string& title) {
  return base::Value(base::DictValue().Set("url", "https://a.example/").Set("title", title));
}

TEST(AddedKeysTest, AnExtensionInstalledAgainIsAdded) {
  // Removed on another computer (its record deleted), then installed here again: it is new to
  // what last went up or came down, so its record is revived rather than lost to the delete.
  const std::string known = R"({"aaaa": {"name": "Ext A"}})";
  const std::string local = R"({"aaaa": {"name": "Ext A"}, "bbbb": {"name": "Ext B"}})";
  EXPECT_EQ(AddedKeys(known, local), std::vector<std::string>{"bbbb"});
}

TEST(AddedKeysTest, ChangedAndUnchangedKeysArentAdded) {
  EXPECT_TRUE(AddedKeys(R"({"a": 1})", R"({"a": 2})").empty());
  EXPECT_TRUE(AddedKeys(R"({"a": 1, "b": 2})", R"({"a": 1})").empty());
  EXPECT_EQ(AddedKeys("{}", R"({"a": 1, "b": 2})"), (std::vector<std::string>{"a", "b"}));
  EXPECT_EQ(AddedKeys("not json", R"({"a": 1})"), std::vector<std::string>{"a"});
  EXPECT_TRUE(AddedKeys("{}", "not json").empty());
}

TEST(HistoryVisitsTest, ATitleChangeDoesntAddAVisit) {
  HistoryVisits visits;
  EXPECT_TRUE(visits.Set("k", Visit("Old")));
  // The same visit with a new title: only its title changes here.
  EXPECT_FALSE(visits.Set("k", Visit("New")));
  EXPECT_EQ(*visits.visits().FindDict("k")->FindString("title"), "New");
}

TEST(HistoryVisitsTest, AVisitReadHereIsntAddedAgain) {
  HistoryVisits visits;
  base::DictValue read;
  read.Set("k", Visit("Here"));
  ASSERT_TRUE(visits.Read(visits.ReadStarted(), std::move(read)));
  EXPECT_TRUE(visits.loaded());
  EXPECT_FALSE(visits.Set("k", Visit("Renamed")));
  EXPECT_TRUE(visits.Set("other", Visit("New")));
}

TEST(HistoryVisitsTest, AReadOlderThanTheMirrorsOwnChangeIsReadAgain) {
  // A read that started before a visit was added from the records doesn't have it; taking it
  // would make the visit look removed here, and every device would expire it.
  HistoryVisits visits;
  const int started = visits.ReadStarted();
  visits.Set("applied", Visit("From another device"));
  EXPECT_FALSE(visits.Read(started, base::DictValue()));
  EXPECT_TRUE(visits.visits().contains("applied"));
  EXPECT_FALSE(visits.loaded());
  // A read that starts after it is taken.
  base::DictValue later;
  later.Set("applied", Visit("From another device"));
  EXPECT_TRUE(visits.Read(visits.ReadStarted(), std::move(later)));
  EXPECT_TRUE(visits.loaded());
}

TEST(HistoryVisitsTest, ARemovalAlsoMakesOlderReadsStale) {
  HistoryVisits visits;
  base::DictValue read;
  read.Set("k", Visit("A"));
  visits.Read(visits.ReadStarted(), read.Clone());
  const int started = visits.ReadStarted();
  visits.Remove("k");
  EXPECT_FALSE(visits.Read(started, std::move(read)));
  EXPECT_FALSE(visits.visits().contains("k"));
}

TEST(AppliedItemsTest, AnAppliedItemShowsUntilTheModelHasIt) {
  const base::Time now = base::Time::Now();
  AppliedItems applied;
  applied.Set("a", base::Value("new"), now);
  base::DictValue model;
  model.Set("a", "old");
  model.Set("b", "kept");
  // The model hasn't saved it yet: the mirror sees what it applied, not a local edit back.
  base::DictValue seen = applied.Overlay(model.Clone(), now + base::Seconds(1));
  EXPECT_EQ(*seen.FindString("a"), "new");
  EXPECT_EQ(*seen.FindString("b"), "kept");
  EXPECT_FALSE(applied.empty());
  // Saved: the model's own value from then on.
  model.Set("a", "new");
  applied.Overlay(model.Clone(), now + base::Seconds(2));
  EXPECT_TRUE(applied.empty());
  model.Set("a", "edited here");
  EXPECT_EQ(*applied.Overlay(model.Clone(), now + base::Seconds(3)).FindString("a"),
            "edited here");
}

TEST(AppliedItemsTest, ARemovedItemIsGoneUntilTheModelLosesIt) {
  const base::Time now = base::Time::Now();
  AppliedItems applied;
  applied.Removed("a", now);
  base::DictValue model;
  model.Set("a", "still here");
  EXPECT_FALSE(applied.Overlay(model.Clone(), now).contains("a"));
  EXPECT_FALSE(applied.empty());
  EXPECT_TRUE(applied.Overlay(base::DictValue(), now).empty());
  EXPECT_TRUE(applied.empty());
}

TEST(AppliedItemsTest, WhatTheModelNeverTakesIsntHeldForever) {
  const base::Time now = base::Time::Now();
  AppliedItems applied;
  applied.Set("a", base::Value("new"), now);
  base::DictValue model;
  model.Set("a", "kept its own");
  const base::DictValue seen =
      applied.Overlay(model.Clone(), now + AppliedItems::kHeldFor + base::Seconds(1));
  EXPECT_EQ(*seen.FindString("a"), "kept its own");
  EXPECT_TRUE(applied.empty());
}

TEST(ExtensionInstallsTest, AFailedInstallStaysListedAndIsTriedAgain) {
  // A failed install must not look like an extension removed here: its record would be deleted
  // and every other device would uninstall it.
  ExtensionInstalls installs;
  EXPECT_TRUE(installs.Start("id", "Ext"));
  EXPECT_FALSE(installs.Start("id", "Ext"));  // on its way
  installs.Ended("id", /*installed=*/false);
  EXPECT_TRUE(installs.Has("id"));
  EXPECT_EQ(installs.listed().at("id"), "Ext");
  ASSERT_TRUE(installs.has_failed());
  const std::map<std::string, std::string> again = installs.TakeFailed();
  EXPECT_EQ(again, (std::map<std::string, std::string>{{"id", "Ext"}}));
  EXPECT_FALSE(installs.has_failed());
  EXPECT_TRUE(installs.Has("id"));
  EXPECT_TRUE(installs.Start("id", "Ext"));
  installs.Ended("id", /*installed=*/true);
  EXPECT_FALSE(installs.Has("id"));
}

TEST(ExtensionInstallsTest, AFailedOneCanStartAgainBeforeItIsTaken) {
  ExtensionInstalls installs;
  installs.Start("id", "Ext");
  installs.Ended("id", false);
  EXPECT_TRUE(installs.Start("id", "Ext"));
  EXPECT_FALSE(installs.has_failed());
}

TEST(ExtensionInstallsTest, ARemovedRecordForgetsIt) {
  ExtensionInstalls installs;
  installs.Start("id", "Ext");
  installs.Ended("id", false);
  installs.Forget("id");
  EXPECT_FALSE(installs.Has("id"));
  EXPECT_FALSE(installs.has_failed());
  installs.Ended("id", false);  // an install that ends after: nothing
  EXPECT_FALSE(installs.Has("id"));
}

}  // namespace
}  // namespace lb

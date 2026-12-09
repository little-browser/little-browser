// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/tab_sync_ids.h"

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

TabCustom WithId() {
  TabCustom custom;
  custom.name = u"Notes";
  custom.sync_id = "tab-1";
  return custom;
}

TEST(TabSyncIdsTest, AnOpenTodayTabKeepsItsId) {
  EXPECT_EQ(TabCustomForSync(WithId(), /*pinned=*/false, /*reopened=*/false), WithId());
}

TEST(TabSyncIdsTest, APinnedTabHasNoTodayId) {
  // Unpinned later, it gets a new one, not the one deleted when it was pinned.
  const TabCustom custom = TabCustomForSync(WithId(), /*pinned=*/true, /*reopened=*/false);
  EXPECT_TRUE(custom.sync_id.empty());
  EXPECT_EQ(custom.name, u"Notes");
}

TEST(TabSyncIdsTest, AReopenedTabStartsOver) {
  // ⌘⇧T: its record was deleted when it closed.
  const TabCustom custom = TabCustomForSync(WithId(), /*pinned=*/false, /*reopened=*/true);
  EXPECT_TRUE(custom.sync_id.empty());
  EXPECT_EQ(custom.name, u"Notes");
  EXPECT_TRUE(TabCustomForSync(WithId(), /*pinned=*/true, /*reopened=*/true).sync_id.empty());
}

}  // namespace
}  // namespace lb

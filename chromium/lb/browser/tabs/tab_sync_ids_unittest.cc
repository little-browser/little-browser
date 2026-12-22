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

TEST(TabSyncIdsTest, AnOpenTabKeepsItsId) {
  EXPECT_EQ(TabCustomForSync(WithId(), /*reopened=*/false), WithId());
}

TEST(TabSyncIdsTest, AReopenedTabStartsOver) {
  // ⌘⇧T: its record was deleted when it closed.
  const TabCustom custom = TabCustomForSync(WithId(), /*reopened=*/true);
  EXPECT_TRUE(custom.sync_id.empty());
  EXPECT_EQ(custom.name, u"Notes");
}

}  // namespace
}  // namespace lb

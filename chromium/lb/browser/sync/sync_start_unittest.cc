// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_start.h"

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

TEST(SyncStartTest, NothingGoesUpWhileSyncIsOff) {
  SyncStart start;
  EXPECT_FALSE(start.Update(false));
  EXPECT_FALSE(start.started());
}

TEST(SyncStartTest, TheLocalCopyGoesUpOnceWhileSyncStaysOn) {
  SyncStart start;
  EXPECT_TRUE(start.Update(true));
  EXPECT_TRUE(start.started());
  EXPECT_FALSE(start.Update(true));
  EXPECT_TRUE(start.started());
}

TEST(SyncStartTest, SyncOnAgainSendsTheLocalCopyAgain) {
  // Turned off, then on again or joined to another group: the new group hasn't seen this
  // device's copy, so it goes up before the group's comes back.
  SyncStart start;
  EXPECT_TRUE(start.Update(true));
  EXPECT_FALSE(start.Update(false));
  EXPECT_FALSE(start.started());
  EXPECT_TRUE(start.Update(true));
  EXPECT_TRUE(start.started());
}

constexpr char kTabsOfA[] = "today_tab|space|\"a\"";

TEST(MirrorTargetsTest, ATargetAskedForWithNothingSentSinceIsCurrent) {
  MirrorTargets targets;
  EXPECT_TRUE(targets.Current(kTabsOfA, targets.Asked(kTabsOfA)));
  targets.Exported(kTabsOfA);
  EXPECT_TRUE(targets.Current(kTabsOfA, targets.Asked(kTabsOfA)));
}

TEST(MirrorTargetsTest, ATargetAskedForBeforeTheCopyWentUpIsNot) {
  // Asked for, then a tab opened here went up: the target doesn't have it.
  MirrorTargets targets;
  const int asked = targets.Asked(kTabsOfA);
  targets.Exported(kTabsOfA);
  EXPECT_FALSE(targets.Current(kTabsOfA, asked));
  // Nor once the copy went up again.
  targets.Exported(kTabsOfA);
  EXPECT_FALSE(targets.Current(kTabsOfA, asked));
}

TEST(MirrorTargetsTest, ATargetAskedForBeforeADeleteIsNot) {
  // Asked for, then a profile was deleted here: the target still has it, and applying it would
  // make the profile again.
  MirrorTargets targets;
  const int asked = targets.Asked("profile||");
  targets.Deleted();
  EXPECT_FALSE(targets.Current("profile||", asked));
  EXPECT_TRUE(targets.Current("profile||", targets.Asked("profile||")));
}

TEST(MirrorTargetsTest, AnotherMirrorsCopyGoingUpLeavesATargetCurrent) {
  MirrorTargets targets;
  const int asked = targets.Asked(kTabsOfA);
  targets.Exported("today_tab|space|\"b\"");
  targets.Exported("setting|profile|\"p\"");
  EXPECT_TRUE(targets.Current(kTabsOfA, asked));
}

}  // namespace
}  // namespace lb

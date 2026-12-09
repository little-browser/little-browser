// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/sync/sync_dialog_rules.h"

#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

TEST(SyncDialogRulesTest, ThePageIsDrawnAgainAtEveryChange) {
  EXPECT_EQ(OnSyncDialogChange({}, /*in_no_group=*/false), SyncDialogOnChange::kRedraw);
  EXPECT_EQ(OnSyncDialogChange({}, /*in_no_group=*/true), SyncDialogOnChange::kRedraw);
}

TEST(SyncDialogRulesTest, WhatIsUnderWayStays) {
  for (bool in_no_group : {false, true}) {
    EXPECT_EQ(OnSyncDialogChange({.adding = true}, in_no_group), SyncDialogOnChange::kStay);
    EXPECT_EQ(OnSyncDialogChange({.joining = true}, in_no_group), SyncDialogOnChange::kStay);
    EXPECT_EQ(OnSyncDialogChange({.asking = true}, in_no_group), SyncDialogOnChange::kStay);
  }
}

TEST(SyncDialogRulesTest, WhyAddingOrJoiningFailedStaysUntilAnswered) {
  // The next check's change mustn't take the reason and Show a new code away.
  EXPECT_EQ(OnSyncDialogChange({.showing_result = true}, /*in_no_group=*/false),
            SyncDialogOnChange::kStay);
  EXPECT_EQ(OnSyncDialogChange({.showing_result = true}, /*in_no_group=*/true),
            SyncDialogOnChange::kStay);
}

TEST(SyncDialogRulesTest, LeavingWaitsUntilInNoGroup) {
  EXPECT_EQ(OnSyncDialogChange({.asking = true, .leaving = true}, /*in_no_group=*/false),
            SyncDialogOnChange::kStay);
  EXPECT_EQ(OnSyncDialogChange({.leaving = true}, /*in_no_group=*/false),
            SyncDialogOnChange::kStay);
}

TEST(SyncDialogRulesTest, LeavingGoesOnToJoiningOnceOffOrRemoved) {
  // Off, or removed by another device while leaving: either way it joins the other group.
  EXPECT_EQ(OnSyncDialogChange({.asking = true, .leaving = true}, /*in_no_group=*/true),
            SyncDialogOnChange::kJoin);
}

}  // namespace
}  // namespace lb

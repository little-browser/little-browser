// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/lifetime/quit_warning.h"

#include "components/prefs/testing_pref_service.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

TEST(QuitWarningTest, OnByDefaultInLocalState) {
  TestingPrefServiceSimple prefs;
  RegisterQuitWarningPrefs(prefs.registry());
  EXPECT_TRUE(prefs.GetBoolean(kWarnBeforeQuittingPref));
  // The name is the saved form: it never changes.
  EXPECT_STREQ(kWarnBeforeQuittingPref, "lb.warn_before_quitting");
}

TEST(QuitWarningTest, AsksWhileTheWarningIsOn) {
  EXPECT_EQ(QuitActionFor(/*warn_before_quitting=*/true, /*asking=*/false), QuitAction::kAsk);
  EXPECT_EQ(QuitActionFor(/*warn_before_quitting=*/false, /*asking=*/false), QuitAction::kQuit);
}

TEST(QuitWarningTest, TheKeyAgainWhileAskingDoesNothing) {
  // Not a second question, and not a quit past the open one.
  EXPECT_EQ(QuitActionFor(true, /*asking=*/true), QuitAction::kNothing);
  EXPECT_EQ(QuitActionFor(false, /*asking=*/true), QuitAction::kNothing);
}

}  // namespace
}  // namespace lb

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/unlock/locked_commands.h"

#include "chrome/app/chrome_command_ids.h"
#include "lb/browser/ui/lb_command_ids.h"
#include "testing/gtest/include/gtest/gtest.h"

namespace lb {
namespace {

TEST(LockedCommandsTest, OnlyLeavingWorks) {
  for (int command : {IDC_EXIT, IDC_CLOSE_WINDOW, IDC_MINIMIZE_WINDOW}) {
    EXPECT_TRUE(CommandWorksWhileLocked(command)) << command;
  }
  int others = 0;
  // Every command id, Chromium's and ours.
  for (int command = 33000; command < 58000; ++command) {
    others += CommandWorksWhileLocked(command);
  }
  EXPECT_EQ(others, 3);
  // What would show a page, or close one: closing a tab is a change to what is under the cover.
  for (int command : {IDC_CLOSE_TAB, IDC_NEW_TAB, IDC_NEW_WINDOW, IDC_NEW_INCOGNITO_WINDOW,
                      IDC_FOCUS_LOCATION, IDC_SHOW_HISTORY, IDC_DEV_TOOLS, IDC_PRINT, IDC_ABOUT,
                      IDC_OPTIONS, IDC_TASK_MANAGER, IDC_NEW_LITTLE_WINDOW,
                      IDC_LB_SPACES_MENU_FIRST}) {
    EXPECT_FALSE(CommandWorksWhileLocked(command)) << command;
  }
}

TEST(LockedCommandsTest, AHiddenWindowGetsNoKey) {
  for (char16_t key : {u'\r', u'\x03', u' '}) {
    EXPECT_EQ(KeyWhileLocked(key, false), LockedKey::kAsk);
    EXPECT_EQ(KeyWhileLocked(key, true), LockedKey::kNowhere);
  }
  for (char16_t key : {u'q', u'h', u'm', u'w', u'`'}) {
    EXPECT_EQ(KeyWhileLocked(key, true), LockedKey::kMenu);
    EXPECT_EQ(KeyWhileLocked(key, false), LockedKey::kNowhere);
  }
  // Copy, paste, a new tab, Escape and a letter.
  for (char16_t key : {u'c', u'v', u't', u'\x1b', u'a', u'\0'}) {
    EXPECT_EQ(KeyWhileLocked(key, true), LockedKey::kNowhere);
    EXPECT_EQ(KeyWhileLocked(key, false), LockedKey::kNowhere);
  }
}

}  // namespace
}  // namespace lb

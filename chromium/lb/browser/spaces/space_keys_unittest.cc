// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/spaces/space_keys.h"

#include "testing/gtest/include/gtest/gtest.h"
#include "ui/events/event_constants.h"

namespace lb {
namespace {

TEST(SpaceKeysTest, MacUsesCtrlAndCtrlOption) {
  EXPECT_EQ(SpaceNumberModifiers(/*mac=*/true), ui::EF_CONTROL_DOWN);
  EXPECT_EQ(SpaceArrowModifiers(/*mac=*/true), ui::EF_CONTROL_DOWN | ui::EF_ALT_DOWN);
}

TEST(SpaceKeysTest, LinuxStaysClearOfTabsAndWorkspaces) {
  EXPECT_EQ(SpaceNumberModifiers(/*mac=*/false), ui::EF_CONTROL_DOWN | ui::EF_SHIFT_DOWN);
  EXPECT_EQ(SpaceArrowModifiers(/*mac=*/false), ui::EF_ALT_DOWN | ui::EF_SHIFT_DOWN);
  // Neither is Chromium's tab selection (Ctrl or Alt alone with 1…9) nor the desktops' workspace
  // keys with an arrow: Ctrl+Alt switches workspaces, Ctrl+Shift+Alt moves the window to another.
  EXPECT_NE(SpaceNumberModifiers(false), ui::EF_CONTROL_DOWN);
  EXPECT_NE(SpaceNumberModifiers(false), ui::EF_ALT_DOWN);
  EXPECT_NE(SpaceArrowModifiers(false), ui::EF_CONTROL_DOWN | ui::EF_ALT_DOWN);
  EXPECT_NE(SpaceArrowModifiers(false),
            ui::EF_CONTROL_DOWN | ui::EF_SHIFT_DOWN | ui::EF_ALT_DOWN);
}

}  // namespace
}  // namespace lb

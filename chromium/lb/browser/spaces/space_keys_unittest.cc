// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/spaces/space_keys.h"

#include "testing/gtest/include/gtest/gtest.h"
#include "ui/base/accelerators/accelerator.h"
#include "ui/events/event_constants.h"
#include "ui/events/keycodes/keyboard_codes.h"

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

TEST(SpaceKeysTest, EveryRegisteredKeyAsksForASpace) {
  for (bool mac : {true, false}) {
    const std::vector<ui::Accelerator> keys = SpaceKeyAccelerators(mac);
    ASSERT_EQ(keys.size(), 11u);
    for (size_t i = 0; i < 9; ++i) {
      EXPECT_EQ(SpaceKeyFor(keys[i], mac), SpaceKey{.index = i});
    }
    EXPECT_EQ(SpaceKeyFor(keys[9], mac), SpaceKey{.step = -1});
    EXPECT_EQ(SpaceKeyFor(keys[10], mac), SpaceKey{.step = 1});
  }
}

TEST(SpaceKeysTest, OtherKeysAskForNone) {
  const int number = SpaceNumberModifiers(true);
  EXPECT_FALSE(SpaceKeyFor(ui::Accelerator(ui::VKEY_0, number), true));
  EXPECT_FALSE(SpaceKeyFor(ui::Accelerator(ui::VKEY_1, ui::EF_COMMAND_DOWN), true));
  EXPECT_FALSE(SpaceKeyFor(ui::Accelerator(ui::VKEY_1, number | ui::EF_SHIFT_DOWN), true));
  EXPECT_FALSE(SpaceKeyFor(ui::Accelerator(ui::VKEY_LEFT, number), true));
  EXPECT_FALSE(SpaceKeyFor(ui::Accelerator(ui::VKEY_UP, SpaceArrowModifiers(true)), true));
  EXPECT_FALSE(SpaceKeyFor(ui::Accelerator(ui::VKEY_ESCAPE, ui::EF_NONE), true));
  // Letting go of the key isn't another press.
  EXPECT_FALSE(
      SpaceKeyFor(ui::Accelerator(ui::VKEY_1, number, ui::Accelerator::KeyState::RELEASED), true));
}

TEST(SpaceKeysTest, TheSpaceAKeySwitchesTo) {
  EXPECT_EQ(SpaceForKey({.index = 2}, 0, 3), 2u);
  EXPECT_EQ(SpaceForKey({.index = 3}, 0, 3), std::nullopt);  // no fourth space
  EXPECT_EQ(SpaceForKey({.step = 1}, 0, 3), 1u);
  EXPECT_EQ(SpaceForKey({.step = -1}, 2, 3), 1u);
  EXPECT_EQ(SpaceForKey({.step = 1}, 2, 3), 0u);  // around the ends
  EXPECT_EQ(SpaceForKey({.step = -1}, 0, 3), 2u);
  EXPECT_EQ(SpaceForKey({.step = 1}, 0, 1), 0u);
  EXPECT_EQ(SpaceForKey({.step = 1}, 0, 0), std::nullopt);
  EXPECT_EQ(SpaceForKey({.index = 0}, 0, 0), std::nullopt);
}

// A window whose space sync deleted counts as showing the first one: its key still switches there.
TEST(SpaceKeysTest, TheActiveSpacesOwnKeyStillNamesIt) {
  EXPECT_EQ(SpaceForKey({.index = 0}, 0, 3), 0u);
  EXPECT_EQ(SpaceForKey({.index = 1}, 1, 3), 1u);
}

}  // namespace
}  // namespace lb

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/lock/lock_windows.h"

namespace lb {

// Linux has no unlock to ask for (system_unlock.h), so the browser never locks there.

void HideAppWindowsBut(base::RepeatingCallback<std::vector<gfx::NativeWindow>()> covered,
                       base::RepeatingClosure ask) {}
void ShowAppWindows() {}
void WatchOpenMenus() {}
std::vector<gfx::NativeWindow> AppWindowsInSightForDemo() {
  return {};
}
bool HiddenWindowsOutOfReachForDemo() {
  return true;
}
void PressReturnForDemo(gfx::NativeWindow window) {}
void ClickForDemo(gfx::NativeWindow window, const gfx::Point& on_screen) {}
bool LockClosesMenuForDemo(base::OnceClosure lock) {
  return false;
}
bool LockEndsQuestionForDemo(base::OnceClosure lock) {
  return false;
}
bool HasKeyboardForDemo(gfx::NativeWindow window) {
  return false;
}
std::vector<std::u16string> WorkingMenuItemsForDemo() {
  return {};
}
std::u16string NowPlayingForDemo() {
  return std::u16string();
}
bool IsInAnotherProcess(views::Widget* widget) {
  return false;
}
void SetPageMenusHidden(bool hidden) {}
bool PageMenusHiddenForDemo() {
  return false;
}
bool DisplayKeptOn() {
  return false;
}
bool AppIsInFront() {
  return false;
}
void WatchAppFront(base::RepeatingClosure on_front, base::RepeatingClosure on_back) {}

}  // namespace lb

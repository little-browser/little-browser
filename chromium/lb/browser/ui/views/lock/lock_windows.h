// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_LOCK_LOCK_WINDOWS_H_
#define LB_BROWSER_UI_VIEWS_LOCK_LOCK_WINDOWS_H_

#include <string>
#include <vector>

#include "base/functional/callback.h"
#include "ui/gfx/geometry/point.h"
#include "ui/gfx/native_ui_types.h"

namespace views {
class Widget;
}  // namespace views

namespace lb {

// What the lock screen (lock_screen.h) needs of the platform's windows, menus and power.

// While the browser is locked, keeps every window of the app out of sight, out of reach and out of
// what screen readers read, whatever opens or shows itself meanwhile: all but the ones `covered`
// answers (which show the lock screen), a video popped out, and a question asked since then about
// quitting or closing a window. Open menus close, and windows in the Dock lose their picture. What
// is hidden may stay the key window, as a sheet does, but nothing in it has the keyboard, and a
// window under a sheet takes no clicks: `ask` runs for a press of Return on the one or a click on
// the other. ShowAppWindows brings everything back as it was, and the windows that changed
// meanwhile as they would be now.
void HideAppWindowsBut(base::RepeatingCallback<std::vector<gfx::NativeWindow>()> covered,
                       base::RepeatingClosure ask);
void ShowAppWindows();
// Knows of every menu opened from now on, for HideAppWindowsBut to close: called before the first.
void WatchOpenMenus();
// The app's windows in sight, and whether any out of sight could still be used, for the demo.
std::vector<gfx::NativeWindow> AppWindowsInSightForDemo();
bool HiddenWindowsOutOfReachForDemo();
// Presses Return in `window`, or clicks in it, at a point of the screen.
void PressReturnForDemo(gfx::NativeWindow window);
void ClickForDemo(gfx::NativeWindow window, const gfx::Point& on_screen);

// Opens a menu as a page does, runs `lock` under it, and answers whether that closed it.
bool LockClosesMenuForDemo(base::OnceClosure lock);
// Asks a question the whole app waits for (lock_question_mac.h), runs `lock` under it, and answers
// whether that ended it.
bool LockEndsQuestionForDemo(base::OnceClosure lock);
// Whether typing goes to something in `window`.
bool HasKeyboardForDemo(gfx::NativeWindow window);

// The names of the menu bar's items that work now, and of what the system's media controls say
// plays, for the demo.
std::vector<std::u16string> WorkingMenuItemsForDemo();
std::u16string NowPlayingForDemo();

// Whether `widget`'s window is another process's, as an installed site's is: HideAppWindowsBut
// doesn't reach the windows over it.
bool IsInAnotherProcess(views::Widget* widget);

// Takes the menus that name pages or spaces out of the menu bar, or puts them back.
void SetPageMenusHidden(bool hidden);
bool PageMenusHiddenForDemo();

// Whether the browser keeps the display on, as a playing video does.
bool DisplayKeptOn();

// Whether the app is in front. `on_front` runs as it comes there and `on_back` as it goes; once
// set, they stay for the life of the app.
bool AppIsInFront();
void WatchAppFront(base::RepeatingClosure on_front, base::RepeatingClosure on_back);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_LOCK_LOCK_WINDOWS_H_

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_LOCK_LOCK_SCREEN_H_
#define LB_BROWSER_UI_VIEWS_LOCK_LOCK_SCREEN_H_

#include <string>

#include "base/functional/callback_forward.h"

class BrowserWindowInterface;

namespace lb {

// The browser's lock on the desktop (docs/ux.md "Device unlock", docs/design.md §7.14): while
// lb::BrowserLock is locked, every browser window shows only the lock screen, the app's other
// windows are out of sight, and only a few commands work (locked_commands.h). Chromium's hooks are
// in desktop/patches/lb/browser-lock-ui.patch and browser-lock-mac.patch.

// Whether the browser is locked now. Before the browser has its preferences, it isn't.
bool IsBrowserLocked();
// Whether `command_id` may run now, from a key, a menu or the Dock.
bool CommandWorksNow(int command_id);
// The title of every window while it is locked.
std::u16string LockedWindowTitle();

// Starts the lock as the browser does, before it has a window: a browser that starts with none has
// menus too.
void StartBrowserLock();
// `browser`'s window is about to show: covered first when the browser is locked.
void CoverWindowIfLocked(BrowserWindowInterface* browser);

// Runs `task` now, or once the browser is unlocked: a link from another app, a notice. Dropped if
// the browser quits before.
void RunWhenUnlocked(base::OnceClosure task);
// The same for what the user did outside the browser's windows (a link in another app, a
// notification): a locked browser asks for the unlock at once.
void AskToUnlockFor(base::OnceClosure task);
// Looks at the time, and locks the browser if it is up; whether it is locked now. For where the
// lock's own timer doesn't run (lock_question_mac.h).
bool LockIfDue();
// Runs `changed` each time the browser locks or opens, for as long as it runs.
void RunOnLockChange(base::RepeatingClosure changed);

// --lb-sidebar-demo=lock: turns the lock on, with a stand-in for the system's dialog
// (demo_unlock.h), locks, and logs whether any window, title or menu still names a page, which
// commands work, that a refused unlock leaves it locked, that everything is back after one, and
// that Settings' row changes it only with the unlock. =lock-start does it in a profile that has
// the lock on, whose browser has to be locked as it starts.
void RunLockDemo(BrowserWindowInterface* browser, bool locked_at_start);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_LOCK_LOCK_SCREEN_H_

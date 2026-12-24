// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UNLOCK_LOCKED_COMMANDS_H_
#define LB_BROWSER_UNLOCK_LOCKED_COMMANDS_H_

namespace lb {

// Whether the command works while the browser is locked (docs/ux.md "Device unlock"): only what
// shows and changes nothing in it, quitting, and closing or minimising a window. Every other one,
// Chromium's new ones too, waits for the unlock. Unit tested in locked_commands_unittest.cc.
bool CommandWorksWhileLocked(int command_id);

// What a key does that comes to a window put out of sight, as a dialog that was open when the
// browser locked keeps the keyboard: it asks for the unlock (Return and Space, as on the Unlock
// button), goes to the menu bar, where only the commands above work (with Command, on a Mac), or
// nowhere, never to the window.
enum class LockedKey { kAsk, kMenu, kNowhere };
LockedKey KeyWhileLocked(char16_t key, bool command);

}  // namespace lb

#endif  // LB_BROWSER_UNLOCK_LOCKED_COMMANDS_H_

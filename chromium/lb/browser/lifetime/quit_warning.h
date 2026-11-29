// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_LIFETIME_QUIT_WARNING_H_
#define LB_BROWSER_LIFETIME_QUIT_WARNING_H_

class PrefRegistrySimple;

namespace lb {

// Linux's "Warn before quitting" (docs/desktop-ui.md "Quit warning"): while it is on, a quit the
// user asks for (Ctrl+Shift+Q, the ⋮ menu's Exit) asks first, as macOS's does with Chromium's own
// pref (confirm-every-quit.patch). Local State, on by default; Settings › Appearance turns it off
// and on, as does the dialog's "Quit and Don't Ask Again".
inline constexpr char kWarnBeforeQuittingPref[] = "lb.warn_before_quitting";

// Registers kWarnBeforeQuittingPref in Local State.
void RegisterQuitWarningPrefs(PrefRegistrySimple* registry);

// What a quit the user asks for does: quit at once, ask first, or nothing while the question is
// already open (the key pressed again).
enum class QuitAction { kQuit, kAsk, kNothing };
QuitAction QuitActionFor(bool warn_before_quitting, bool asking);

}  // namespace lb

#endif  // LB_BROWSER_LIFETIME_QUIT_WARNING_H_

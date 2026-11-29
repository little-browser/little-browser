// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_LIFETIME_QUIT_DIALOG_H_
#define LB_BROWSER_UI_VIEWS_LIFETIME_QUIT_DIALOG_H_

class BrowserWindowInterface;

namespace lb {

// Linux: a quit the user asks for (IDC_EXIT: Ctrl+Shift+Q, the ⋮ menu's Exit), by
// lb::QuitActionFor: quits at once, or asks "Quit Little Browser?" over `browser`'s window
// (Quit / Cancel / Quit and Don't Ask Again, which turns lb::kWarnBeforeQuittingPref off), or does
// nothing while it is asking. Exits that are already decided (restarts, chrome://quit, signals,
// logout) don't come here: they don't run IDC_EXIT. lb::HandleCommandFirst routes IDC_EXIT here.
void QuitAskingFirst(BrowserWindowInterface* browser);

// The question's buttons, for --lb-sidebar-demo=quit-warning: whether it is open, and choosing
// one of them as a click does. False when it isn't open.
bool IsQuitQuestionOpenForTesting();
enum class QuitAnswer { kQuit, kCancel, kQuitAndDontAskAgain };
bool AnswerQuitQuestionForTesting(QuitAnswer answer);

// --lb-sidebar-demo=quit-warning: the warning is on by default; Exit asks; Exit again while it
// asks opens no second question and doesn't quit; Cancel closes it and the browser keeps running.
// (The Quit buttons would end the run, so lb::QuitActionFor's unit tests cover the rest.)
void RunQuitWarningDemo(BrowserWindowInterface* browser);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_LIFETIME_QUIT_DIALOG_H_

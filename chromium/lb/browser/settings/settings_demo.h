// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SETTINGS_SETTINGS_DEMO_H_
#define LB_BROWSER_SETTINGS_SETTINGS_DEMO_H_

#include <string>

class BrowserWindowInterface;

namespace lb {

// --lb-sidebar-demo=settings-pages: opens Settings' profile page and its autofill page in a tab,
// reads the text each shows (hidden rows left out) and logs, once, "lb demo: settings-pages PASS
// ..." or "... FAIL ...": the first must be called "Profiles", with no "Google" in it, and the
// second "Autofill", with no passwords, Password Manager or "Related services"
// (desktop/patches/lb/settings-no-google-ui.patch). Chromium's password manager is nowhere else
// either (no-password-manager.patch): the ⋮ menu's submenu is "Autofill", with Payment methods
// and nothing about passwords, chrome://password-manager is neither served nor listed, the
// address bar has no "Manage passwords" action, Delete browsing data's dialog and Safety Hub
// say nothing of passwords, and a password field's right-click menu, on a page from disk, has no
// "Import passwords". Then the About page: its "Check for Updates…"
// button must be there, labelled, and shown exactly when the updater runs, as the page's
// lbCanCheckForUpdates says (desktop/patches/lb/check-for-updates-ui.patch). Returns false for
// any other mode.
// --lb-sidebar-demo=spaces-settings: Settings › Spaces lists every space and the menu has Spaces,
// and Profiles in place of Profile; on the page, the first space's down button moves it below the
// second, a name typed in its row renames it and a colour chosen there colours it (all in Local
// State, the list following); Settings › Profiles lists the one profile as this window's, without
// Delete. It puts the spaces back as they were.
// --lb-sidebar-demo=profiles: Settings opened at its top shows Profiles, selected in its menu.
// Through the page: New profile, named "Clients", makes a profile with a space of its own; the list
// shows both, this window's marked; the new one's page offers import, all of its settings and
// Delete, and a name typed there renames it; all of its settings opens Settings in a window of
// that profile; Delete asks, and Delete in the question deletes it: it leaves the list with its
// spaces, its windows close, and the page is back on the list, with one profile.
// --lb-sidebar-demo=settings-sync: Settings' menu has Sync, and clicking it opens the sync dialog
// while Settings stays on its page (--lb-ui-snapshot-spaces-settings captures the page,
// --lb-ui-snapshot-dialog the dialog).
bool MaybeRunSettingsDemo(BrowserWindowInterface* browser, const std::string& mode);

}  // namespace lb

#endif  // LB_BROWSER_SETTINGS_SETTINGS_DEMO_H_

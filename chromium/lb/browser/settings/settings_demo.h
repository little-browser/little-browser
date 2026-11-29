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
// ..." or "... FAIL ...": the first must be called "Profile", with no "Google" in it, and the
// second "Autofill", with no passwords, Password Manager or "Related services"
// (desktop/patches/lb/settings-no-google-ui.patch). Then the About page: its "Check for Updates…"
// button must be there, labelled, and shown exactly when the updater runs, as the page's
// lbCanCheckForUpdates says (desktop/patches/lb/check-for-updates-ui.patch). Returns false for
// any other mode.
bool MaybeRunSettingsDemo(BrowserWindowInterface* browser, const std::string& mode);

}  // namespace lb

#endif  // LB_BROWSER_SETTINGS_SETTINGS_DEMO_H_

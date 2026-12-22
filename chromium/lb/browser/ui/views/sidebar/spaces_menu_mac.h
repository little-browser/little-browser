// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_SIDEBAR_SPACES_MENU_MAC_H_
#define LB_BROWSER_UI_VIEWS_SIDEBAR_SPACES_MENU_MAC_H_

class BrowserWindowInterface;

#ifdef __OBJC__
@class NSMenuItem;
#else
class NSMenuItem;
#endif

namespace lb {

// The macOS menu bar's Spaces menu, in place of Chromium's Profiles menu
// (patches/lb/spaces-menu-mac.patch): the Spaces menu (spaces_menu_model.h) of the front window
// with spaces, or, with a little window in front, of the one its page would open in, built each
// time it opens. It shows the spaces' keys (Ctrl+1…9) but leaves them to the window that has the
// keyboard (lb::RegisterSpaceKeys): in a little window they do what its items do.
NSMenuItem* BuildSpacesMenuBarItem();

// --lb-sidebar-demo=spaces-menu: the menu bar has Spaces and no Profiles; with a second space
// added, Spaces lists both (the shown one ticked, Ctrl+1 and Ctrl+2 beside them), then New Space…
// and Manage Spaces…, and choosing the second switches the window to it; the ⋮ menu has Spaces,
// with the same items, and no Profile; Manage Spaces… opens Settings › Spaces. It switches back
// and removes the space it added.
void RunSpacesMenuDemo(BrowserWindowInterface* browser);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_SIDEBAR_SPACES_MENU_MAC_H_

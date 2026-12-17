// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_MEDIA_PARKED_PIP_H_
#define LB_BROWSER_UI_VIEWS_MEDIA_PARKED_PIP_H_

class BrowserWindowInterface;

namespace content {
class WebContents;
}

namespace tabs {
class TabInterface;
}

namespace lb {

// Auto-PiP on a space switch (docs/design.md §7.10). The window's shown tab leaves with its space
// and is parked, out of every window; parked tabs sleep (SidebarController::ParkTabs). When its
// video pops out (lb::StaysAwakeForAutoPip), the tab stays awake instead, with a stand-in for the
// window's WebContentsDelegate: picture-in-picture opens and closes through it, and the window's
// "back to tab" shows the tab's space again. The tab sleeps once its picture-in-picture window
// closes, or if none opens.

// Whether `tab`, being parked by `window` (as the tab the window showed when `shown`), stays awake
// for auto-PiP (lb::StaysAwakeForAutoPip). When it does, the caller doesn't freeze it, and the
// picture-in-picture window's "back to tab" shows it in `window` again.
bool KeepAwakeForAutoPip(tabs::TabInterface* tab, BrowserWindowInterface* window, bool shown);

// `contents` comes back into a window (the window's own delegate takes over), or is gone.
void ForgetParkedPip(content::WebContents* contents);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_MEDIA_PARKED_PIP_H_

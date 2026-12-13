// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_SIDEBAR_SIDEBAR_EDITS_DEMO_H_
#define LB_BROWSER_UI_VIEWS_SIDEBAR_SIDEBAR_EDITS_DEMO_H_

#include <string>

class BrowserWindowInterface;

namespace lb {

// Demo checks for the hidden sidebar and for tab names and pinned links (docs/ux.md §2, §6).
// Each logs "lb demo: <mode> PASS ..." or "... FAIL ...".
//
// --lb-sidebar-demo=hidden-sidebar: hides the sidebar (the toggle's collapse); it must take only
// the edge band, the page leaving that band, and not be drawn. Then it slides in over the page, as
// the pointer at the edge makes it, to the sidebar's width; its edge is dragged 300 px wider, which
// must widen it in place, keep it hidden, become the sidebar's width and leave its resize area; let
// go, with the pointer leaving it, it slides out again. A stand-in pointer just left of the window
// must slide it in (when the window is active; otherwise the log says it wasn't checked), and
// taking it away must slide it out. Turning expand on hover off must do nothing: it stays on, its
// command disabled and the toggle without a menu, and the sidebar stays hidden rather than
// Chromium's column of icons. The sidebar is put back as it was. A today split view of two tabs it
// adds first must be side by side in one row shown and slid in. Two pinned tabs it adds become a
// split view once it is slid in, which must be drawn as the today one in the list, each tab
// clipped to its own shape. It closes their tabs at the end. With --lb-ui-snapshot-sidebar=<png> it
// captures the slid-in sidebar after the drag instead, leaving its tabs in the profile.
//
// --lb-sidebar-demo=tab-names: names a tab and checks its row, the tab menu's items, the command
// bar's rename and the session data; pins it and checks its link: on a page left from it, the
// link's title stays and Use Current Page as Link makes the page the link; a drag below "Tabs" and
// back keeps the link; put to sleep away from its link it keeps its name and link and
// wakes at its link; the space's saved tabs carry both. With --lb-ui-snapshot-sidebar=<png> it
// captures the named rows at the end.
//
// --lb-sidebar-demo=load-progress: the load progress line runs along the toolbar's bottom edge as
// wide as the page card, shows while a page loads and is gone after, fills its share of the width
// at a forced 60% load, and stays on the page card with the sidebar hidden. With
// --lb-ui-snapshot-load-progress=<png> it captures the line at 60%.
//
// --lb-sidebar-demo=other-apps: links from other apps (docs/ux.md §8). Links handed over by macOS
// must open the web page in a little window and leave a browser page to open as a tab; a second
// launch's command line with a link must open it in a little window, and one that also has a page
// that opens as a tab (about:blank) must be left to Chromium.
//
// --lb-sidebar-demo=tab-drop-split: drop a tab onto a tab to split (docs/ux.md §6). Drags move a
// step at a time, as the mouse does, with layout between steps. With four today tabs B, A, C, D,
// A dragged up onto B's middle and held there must light B (the light as big as its row) and split
// nothing yet; dropped, A and B must be one split view, B on the left and A on the right, A shown,
// the light gone. D dragged quickly up past C's middle must reorder and split nothing. C, now the
// last tab, dragged up into the top of D's row must go above D, and a press on its row must reach
// it. With C and D in a tab group and E after it, the last tab, E dragged up into the bottom of D's
// row must join the group after D. F dragged down onto G's middle and held must light G and, dropped,
// split with G on the left and F on the right, F shown. A split view is drawn as two tabs a small
// gap apart. H dropped on I's middle at once must leave no light and no split. Pinned K dropped on
// pinned J's middle must make a pinned split view, J on the left, drawn as a today one. It closes
// its tabs, also when a step fails.
//
// --lb-sidebar-demo=sidebar-scroll: the sidebar scrolls as a whole (docs/ux.md §2). With two pinned
// tabs and forty more, the one scroll view around the tab strip must hold the strip and overflow,
// and neither list (pinned, today's) may scroll on its own; the wheel over a tab must scroll the
// whole sidebar; showing the last tab must bring its row into sight, and showing the first pinned
// tab must bring it back into sight. It then closes them.
//
// --lb-sidebar-demo=sidebar-sections: the sidebar's sections (docs/ux.md §2). With a tab added, and
// no pinned tabs in the window, "Pinned", the divider and "Tabs" must each be drawn, "Pinned" and
// "Tabs" with their words, in the order Pinned, pinned tabs, divider, Tabs, today's tabs; pinned,
// the same must hold. It then closes the tab.
//
// It also runs the modes chromium/lb/README.md lists with this file (=move-to-space, =shared-space
// and the others); returns false for any other mode.
bool MaybeRunSidebarEditsDemo(BrowserWindowInterface* browser, const std::string& mode);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_SIDEBAR_SIDEBAR_EDITS_DEMO_H_

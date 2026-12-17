// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_MEDIA_AUTO_PIP_DEMO_H_
#define LB_BROWSER_UI_VIEWS_MEDIA_AUTO_PIP_DEMO_H_

class BrowserWindowInterface;

namespace lb {

// --lb-sidebar-demo=auto-pip (docs/design.md §7.10): the first-run question's checks
// (CheckAutoPipChoiceForDemo), then a local page plays a video with sound, and switching to
// another tab, to another space and minimising the window each pop it out into the
// picture-in-picture window, which coming back closes; the window's "back to tab" shows a parked
// tab's space again, and a parked tab sleeps once its window is closed; a muted video stays in its
// tab. Logs
// "lb demo: auto-pip PASS ..." or "... FAIL ...".
void RunAutoPipDemo(BrowserWindowInterface* browser);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_MEDIA_AUTO_PIP_DEMO_H_

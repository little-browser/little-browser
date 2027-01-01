// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_DEMO_DEMO_REPORT_H_
#define LB_BROWSER_DEMO_DEMO_REPORT_H_

#include <optional>
#include <string>
#include <vector>

#include "base/functional/callback_forward.h"
#include "base/time/time.h"
#include "lb/browser/demo/demo_log.h"  // IWYU pragma: export
#include "ui/events/keycodes/dom/dom_code.h"
#include "ui/events/keycodes/dom/dom_key.h"
#include "ui/events/keycodes/keyboard_codes.h"
#include "ui/gfx/geometry/point.h"
#include "ui/views/view_utils.h"

class BrowserWindowInterface;
class Profile;
class TabView;

namespace content {
class WebContents;
}  // namespace content

namespace tabs {
class TabInterface;
}  // namespace tabs

namespace ui {
class MenuModel;
}

namespace views {
class View;
}  // namespace views

namespace lb {

// Helpers for --lb-sidebar-demo modes that check behaviour in a running browser
// (chromium/lb/README.md). The result log (ReportDemo, FailDemoAfter, PostDemoTask) is
// demo_log.h's.

// What a demo's checks found as it runs: `detail` for its log line, `ok` while all passed.
struct DemoChecks {
  std::string detail;
  bool ok = true;

  // Notes " FAIL(<what>)" when `condition` is false.
  void Expect(bool condition, const std::string& what);
  // Notes " <name>=1" or " <name>=0".
  void Check(bool condition, const std::string& name);
};

// Counts the first-run questions (the import offer, the search engine, how long unused tabs stay,
// auto-PiP, the lock and the password manager) as answered, so they don't open over the window
// first (and take the --lb-ui-snapshot-dialog snapshot). Call when the window opens, before they
// are asked.
void SkipFirstRunQuestionsForDemo(Profile* profile);

// Clicks `view` with the left mouse button, as the mouse does (press, then release), at `point` in
// its own coordinates, or its centre.
void ClickViewForDemo(views::View* view, std::optional<gfx::Point> point = std::nullopt);

// `root` and every view under it.
std::vector<views::View*> ViewTreeForDemo(views::View* root);
// The views of class `T` in `root`'s tree.
template <typename T>
std::vector<T*> FindViewsForDemo(views::View* root) {
  std::vector<T*> found;
  for (views::View* view : ViewTreeForDemo(root)) {
    if (auto* match = views::AsViewClass<T>(view)) {
      found.push_back(match);
    }
  }
  return found;
}
// `browser`'s window as a view tree (its BrowserView), or null.
views::View* WindowViewForDemo(BrowserWindowInterface* browser);
// Whether `menu` (none: false) has `command` among its own items, not its submenus'.
bool MenuHasForDemo(const ui::MenuModel* menu, int command);
// Whether `browser`'s window menu (a right-click on the title area) has `command`.
bool WindowMenuHasForDemo(BrowserWindowInterface* browser, int command);

// The page in `browser`'s active tab, or null (no window, no tab).
content::WebContents* ActiveContentsForDemo(BrowserWindowInterface* browser);

// A key press the page in `contents` gets first, as from the keyboard; keys it leaves alone come
// back to its window (its accelerators, then the browser's commands).
void PressKeyForDemo(content::WebContents* contents,
                     ui::KeyboardCode code,
                     ui::DomKey key,
                     ui::DomCode dom_code,
                     int modifiers);
// Types an "a" into the page's focused field, as the user does.
void TypeForDemo(content::WebContents* contents);

// The page whose dialog is up (an alert, or its question before it is left, "Leave site?"), or
// null.
content::WebContents* PageWithDialogForDemo();
// Answers that dialog: OK or Leave (`accept`), or Cancel.
void AnswerPageDialogForDemo(bool accept);

// The sidebar row of `tab`, or null.
TabView* FindTabViewForDemo(BrowserWindowInterface* browser, const tabs::TabInterface* tab);

// Drags `tab`'s row the way the mouse does, through the screen y coordinates `screen_ys` at the
// row's middle x, all within one task (so fast, as a quick real drag), then drops it (`drop`) or
// cancels it as Esc does.
void SimulateTabDragForDemo(BrowserWindowInterface* browser,
                            tabs::TabInterface* tab,
                            const std::vector<int>& screen_ys,
                            bool drop);

// The two halves of that, for a check while the drag is under way: presses `view` and drags it
// through `screen_ys` (false if the view went on the way), then ends the strip's drag.
bool StartViewDragForDemo(views::View* view, const std::vector<int>& screen_ys);
// Drags the view a drag started with StartViewDragForDemo has pressed on through `screen_ys`
// (false if the view went on the way).
bool ContinueViewDragForDemo(views::View* view, const std::vector<int>& screen_ys);
void EndTabDragForDemo(BrowserWindowInterface* browser, bool drop);

// The same with any view that starts a drag of the tab strip, such as a tab group's header.
void SimulateViewDragForDemo(BrowserWindowInterface* browser,
                             views::View* view,
                             const std::vector<int>& screen_ys,
                             bool drop);

// Screen y coordinates from `from` to `to` in a few steps, like a quick mouse move.
std::vector<int> DragPathForDemo(int from, int to);

}  // namespace lb

#endif  // LB_BROWSER_DEMO_DEMO_REPORT_H_

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_COMMAND_BAR_COMMAND_BAR_H_
#define LB_BROWSER_UI_VIEWS_COMMAND_BAR_COMMAND_BAR_H_

#include <memory>
#include <optional>
#include <string>

#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "base/scoped_observation.h"
#include "components/tabs/public/tab_interface.h"
#include "lb/browser/ui/views/sidebar/sidebar_controller.h"
#include "ui/views/widget/widget.h"
#include "ui/views/widget/widget_observer.h"

namespace lb {

class CommandBarView;

// The command bar (docs/ux.md §4): a palette floating over the page. Cmd+T opens it empty
// (results open in a new tab), Cmd+L opens it with the current address (results replace the
// page). Lists open tabs across spaces, history, commands
// and a web address or search. It also hosts "Rename space".
//
// Each window with our sidebar has one, and each little window has its own, without a sidebar
// controller, which only opens pages (CommandBarMode::kLittleWindow): the bar always shows over
// the window it was opened in.
class CommandBar : public views::WidgetObserver {
 public:
  // For `browser`, whose window is `browser_widget`; `controller` is null in a little window.
  CommandBar(BrowserWindowInterface* browser,
             SidebarController* controller,
             views::Widget* browser_widget);
  CommandBar(const CommandBar&) = delete;
  CommandBar& operator=(const CommandBar&) = delete;
  ~CommandBar() override;

  // `tab` is the tab the bar acts on, if it is for one: the tab it renames or whose pinned link it
  // edits, or the little window's whose address it edits.
  void Show(CommandBarMode mode, tabs::TabInterface* tab);
  void Close();
  bool IsShowing() const { return !!widget_; }

  // RunCommandBarForTesting(), RunFirstCommandBarResultForTesting() and
  // CommandBarTextForTesting() for this bar, and whether it is the open one, over its window.
  bool RunForTesting(const std::u16string& text);
  bool RunFirstForTesting(const std::u16string& typed);
  std::optional<std::u16string> TextForTesting() const;
  BrowserWindowInterface* WindowForTesting() const;

  // Called by the view when its preferred height changes.
  void UpdateBounds();

  // views::WidgetObserver:
  void OnWidgetActivationChanged(views::Widget* widget, bool active) override;
  void OnWidgetDestroying(views::Widget* widget) override;

 private:
  raw_ptr<BrowserWindowInterface> browser_;
  raw_ptr<SidebarController> controller_;  // null in a little window
  raw_ptr<views::Widget> browser_widget_;
  std::unique_ptr<views::Widget> widget_;
  raw_ptr<CommandBarView> view_ = nullptr;
  base::ScopedObservation<views::Widget, views::WidgetObserver> observation_{this};
  base::WeakPtrFactory<CommandBar> weak_factory_{this};
};

// Types `text` into the open command bar and runs the shown result titled `text`, as choosing it
// does; false if no bar is open or no such result is shown (the --lb-sidebar-demo=ad-blocker
// check).
bool RunCommandBarForTesting(const std::u16string& text);

// Types `typed` into the open command bar and runs its first result, as Enter does; false if no
// bar is open or it shows no result (the --lb-sidebar-demo=tab-names check).
bool RunFirstCommandBarResultForTesting(const std::u16string& typed);

// What the open command bar's field holds, or null if no bar is open.
std::optional<std::u16string> CommandBarTextForTesting();

// The window the open command bar shows over: the one it was opened in, whose child its own window
// is. Null if no bar is open or it lies elsewhere.
BrowserWindowInterface* CommandBarWindowForTesting();

// Closes the open command bar with no result, as Esc does; false if none is open.
bool CloseCommandBarForTesting();

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_COMMAND_BAR_COMMAND_BAR_H_

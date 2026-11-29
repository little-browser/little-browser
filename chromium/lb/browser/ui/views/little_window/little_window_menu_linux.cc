// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// Linux has no menu bar of the app's own: "New little window" is in the ⋮ menu, right after the
// new windows (little-window-app-menu-linux.patch), with Ctrl+Alt+N
// (little-window-shortcut-linux.patch). This file has its --lb-sidebar-demo=little-window-menu.

#include "lb/browser/ui/views/little_window/little_window_menu.h"

#include <optional>
#include <string>

#include "base/functional/bind.h"
#include "base/memory/weak_ptr.h"
#include "base/time/time.h"
#include "chrome/app/chrome_command_ids.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface_iterator.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/toolbar/app_menu_model.h"
#include "chrome/browser/ui/views/frame/browser_view.h"
#include "content/public/browser/web_contents.h"
#include "lb/browser/demo/demo_report.h"
#include "lb/browser/peek/peek_rules.h"
#include "lb/browser/ui/lb_command_ids.h"
#include "lb/browser/ui/views/command_bar/command_bar.h"
#include "lb/browser/ui/views/little_window/little_window.h"
#include "ui/base/accelerators/accelerator.h"
#include "ui/events/event_constants.h"
#include "ui/events/keycodes/keyboard_codes.h"
#include "url/gurl.h"

namespace lb {

namespace {

constexpr char kMode[] = "little-window-menu";
constexpr char kPage[] = "file:///lb-little-window-menu-demo.html";
constexpr int kTries = 100;  // every 100 ms

bool HasLittleWindowAt(BrowserWindowInterface* browser, const GURL& url) {
  bool found = false;
  ForEachCurrentBrowserWindowInterfaceOrderedByActivation([&](BrowserWindowInterface* b) {
    content::WebContents* shown = b->GetTabStripModel()->GetActiveWebContents();
    found = b->GetProfile() == browser->GetProfile() && WindowKindOf(b) == WindowKind::kLittle &&
            shown && shown->GetVisibleURL() == url;
    return !found;
  });
  return found;
}

void WaitForLittleWindow(base::WeakPtr<BrowserWindowInterface> browser,
                         std::string detail,
                         int tries) {
  const bool opened = browser && HasLittleWindowAt(browser.get(), GURL(kPage));
  if (opened || tries == 0) {
    ReportDemo(kMode, opened, detail + " little_window=" + (opened ? "1" : "0"));
    return;
  }
  PostDemoTask(base::BindOnce(&WaitForLittleWindow, browser, detail, tries - 1),
               base::Milliseconds(100));
}

}  // namespace

void RunLittleWindowMenuDemo(BrowserWindowInterface* browser) {
  BrowserView* browser_view = BrowserView::GetBrowserViewForBrowser(browser);
  if (!browser_view) {
    ReportDemo(kMode, false, "no browser window");
    return;
  }
  // The ⋮ menu as it opens.
  AppMenuModel menu(browser_view, browser);
  menu.Init();
  const std::optional<size_t> item = menu.GetIndexOfCommandId(IDC_NEW_LITTLE_WINDOW);
  if (!item) {
    ReportDemo(kMode, false, "the ⋮ menu has no New little window");
    return;
  }
  const std::optional<size_t> incognito = menu.GetIndexOfCommandId(IDC_NEW_INCOGNITO_WINDOW);
  const bool placed = incognito && *item == *incognito + 1;
  const bool titled = menu.GetLabelAt(*item) == std::u16string(kNewLittleWindowMenuTitle);
  ui::Accelerator accelerator;
  const bool shortcut =
      menu.GetAcceleratorAt(*item, &accelerator) && accelerator.key_code() == ui::VKEY_N &&
      accelerator.modifiers() == (ui::EF_CONTROL_DOWN | ui::EF_ALT_DOWN);
  const bool enabled = menu.IsEnabledAt(*item);
  // Choosing the item, as the menu does.
  menu.ActivatedAt(*item);
  const bool ran = RunCommandBarForTesting(u"file:///lb-little-window-menu-demo.html");
  std::string detail = std::string("placed=") + (placed ? "1" : "0") +
                       " titled=" + (titled ? "1" : "0") + " shortcut=" + (shortcut ? "1" : "0") +
                       " enabled=" + (enabled ? "1" : "0") + " command_bar=" + (ran ? "1" : "0");
  if (!placed || !titled || !shortcut || !enabled || !ran) {
    ReportDemo(kMode, false, detail);
    return;
  }
  WaitForLittleWindow(browser->GetWeakPtr(), detail, kTries);
}

}  // namespace lb

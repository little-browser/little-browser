// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/sidebar/spaces_menu_mac.h"

#import <AppKit/AppKit.h>

#include <memory>
#include <optional>
#include <string>
#include <vector>

#include "base/functional/bind.h"
#include "base/memory/weak_ptr.h"
#include "base/no_destructor.h"
#include "base/strings/string_number_conversions.h"
#include "base/strings/sys_string_conversions.h"
#include "base/time/time.h"
#include "chrome/app/chrome_command_ids.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface_iterator.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/toolbar/app_menu_model.h"
#include "chrome/browser/ui/views/frame/browser_view.h"
#include "chrome/common/chrome_constants.h"
#include "content/public/browser/web_contents.h"
#include "lb/browser/demo/demo_log.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/browser/spaces/spaces_menu.h"
#include "lb/browser/ui/views/little_window/little_window.h"
#include "lb/browser/ui/views/sidebar/sidebar_controller.h"
#include "lb/browser/ui/views/sidebar/spaces_menu_model.h"
#include "ui/base/accelerators/accelerator.h"
#include "ui/base/base_window.h"
#include "ui/events/event_constants.h"
#include "url/gurl.h"

namespace lb {
namespace {

// The window the Spaces menu is for: the front one with spaces that people can see. A window that
// switched to another profile's space hides behind that profile's window, and stays hidden when
// that one closes; acting on it would change nothing anyone sees.
BrowserWindowInterface* FrontBrowserWithSpaces() {
  BrowserWindowInterface* found = nullptr;
  ForEachCurrentBrowserWindowInterfaceOrderedByActivation([&](BrowserWindowInterface* b) {
    const ui::BaseWindow* window = b->GetWindow();
    if (SidebarController::FromBrowser(b) && window && window->IsVisible() &&
        !window->IsMinimized()) {
      found = b;
    }
    return !found;
  });
  return found;
}

// The little window in front of all other windows on screen, if one is.
BrowserWindowInterface* FrontLittleWindow() {
  BrowserWindowInterface* front = nullptr;
  ForEachCurrentBrowserWindowInterfaceOrderedByActivation([&](BrowserWindowInterface* b) {
    const ui::BaseWindow* window = b->GetWindow();
    if (window && window->IsVisible() && !window->IsMinimized()) {
      front = b;
    }
    return !front;
  });
  return front && WindowKindOf(front) == WindowKind::kLittle ? front : nullptr;
}

NSEventModifierFlags ModifiersFor(const ui::Accelerator& accelerator) {
  NSEventModifierFlags flags = 0;
  if (accelerator.IsCtrlDown()) {
    flags |= NSEventModifierFlagControl;
  }
  if (accelerator.IsShiftDown()) {
    flags |= NSEventModifierFlagShift;
  }
  if (accelerator.IsAltDown()) {
    flags |= NSEventModifierFlagOption;
  }
  if (accelerator.IsCmdDown()) {
    flags |= NSEventModifierFlagCommand;
  }
  return flags;
}

}  // namespace
}  // namespace lb

@interface LBSpacesMenuDelegate : NSObject <NSMenuDelegate>
- (void)choose:(NSMenuItem*)sender;
@end

@implementation LBSpacesMenuDelegate {
  std::unique_ptr<lb::SpacesMenuModel> _model;
}

- (void)menuNeedsUpdate:(NSMenu*)menu {
  [menu removeAllItems];
  BrowserWindowInterface* browser = lb::FrontBrowserWithSpaces();
  _model =
      browser ? std::make_unique<lb::SpacesMenuModel>(browser, lb::FrontLittleWindow()) : nullptr;
  if (!_model) {
    return;
  }
  for (size_t i = 0; i < _model->GetItemCount(); ++i) {
    if (_model->GetTypeAt(i) == ui::MenuModel::TYPE_SEPARATOR) {
      [menu addItem:[NSMenuItem separatorItem]];
      continue;
    }
    NSMenuItem* item =
        [[NSMenuItem alloc] initWithTitle:base::SysUTF16ToNSString(_model->GetLabelAt(i))
                                   action:@selector(choose:)
                            keyEquivalent:@""];
    item.target = self;
    item.tag = _model->GetCommandIdAt(i);
    item.state = _model->IsItemCheckedAt(i) ? NSControlStateValueOn : NSControlStateValueOff;
    ui::Accelerator accelerator;
    if (_model->GetAcceleratorAt(i, &accelerator) && accelerator.key_code() >= ui::VKEY_0 &&
        accelerator.key_code() <= ui::VKEY_9) {
      item.keyEquivalent =
          base::SysUTF8ToNSString(base::NumberToString(accelerator.key_code() - ui::VKEY_0));
      item.keyEquivalentModifierMask = lb::ModifiersFor(accelerator);
    }
    [menu addItem:item];
  }
}

// The keys shown are the windows' (lb::SpaceNumberModifiers): the menu never takes them.
- (BOOL)menuHasKeyEquivalent:(NSMenu*)menu
                    forEvent:(NSEvent*)event
                      target:(id*)target
                      action:(SEL*)action {
  return NO;
}

- (void)choose:(NSMenuItem*)sender {
  if (_model) {
    _model->ExecuteCommand(static_cast<int>(sender.tag), 0);
  }
}

@end

namespace lb {

NSMenuItem* BuildSpacesMenuBarItem() {
  static LBSpacesMenuDelegate* delegate = [[LBSpacesMenuDelegate alloc] init];
  NSString* title = base::SysUTF16ToNSString(kSpacesMenuTitle);
  NSMenuItem* item = [[NSMenuItem alloc] initWithTitle:title action:nil keyEquivalent:@""];
  NSMenu* menu = [[NSMenu alloc] initWithTitle:title];
  menu.delegate = delegate;
  item.submenu = menu;
  return item;
}

namespace {

constexpr char kMode[] = "spaces-menu";
constexpr char kDemoSpace[] = "lb-demo-menu-b";
// The menu's items below the spaces: a separator, Archived Tabs…, New Space… and Manage Spaces….
constexpr size_t kOtherItems = 4;

struct SpacesMenuRun {
  base::WeakPtr<BrowserWindowInterface> browser;
  std::string first;
  std::string detail;
  bool pass = true;
};

SpacesMenuRun& TheRun() {
  static base::NoDestructor<SpacesMenuRun> run;
  return *run;
}

void Expect(bool ok, const std::string& name) {
  SpacesMenuRun& run = TheRun();
  run.detail += " " + name + "=" + (ok ? "1" : "0");
  run.pass = run.pass && ok;
}

std::string ShownSpace(BrowserWindowInterface* browser) {
  SidebarController* controller = SidebarController::FromBrowser(browser);
  if (!controller) {
    return std::string();
  }
  const std::vector<Space> spaces = controller->GetSpaces();
  const size_t active = controller->GetActiveIndex();
  return active < spaces.size() ? spaces[active].id : std::string();
}

void Finish() {
  SpacesMenuRun& run = TheRun();
  if (run.browser) {
    SidebarController* controller = SidebarController::FromBrowser(run.browser.get());
    const std::vector<Space> spaces = controller ? controller->GetSpaces() : std::vector<Space>();
    for (size_t i = 0; i < spaces.size(); ++i) {
      if (spaces[i].id == run.first) {
        controller->SwitchTo(i);
      }
    }
  }
  PostDemoTask(base::BindOnce([] {
                 SpacesMenuRun& run = TheRun();
                 Expect(run.browser && ShownSpace(run.browser.get()) == run.first, "switched_back");
                 RemoveSpace(*g_browser_process->local_state(), kDemoSpace);
                 // Manage Spaces… opens Settings › Spaces.
                 NSMenu* menu = [NSApp.mainMenu itemWithTitle:@"Spaces"].submenu;
                 [menu.delegate menuNeedsUpdate:menu];
                 const NSInteger manage = menu.numberOfItems - 1;
                 if (manage >= 0) {
                   [menu performActionForItemAtIndex:manage];
                 }
                 PostDemoTask(
                     base::BindOnce([] {
                       SpacesMenuRun& run = TheRun();
                       content::WebContents* shown =
                           run.browser ? run.browser->GetTabStripModel()->GetActiveWebContents()
                                       : nullptr;
                       Expect(shown && shown->GetVisibleURL() == GURL("chrome://settings/spaces"),
                              "manage_opens_settings");
                       ReportDemo(kMode, run.pass, run.detail);
                     }),
                     base::Milliseconds(1000));
               }),
               base::Milliseconds(500));
}

void CheckChosen() {
  SpacesMenuRun& run = TheRun();
  Expect(run.browser && ShownSpace(run.browser.get()) == kDemoSpace, "choosing_switches");
  Finish();
}

void CheckMenus() {
  SpacesMenuRun& run = TheRun();
  if (!run.browser) {
    return;
  }
  NSMenu* main_menu = NSApp.mainMenu;
  NSMenuItem* spaces_item = [main_menu itemWithTitle:@"Spaces"];
  Expect(spaces_item && spaces_item.submenu, "menu_bar_spaces");
  Expect(![main_menu itemWithTitle:@"Profiles"], "no_profiles_menu");
  if (!spaces_item.submenu) {
    return Finish();
  }
  NSMenu* menu = spaces_item.submenu;
  // A hidden window (one that switched to another profile's space) isn't the menu's.
  run.browser->GetWindow()->Hide();
  [menu.delegate menuNeedsUpdate:menu];
  Expect(menu.numberOfItems == 0, "hidden_window_skipped");
  run.browser->GetWindow()->Show();
  [menu.delegate menuNeedsUpdate:menu];
  SidebarController* controller = SidebarController::FromBrowser(run.browser.get());
  const size_t spaces = controller ? controller->GetSpaces().size() : 0;
  const size_t active = controller ? controller->GetActiveIndex() : 0;
  Expect(spaces >= 2 && static_cast<size_t>(menu.numberOfItems) == spaces + kOtherItems, "items");
  bool ticks = true;
  for (size_t i = 0; i < spaces && i < static_cast<size_t>(menu.numberOfItems); ++i) {
    ticks = ticks && ([menu itemAtIndex:i].state == NSControlStateValueOn) == (i == active);
  }
  Expect(ticks, "shown_ticked");
  NSMenuItem* first = menu.numberOfItems > 0 ? [menu itemAtIndex:0] : nil;
  Expect([first.keyEquivalent isEqualToString:@"1"] &&
             first.keyEquivalentModifierMask == NSEventModifierFlagControl,
         "ctrl_1_shown");
  Expect(menu.numberOfItems >= 2 &&
             [[menu itemAtIndex:menu.numberOfItems - 2].title isEqualToString:@"New Space…"] &&
             [[menu itemAtIndex:menu.numberOfItems - 1].title isEqualToString:@"Manage Spaces…"],
         "new_and_manage");
  // The ⋮ menu: Spaces with the same items, no Profile.
  BrowserView* view = BrowserView::GetBrowserViewForBrowser(run.browser.get());
  if (view) {
    AppMenuModel app_menu(view, run.browser.get());
    app_menu.Init();
    std::optional<size_t> found;
    for (size_t i = 0; i < app_menu.GetItemCount(); ++i) {
      if (app_menu.GetLabelAt(i) == kSpacesMenuTitle) {
        found = i;
      }
    }
    Expect(found && app_menu.GetSubmenuModelAt(*found) &&
               app_menu.GetSubmenuModelAt(*found)->GetItemCount() == spaces + kOtherItems,
           "app_menu_spaces");
    // A disabled row wouldn't open its submenu.
    Expect(found && app_menu.IsEnabledAt(*found), "app_menu_spaces_enabled");
    Expect(!app_menu.GetIndexOfCommandId(IDC_PROFILE_MENU_IN_APP_MENU), "no_app_menu_profile");
  } else {
    Expect(false, "browser_view");
  }
  // Choosing the added space (the last one) switches to it, found by its id: it moves to the
  // front while the menu is open.
  MoveSpace(*g_browser_process->local_state(), kDemoSpace, 0);
  [menu performActionForItemAtIndex:static_cast<NSInteger>(spaces) - 1];
  PostDemoTask(base::BindOnce(&CheckChosen), base::Milliseconds(500));
}

void AddSpace(int tries) {
  SpacesMenuRun& run = TheRun();
  if (!run.browser) {
    return;
  }
  run.first = ShownSpace(run.browser.get());
  if (run.first.empty() && tries < 50) {
    PostDemoTask(base::BindOnce(&AddSpace, tries + 1), base::Milliseconds(100));
    return;
  }
  Space space;
  space.id = kDemoSpace;
  space.name = "Menu demo";
  space.icon = SpaceIcons()[2];
  space.hue = FirstSpaceHue();
  space.profile = chrome::kInitialProfile;
  AppendSpace(*g_browser_process->local_state(), space);
  PostDemoTask(base::BindOnce(&CheckMenus), base::Milliseconds(300));
}

}  // namespace

void RunSpacesMenuDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kMode, base::Seconds(30));
  TheRun().browser = browser->GetWeakPtr();
  AddSpace(0);
}

}  // namespace lb

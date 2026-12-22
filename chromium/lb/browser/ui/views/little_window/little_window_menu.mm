// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/little_window/little_window_menu.h"

#import <AppKit/AppKit.h>

#include <optional>
#include <string>
#include <utility>
#include <vector>

#include "base/functional/bind.h"
#include "base/memory/weak_ptr.h"
#include "base/strings/sys_string_conversions.h"
#include "base/strings/utf_string_conversions.h"
#include "base/time/time.h"
#include "chrome/app/chrome_command_ids.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/profiles/profile_attributes_init_params.h"
#include "chrome/browser/profiles/profile_attributes_storage.h"
#include "chrome/browser/profiles/profile_manager.h"
#include "chrome/browser/ui/browser_window.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface_iterator.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "chrome/browser/ui/views/frame/browser_view.h"
#include "chrome/common/pref_names.h"
#include "components/prefs/pref_service.h"
#include "content/public/browser/web_contents.h"
#include "lb/browser/demo/demo_report.h"
#include "lb/browser/little_window/little_window_rules.h"
#include "lb/browser/peek/peek_rules.h"
#include "lb/browser/prefs/lb_prefs.h"
#include "lb/browser/spaces/space_keys.h"
#include "lb/browser/spaces/space_store.h"
#include "lb/browser/ui/lb_command_ids.h"
#include "lb/browser/ui/views/command_bar/command_bar.h"
#include "lb/browser/ui/views/little_window/little_window.h"
#include "lb/browser/ui/views/peek/peek.h"
#include "lb/browser/ui/views/search/search_choice_dialog.h"
#include "lb/browser/ui/views/sidebar/sidebar_controller.h"
#include "ui/base/accelerators/accelerator.h"
#include "ui/base/base_window.h"
#include "ui/gfx/geometry/rect.h"
#include "ui/gfx/native_ui_types.h"
#include "ui/views/focus/focus_manager.h"
#include "ui/views/widget/widget.h"
#include "url/gurl.h"

// Chromium's menu items send this to the window (chrome/browser/ui/cocoa/main_menu_builder.mm).
@protocol LBCommandDispatch
- (void)commandDispatch:(id)sender;
@end

namespace lb {

namespace {

constexpr char kMode[] = "little-window-menu";
// Never loaded: the little window only has to show it.
constexpr char kPage[] = "file:///lb-little-window-menu-demo.html";
constexpr char kEditedPage[] = "file:///lb-little-window-menu-edited.html";
constexpr int kTries = 100;  // every 100 ms

// The browser window whose NSWindow is `window`, or null.
BrowserWindowInterface* BrowserOf(NSWindow* window) {
  BrowserWindowInterface* found = nullptr;
  ForEachCurrentBrowserWindowInterfaceOrderedByActivation([&](BrowserWindowInterface* b) {
    if (b->GetWindow() && b->GetWindow()->GetNativeWindow().GetNativeNSWindow() == window) {
      found = b;
    }
    return !found;
  });
  return found;
}

// The Window menu's item for `window` (AppKit's, whose target is the window), or nil.
NSMenuItem* WindowsMenuItemFor(NSWindow* window) {
  for (NSMenuItem* item in NSApp.windowsMenu.itemArray) {
    if (item.target == window) {
      return item;
    }
  }
  return nil;
}

// A little window's mark in the Window menu: the system's picture-in-picture symbol.
NSImage* LittleWindowMenuImage() {
  static NSImage* image = [NSImage imageWithSystemSymbolName:@"pip"
                                    accessibilityDescription:@"Little window"];
  return image;
}

// Gives `item`, if it is the Window menu's item for a window, the little window mark when that
// window is a little window, and none otherwise. Sets it only when it changes: a change notifies
// the menu again.
void MarkWindowsMenuItem(NSMenuItem* item) {
  NSWindow* window = [item.target isKindOfClass:[NSWindow class]] ? item.target : nil;
  if (!window || item.menu != NSApp.windowsMenu) {
    return;
  }
  BrowserWindowInterface* browser = BrowserOf(window);
  NSImage* image =
      browser && WindowKindOf(browser) == WindowKind::kLittle ? LittleWindowMenuImage() : nil;
  if (item.image != image) {
    item.image = image;
  }
}

void MarkWindowsMenu() {
  for (NSMenuItem* item in NSApp.windowsMenu.itemArray) {
    MarkWindowsMenuItem(item);
  }
}

// AppKit adds a window's item to the Window menu when the window is shown, and updates it when
// its title changes: each time, the item gets its mark.
void WatchWindowsMenu() {
  static bool watching = false;
  if (watching) {
    return;
  }
  watching = true;
  NSNotificationCenter* center = NSNotificationCenter.defaultCenter;
  for (NSNotificationName name : {NSMenuDidAddItemNotification, NSMenuDidChangeItemNotification}) {
    [center addObserverForName:name
                        object:nil
                         queue:nil
                    usingBlock:^(NSNotification* note) {
                      NSMenu* menu = note.object;
                      if (menu != NSApp.windowsMenu) {
                        return;
                      }
                      const NSInteger index =
                          [note.userInfo[@"NSMenuItemIndex"] integerValue];
                      if (index >= 0 && index < menu.numberOfItems) {
                        MarkWindowsMenuItem([menu itemAtIndex:index]);
                      }
                    }];
  }
  [center addObserverForName:NSMenuDidBeginTrackingNotification
                      object:nil
                       queue:nil
                  usingBlock:^(NSNotification* note) {
                    MarkWindowsMenu();
                  }];
}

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

// The profile's one little window, or null (none, or more than one).
BrowserWindowInterface* OnlyLittleWindow() {
  BrowserWindowInterface* little = nullptr;
  int little_windows = 0;
  ForEachCurrentBrowserWindowInterfaceOrderedByActivation([&](BrowserWindowInterface* b) {
    if (WindowKindOf(b) == WindowKind::kLittle) {
      little = b;
      ++little_windows;
    }
    return true;
  });
  return little_windows == 1 ? little : nullptr;
}

// Whether `above`'s window is in front of `below`'s.
bool InFrontOf(BrowserWindowInterface* above, BrowserWindowInterface* below) {
  NSWindow* front = above->GetWindow()->GetNativeWindow().GetNativeNSWindow();
  NSWindow* back = below->GetWindow()->GetNativeWindow().GetNativeNSWindow();
  for (NSWindow* window in NSApp.orderedWindows) {  // front to back
    if (window == front) {
      return true;
    }
    if (window == back) {
      return false;
    }
  }
  return false;
}

// A search with no engine chosen yet, typed in the little window's address: the engine is
// chosen, and the search opens in that little window, not a new one.
void WaitForSearchInLittleWindow(base::WeakPtr<BrowserWindowInterface> browser,
                                 std::string detail,
                                 bool chose,
                                 int tries) {
  if (!chose && IsSearchChoiceOpenForTesting()) {
    chose = ChooseSearchEngineForTesting(0);
    detail += std::string(" engine_chosen=") + (chose ? "1" : "0");
  }
  BrowserWindowInterface* little = OnlyLittleWindow();
  content::WebContents* shown =
      little ? little->GetTabStripModel()->GetActiveWebContents() : nullptr;
  const bool searched = shown && shown->GetVisibleURL().SchemeIsHTTPOrHTTPS();
  if (searched || tries == 0) {
    ReportDemo(kMode, searched, detail + " search_in_place=" + (searched ? "1" : "0"));
    return;
  }
  PostDemoTask(base::BindOnce(&WaitForSearchInLittleWindow, browser, detail, chose, tries - 1),
               base::Milliseconds(100));
}

// Esc in the bar the little window's address opened: the little window stays in front of the
// window with tabs.
void CheckLittleWindowInFront(base::WeakPtr<BrowserWindowInterface> browser, std::string detail) {
  BrowserWindowInterface* little = OnlyLittleWindow();
  const bool in_front = browser && little && InFrontOf(little, browser.get());
  detail += std::string(" in_front_after_esc=") + (in_front ? "1" : "0");
  // It has the keyboard too, unless the browser isn't the active app: then no window has.
  const bool keyboard = !NSApp.active || (little && little->GetWindow()->IsActive());
  detail += std::string(" keyboard_after_esc=") +
            (NSApp.active ? keyboard ? "1" : "0" : "not-checked(the app isn't active)");
  if (!in_front || !keyboard) {
    ReportDemo(kMode, false, detail);
    return;
  }
  const bool clicked = ClickLittleWindowAddressForTesting(little);
  const bool ran = clicked && RunFirstCommandBarResultForTesting(u"lb little window search");
  detail += std::string(" search_typed=") + (ran ? "1" : "0");
  if (!ran) {
    ReportDemo(kMode, false, detail);
    return;
  }
  WaitForSearchInLittleWindow(browser, detail, /*chose=*/false, kTries);
}

// The one little window shows the edited address: no second little window opened.
void WaitForEditedLittleWindow(base::WeakPtr<BrowserWindowInterface> browser,
                               std::string detail,
                               int tries) {
  BrowserWindowInterface* little = OnlyLittleWindow();
  const bool edited = browser && little && HasLittleWindowAt(browser.get(), GURL(kEditedPage));
  if (edited || tries == 0) {
    detail += std::string(" edited_in_place=") + (edited ? "1" : "0");
    if (!edited) {
      ReportDemo(kMode, false, detail);
      return;
    }
    // Its address again, then Esc.
    const bool reopened =
        ClickLittleWindowAddressForTesting(little) && CloseCommandBarForTesting();
    detail += std::string(" bar_again=") + (reopened ? "1" : "0");
    if (!reopened) {
      ReportDemo(kMode, false, detail);
      return;
    }
    PostDemoTask(base::BindOnce(&CheckLittleWindowInFront, browser, detail),
                 base::Milliseconds(500));
    return;
  }
  PostDemoTask(base::BindOnce(&WaitForEditedLittleWindow, browser, detail, tries - 1),
               base::Milliseconds(100));
}

void WaitForLittleWindow(base::WeakPtr<BrowserWindowInterface> browser,
                         std::string detail,
                         int tries) {
  const bool opened = browser && HasLittleWindowAt(browser.get(), GURL(kPage));
  if (opened || tries == 0) {
    // In the Window menu the little window has its mark and the browser window none.
    NSWindow* little = nil;
    ForEachCurrentBrowserWindowInterfaceOrderedByActivation([&](BrowserWindowInterface* b) {
      if (WindowKindOf(b) == WindowKind::kLittle) {
        little = b->GetWindow()->GetNativeWindow().GetNativeNSWindow();
      }
      return !little;
    });
    NSMenuItem* little_item = little ? WindowsMenuItemFor(little) : nil;
    NSMenuItem* browser_item =
        browser ? WindowsMenuItemFor(
                      browser->GetWindow()->GetNativeWindow().GetNativeNSWindow())
                : nil;
    const bool marked = little_item && little_item.image == LittleWindowMenuImage() &&
                        browser_item && !browser_item.image;
    detail += std::string(" little_window=") + (opened ? "1" : "0") +
              " window_menu_marks=" + (marked ? "1" : "0");
    // A click on its address opens the command bar holding it; an address entered there opens
    // in the same little window.
    BrowserWindowInterface* little_browser = nullptr;
    ForEachCurrentBrowserWindowInterfaceOrderedByActivation([&](BrowserWindowInterface* b) {
      if (WindowKindOf(b) == WindowKind::kLittle) {
        little_browser = b;
      }
      return !little_browser;
    });
    const bool clicked = little_browser && ClickLittleWindowAddressForTesting(little_browser);
    const std::optional<std::u16string> text = CommandBarTextForTesting();
    // Over the little window, which it is for.
    const bool over = little_browser && CommandBarWindowForTesting() == little_browser;
    const bool prefilled = text && *text == base::UTF8ToUTF16(std::string_view(kPage));
    const bool edited =
        prefilled && RunFirstCommandBarResultForTesting(base::UTF8ToUTF16(std::string_view(kEditedPage)));
    detail += std::string(" address_click=") + (clicked ? "1" : "0") +
              " bar_over_little_window=" + (over ? "1" : "0") +
              " bar_holds_address=" + (prefilled ? "1" : "0") +
              (prefilled ? "" : " bar_text=" + (text ? base::UTF16ToUTF8(*text) : "none"));
    if (!opened || !marked || !over || !edited) {
      ReportDemo(kMode, false, detail);
      return;
    }
    WaitForEditedLittleWindow(browser, detail, kTries);
    return;
  }
  PostDemoTask(base::BindOnce(&WaitForLittleWindow, browser, detail, tries - 1),
               base::Milliseconds(100));
}

}  // namespace

void AddLittleWindowMenuItem(NSMenu* file_menu) {
  WatchWindowsMenu();
  NSMenuItem* item =
      [[NSMenuItem alloc] initWithTitle:base::SysUTF16ToNSString(kNewLittleWindowMenuTitle)
                                 action:@selector(commandDispatch:)
                          keyEquivalent:@"n"];
  item.keyEquivalentModifierMask = NSEventModifierFlagCommand | NSEventModifierFlagOption;
  item.tag = IDC_NEW_LITTLE_WINDOW;
  const NSInteger incognito = [file_menu indexOfItemWithTag:IDC_NEW_INCOGNITO_WINDOW];
  [file_menu insertItem:item atIndex:incognito < 0 ? 0 : incognito + 1];
}

void RunLittleWindowMenuDemo(BrowserWindowInterface* browser) {
  NSMenu* file = [[NSApp.mainMenu itemWithTag:IDC_FILE_MENU] submenu];
  NSMenuItem* item = [file itemWithTag:IDC_NEW_LITTLE_WINDOW];
  if (!item) {
    ReportDemo(kMode, false, "the File menu has no New little window");
    return;
  }
  const bool placed =
      [file indexOfItem:item] == [file indexOfItemWithTag:IDC_NEW_INCOGNITO_WINDOW] + 1;
  const bool titled =
      base::SysNSStringToUTF16(item.title) == std::u16string(kNewLittleWindowMenuTitle);
  const bool shortcut =
      [item.keyEquivalent isEqualToString:@"n"] &&
      item.keyEquivalentModifierMask == (NSEventModifierFlagCommand | NSEventModifierFlagOption);
  NSWindow* window = browser->GetWindow()->GetNativeWindow().GetNativeNSWindow();
  const bool enabled = [window validateUserInterfaceItem:item];
  // Choosing the item, as the menu does: its action goes to the window.
  [static_cast<id<LBCommandDispatch>>(window) commandDispatch:item];
  const bool ran = RunCommandBarForTesting(base::UTF8ToUTF16(std::string_view(kPage)));
  std::string detail = std::string("placed=") + (placed ? "1" : "0") +
                       " titled=" + (titled ? "1" : "0") + " shortcut=" + (shortcut ? "1" : "0") +
                       " enabled=" + (enabled ? "1" : "0") + " command_bar=" + (ran ? "1" : "0");
  if (!placed || !titled || !shortcut || !enabled || !ran) {
    ReportDemo(kMode, false, detail);
    return;
  }
  WaitForLittleWindow(browser->GetWeakPtr(), detail, kTries);
}

namespace {

constexpr char kKeysMode[] = "space-keys";
constexpr char kKeysPage[] = "file:///lb-space-keys-demo.html";
constexpr char kOtherProfile[] = "Space keys demo";

// The spaces it adds, by the names their buttons show: one in the window's own profile, two in
// another, which is made for them.
constexpr char kOwn[] = "Keys own";
constexpr char kOther1[] = "Keys other 1";
constexpr char kOther2[] = "Keys other 2";

// Runs its steps one after another, each once the state it waits for is there. Lives until the
// browser quits.
class SpaceKeysDemo {
 public:
  explicit SpaceKeysDemo(BrowserWindowInterface* browser)
      : main_(browser->GetWeakPtr()), first_(Shown(browser)) {}

  void Start() {
    // Known, but not loaded, as after a start.
    ProfileManager* manager = g_browser_process->profile_manager();
    ProfileAttributesInitParams profile;
    profile.profile_path = manager->user_data_dir().AppendASCII(kOtherProfile);
    profile.profile_name = u"Space keys demo";
    manager->GetProfileAttributesStorage().AddProfile(std::move(profile));
    Add(kOwn, main_->GetProfile()->GetBaseName().AsUTF8Unsafe());
    Add(kOther1, kOtherProfile);
    Add(kOther2, kOtherProfile);
    OpenUrlInLittleWindow(main_->GetProfile(), GURL(kKeysPage));
    WaitFor(
        "the little window", [this] { return Little() && Label() == OpenInSpaceLabel(first_); },
        [this] { LabelWithThePrefSet(); });
  }

 private:
  // The profile's last used space is the one asked for already (another window's), so nothing but
  // the switch itself tells the button.
  void LabelWithThePrefSet() {
    little_ = Little()->GetWeakPtr();
    main_->GetProfile()->GetPrefs()->SetString(kActiveSpacePref, IdOf(kOwn));
    Press(little_.get(), kOwn);
    WaitFor(
        "the own space", [this] { return Shown(main_.get()) == kOwn; },
        [this] {
          Check("label_follows", Label() == OpenInSpaceLabel(kOwn));
          Check("little_stays_in_front", InFrontOf(little_.get(), main_.get()));
          Narrow();
        });
  }

  // Too narrow for its buttons, the little window still takes the keys.
  void Narrow() {
    const gfx::Rect bounds = little_->GetWindow()->GetBounds();
    gfx::Rect narrow = bounds;
    narrow.set_width(120);
    little_->GetWindow()->SetBounds(narrow);
    WaitFor(
        "the narrow window", [this] { return !IsOpenInSpaceDrawnForTesting(little_.get()); },
        [this, bounds] {
          Press(little_.get(), first_);
          Check("key_in_narrow_window", Shown(main_.get()) == first_);
          little_->GetWindow()->SetBounds(bounds);
          TabsOnTop();
        });
  }

  // With tabs on top the window has no sidebar on screen, and still takes the keys.
  void TabsOnTop() {
    main_->GetProfile()->GetPrefs()->SetBoolean(prefs::kVerticalTabsEnabled, false);
    main_->GetWindow()->Activate();
    After([this] {
      Press(main_.get(), kOwn);
      Check("key_with_tabs_on_top", Shown(main_.get()) == kOwn);
      Press(main_.get(), first_);
      main_->GetProfile()->GetPrefs()->SetBoolean(prefs::kVerticalTabsEnabled, true);
      little_->GetWindow()->Activate();
      After([this] { OtherProfile(); });
    });
  }

  // A space of a profile that isn't loaded, asked for twice while it loads: one window, in front,
  // in place of the one with tabs.
  void OtherProfile() {
    Press(little_.get(), kOther1);
    Press(little_.get(), kOther1);
    WaitFor(
        "the other profile's window", [this] { return Other() && Shown(Other()) == kOther1; },
        [this] { After([this] { InTheOtherProfile(); }); });
  }
  void InTheOtherProfile() {
    Check("one_window_for_two_presses", OtherWindows() == 1);
    Check("other_profile_in_front", InFrontOf(Other(), little_.get()));
    Check("window_with_tabs_hidden", !main_->GetWindow()->IsVisible());
    // Its other space, from the little window in front again.
    little_->GetWindow()->Activate();
    Press(little_.get(), kOther2);
    WaitFor(
        "its other space", [this] { return Shown(Other()) == kOther2; },
        [this] {
          Check("other_space_in_front", InFrontOf(Other(), little_.get()));
          little_->GetWindow()->Activate();
          Press(little_.get(), kOther2);  // the one it shows
          After([this] {
            Check("shown_space_in_front", InFrontOf(Other(), little_.get()));
            BackBehindLittle();
          });
        });
  }

  // A space of the little window's profile brings its hidden window back, behind it. Picked in the
  // Spaces menu, which ticks the space the button names and does what the key does.
  void BackBehindLittle() {
    little_->GetWindow()->Activate();
    NSMenu* menu = [NSApp.mainMenu itemWithTitle:@"Spaces"].submenu;
    [menu.delegate menuNeedsUpdate:menu];
    NSMenuItem* ticked = nil;
    NSInteger own = -1;
    for (NSMenuItem* item in menu.itemArray) {
      if (item.state == NSControlStateValueOn) {
        ticked = item;
      }
      if ([item.title containsString:base::SysUTF8ToNSString(kOwn)]) {
        own = [menu indexOfItem:item];
      }
    }
    Check("menu_ticks_the_buttons_space",
          ticked && [ticked.title containsString:base::SysUTF8ToNSString(first_)]);
    Check("menu_lists_own_space", own >= 0);
    if (own >= 0) {
      [menu performActionForItemAtIndex:own];
    }
    After([this] {
      Check("hidden_window_back", main_->GetWindow()->IsVisible() && Shown(main_.get()) == kOwn);
      Check("other_window_gone", !Other()->GetWindow()->IsVisible());
      Check("behind_little_window", InFrontOf(little_.get(), main_.get()));
      Check("label_after_coming_back", Label() == OpenInSpaceLabel(kOwn));
      PeekAcrossProfiles();
    });
  }

  // A Peek waits while another profile's space is up, and has the keyboard when its window is back.
  void PeekAcrossProfiles() {
    main_->GetWindow()->Activate();
    ShowNewContentsInPeek(
        main_.get(),
        content::WebContents::Create(content::WebContents::CreateParams(main_->GetProfile())));
    WaitFor(
        "a Peek",
        [this] {
          return IsPeekShownForTesting(main_.get()) && !IsPeekAnimatingForTesting(main_.get());
        },
        [this] {
          Press(main_.get(), kOther1);
          WaitFor(
              "the other profile's window again",
              [this] { return !main_->GetWindow()->IsVisible() && Shown(Other()) == kOther1; },
              [this] {
                Press(Other(), kOwn);
                WaitFor(
                    "the Peek's window", [this] { return main_->GetWindow()->IsVisible(); },
                    [this] { After([this] { PeekIsBack(); }); });
              });
        });
  }
  void PeekIsBack() {
    Check("peek_waits", IsPeekShownForTesting(main_.get()));
    if (NSApp.active) {
      Check("peek_has_the_keyboard", IsPeekActiveForTesting(main_.get()));
    } else {
      detail_ += " peek_has_the_keyboard=not-checked(the app isn't active)";
    }
    Finish();
  }

  void Finish(const std::string& failure = std::string()) {
    if (!failure.empty()) {
      pass_ = false;
      detail_ += " (" + failure + ")";
    }
    ReportDemo(kKeysMode, pass_, detail_);
  }

  void Check(const std::string& name, bool ok) {
    detail_ += " " + name + "=" + (ok ? "1" : "0");
    pass_ = pass_ && ok;
  }

  // Runs `next` once `test` holds, or fails after ten seconds; also once a window has gone.
  template <typename T, typename N>
  void WaitFor(const std::string& what, T test, N next, int tries = kTries) {
    PostDemoTask(base::BindOnce(
                     [](SpaceKeysDemo* demo, std::string what, T test, N next, int tries) {
                       if (!demo->main_ || tries == 0) {
                         demo->Finish("timed out waiting for " + what);
                       } else if (test()) {
                         next();
                       } else {
                         demo->WaitFor(what, test, next, tries - 1);
                       }
                     },
                     base::Unretained(this), what, test, next, tries),
                 base::Milliseconds(100));
  }
  // Runs `next` once windows have settled.
  template <typename N>
  void After(N next) {
    PostDemoTask(base::BindOnce([](N next) { next(); }, next), base::Milliseconds(700));
  }

  static void Add(const std::string& name, const std::string& profile) {
    Space space;
    space.id = "lb-demo-" + name;
    space.name = name;
    space.icon = SpaceIcons()[2];
    space.profile = profile;
    AppendSpace(*g_browser_process->local_state(), space);
  }
  std::string IdOf(const std::string& name) { return "lb-demo-" + name; }

  // Presses the key of the space called `name` in `browser`'s window, as the window gets it from
  // the system: whatever has the keyboard focus.
  void Press(BrowserWindowInterface* browser, const std::string& name) {
    const std::vector<Space> spaces = SidebarController::FromBrowser(main_.get())->GetSpaces();
    for (size_t i = 0; i < spaces.size() && i < 9; ++i) {
      if (spaces[i].name == name) {
        BrowserView::GetBrowserViewForBrowser(browser)
            ->GetWidget()
            ->GetFocusManager()
            ->ProcessAccelerator(SpaceKeyAccelerators()[i]);
        return;
      }
    }
    Check("key_for_" + name, false);
  }

  static std::string Shown(BrowserWindowInterface* browser) {
    SidebarController* controller = SidebarController::FromBrowser(browser);
    const std::vector<Space> spaces = controller ? controller->GetSpaces() : std::vector<Space>();
    const size_t active = controller ? controller->GetActiveIndex() : 0;
    return active < spaces.size() ? spaces[active].name : std::string();
  }
  std::u16string Label() { return GetOpenInSpaceLabelForTesting(Little()); }

  static BrowserWindowInterface* Little() { return OnlyLittleWindow(); }
  // The windows with tabs of the other profile: how many, and the last used.
  size_t OtherWindows() {
    size_t count = 0;
    ForEachCurrentBrowserWindowInterfaceOrderedByActivation([&](BrowserWindowInterface* b) {
      count += SidebarController::FromBrowser(b) && b->GetProfile() != main_->GetProfile();
      return true;
    });
    return count;
  }
  BrowserWindowInterface* Other() {
    BrowserWindowInterface* found = nullptr;
    ForEachCurrentBrowserWindowInterfaceOrderedByActivation([&](BrowserWindowInterface* b) {
      if (SidebarController::FromBrowser(b) && b->GetProfile() != main_->GetProfile()) {
        found = b;
      }
      return !found;
    });
    return found;
  }

  base::WeakPtr<BrowserWindowInterface> main_;
  base::WeakPtr<BrowserWindowInterface> little_;
  const std::string first_;  // the space the window started in
  std::string detail_;
  bool pass_ = true;
};

}  // namespace

void RunSpaceKeysDemo(BrowserWindowInterface* browser) {
  FailDemoAfter(kKeysMode, base::Seconds(90));
  (new SpaceKeysDemo(browser))->Start();
}

}  // namespace lb

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/lock/lock_windows.h"

#import <Cocoa/Cocoa.h>
#include <CoreFoundation/CoreFoundation.h>
#include <IOKit/pwr_mgt/IOPMLib.h>
#include <unistd.h>

#include <algorithm>
#include <utility>

#include "base/apple/bridging.h"
#include "base/apple/foundation_util.h"
#include "base/apple/scoped_cftyperef.h"
#include "base/functional/callback.h"
#include "base/no_destructor.h"
#include "base/strings/sys_string_conversions.h"
#include "base/task/current_thread.h"
#include "base/task/sequenced_task_runner.h"
#include "base/timer/elapsed_timer.h"
#include "chrome/app/chrome_command_ids.h"
#include "lb/browser/ui/views/lock/lock_question_mac.h"
#include "lb/browser/ui/views/lock/lock_screen.h"
#include "lb/browser/unlock/locked_commands.h"
#include "ui/gfx/geometry/point.h"
#import "ui/gfx/mac/coordinate_conversion.h"
#include "ui/views/cocoa/native_widget_mac_ns_window_host.h"
#include "ui/views/controls/menu/menu_controller.h"
#include "ui/views/view.h"
#include "ui/views/widget/widget.h"
#include "ui/views/widget/widget_delegate.h"

namespace lb {
namespace {

views::Widget* WidgetOf(NSWindow* window) {
  return views::Widget::GetWidgetForNativeWindow(gfx::NativeWindow(window));
}

// The name of the widget a popped-out video is in (Chromium's VideoOverlayWindowViews).
bool IsPoppedOutVideo(NSWindow* window) {
  views::Widget* widget = WidgetOf(window);
  return widget && widget->GetName() == "PictureInPictureWindow";
}

// The menu bar's own window and its open menus, which the system draws. A tooltip is no such one: it
// may name a tab.
bool IsSystems(NSWindow* window) {
  return window.level >= NSMainMenuWindowLevel && !window.canBecomeKeyWindow && !WidgetOf(window) &&
         ![NSStringFromClass(window.class) containsString:@"ToolTip"];
}

// Keeps the app's windows out of sight while the browser is locked. Not closed or ordered out: a
// sheet or a bubble would take that as its end. A window's alpha is the app's to change at any
// time, with nothing told (a fade, or Chromium showing a window once it has its first frame), so
// it is looked at each time the run loop is about to wait, which is before anything is drawn.
class WindowHider {
 public:
  static WindowHider& Get() {
    static base::NoDestructor<WindowHider> hider;
    return *hider;
  }

  WindowHider() {
    // The menus open now: a page's own come as menus of the system's.
    open_menus_ = [NSHashTable weakObjectsHashTable];
    NSHashTable<NSMenu*>* menus = open_menus_;
    NSNotificationCenter* center = NSNotificationCenter.defaultCenter;
    [center addObserverForName:NSMenuDidBeginTrackingNotification
                        object:nil
                         queue:nil
                    usingBlock:^(NSNotification* note) {
                      [menus addObject:note.object];
                    }];
    [center addObserverForName:NSMenuDidEndTrackingNotification
                        object:nil
                         queue:nil
                    usingBlock:^(NSNotification* note) {
                      [menus removeObject:note.object];
                    }];
  }

  void Hide(base::RepeatingCallback<std::vector<gfx::NativeWindow>()> covered,
            base::RepeatingClosure ask) {
    if (observer_) {
      return;
    }
    covered_ = std::move(covered);
    ask_ = std::move(ask);
    before_ = [NSHashTable weakObjectsHashTable];
    for (NSWindow* window in NSApp.windows) {
      if (window.visible) {
        [before_ addObject:window];
      }
    }
    views::MenuController::CancelAllActive(/*disable_animation=*/true);
    for (NSMenu* menu in open_menus_.allObjects) {
      [menu cancelTrackingWithoutAnimation];
    }
    Look();
    CFRunLoopObserverContext context = {.info = this};
    // Before Core Animation's own observer, which draws (2000000).
    observer_.reset(CFRunLoopObserverCreate(
        kCFAllocatorDefault, kCFRunLoopBeforeWaiting | kCFRunLoopExit, /*repeats=*/true,
        /*order=*/1'000'000,
        [](CFRunLoopObserverRef, CFRunLoopActivity, void* self) {
          static_cast<WindowHider*>(self)->Look();
        },
        &context));
    CFRunLoopAddObserver(CFRunLoopGetMain(), observer_.get(), kCFRunLoopCommonModes);
    monitor_ = [NSEvent
        addLocalMonitorForEventsMatchingMask:NSEventMaskKeyDown | NSEventMaskKeyUp |
                                             NSEventMaskLeftMouseDown | NSEventMaskLeftMouseUp
                                     handler:^NSEvent*(NSEvent* event) {
                                       return WindowHider::Get().Takes(event) ? nil : event;
                                     }];
  }

  void Show() {
    if (!observer_) {
      return;
    }
    CFRunLoopObserverInvalidate(observer_.get());
    observer_.reset();
    [NSEvent removeMonitor:monitor_];
    monitor_ = nil;
    for (const HiddenWindow& hidden : hidden_) {
      if (NSWindow* window = hidden.window) {
        window.alphaValue = hidden.alpha;
        window.ignoresMouseEvents = hidden.ignored_mouse;
        window.accessibilityHidden = hidden.accessibility_hidden;
        // Unless something else in it took the keyboard since.
        if (hidden.typed_into && window.firstResponder == window) {
          [window makeFirstResponder:hidden.typed_into];
        }
      }
    }
    hidden_.clear();
    // A window that isn't a sheet, as a Peek, takes the keyboard back from the one under it.
    if (had_keyboard_.visible && NSApp.keyWindow == took_keyboard_) {
      [had_keyboard_ makeKeyWindow];
    }
    had_keyboard_ = took_keyboard_ = nil;
    for (NSWindow* window in NSApp.windows) {
      if (window.miniaturized) {
        window.miniwindowImage = nil;
      }
      window.touchBar = nil;  // made again
    }
    covered_.Reset();
    ask_.Reset();
  }

  bool OutOfReachForDemo() const {
    return std::ranges::all_of(hidden_, [](const HiddenWindow& hidden) {
      NSWindow* window = hidden.window;
      return !window || (window.alphaValue == 0 && window.ignoresMouseEvents &&
                         window.accessibilityHidden && window.firstResponder == window &&
                         (window != NSApp.keyWindow || window.sheetParent));
    });
  }

 private:
  // A window put out of sight, and how it was, or would be by now.
  struct HiddenWindow {
    __weak NSWindow* window;
    CGFloat alpha;
    BOOL ignored_mouse;
    BOOL accessibility_hidden;
    // What the keyboard was in, taken from it: the menu bar's Edit and Services act on that.
    __weak NSResponder* typed_into = nil;
  };

  static void TakeKeyboardFrom(HiddenWindow& hidden) {
    NSWindow* window = hidden.window;
    NSResponder* responder = window.firstResponder;
    if (!responder || responder == window) {
      return;
    }
    // A text field of AppKit's types in an editor the window lends it.
    NSText* editor = base::apple::ObjCCast<NSText>(responder);
    if (editor.fieldEditor) {
      responder = base::apple::ObjCCast<NSResponder>(editor.delegate);
    }
    if ([window makeFirstResponder:nil]) {
      hidden.typed_into = responder;
    }
  }

  std::vector<HiddenWindow>::const_iterator Find(NSWindow* window) const {
    return std::ranges::find_if(hidden_,
                                [&](const HiddenWindow& hidden) { return hidden.window == window; });
  }

  // A question about quitting, or closing a window, asked since the browser locked: only those
  // commands work then, so nothing else asks one. It names no page.
  bool IsQuestion(NSWindow* window) {
    if ([before_ containsObject:window]) {
      return false;
    }
    if (window == NSApp.modalWindow) {
      return true;
    }
    views::Widget* widget = WidgetOf(window);
    views::View* contents =
        widget && widget->widget_delegate() ? widget->widget_delegate()->GetContentsView() : nullptr;
    return contents && contents->GetClassName() == "DownloadInProgressDialogView";
  }

  bool IsCovered(NSWindow* window) {
    return std::ranges::contains(covered_.Run(), gfx::NativeWindow(window));
  }

  void Look() {
    std::erase_if(hidden_, [](const HiddenWindow& hidden) { return !hidden.window; });
    const std::vector<gfx::NativeWindow> covered = covered_.Run();
    for (NSWindow* window in NSApp.windows) {
      const bool is_covered = std::ranges::contains(covered, gfx::NativeWindow(window));
      if (window.miniaturized && window.miniwindowImage != NSApp.applicationIconImage) {
        window.miniwindowImage = NSApp.applicationIconImage;
      }
      // One that never showed isn't touched: Chromium notes the alpha a window has as it shows it.
      if (!window.visible && !window.miniaturized && !NSApp.hidden) {
        continue;
      }
      if (is_covered || IsPoppedOutVideo(window) || IsSystems(window) || IsQuestion(window)) {
        continue;
      }
      auto it = std::ranges::find_if(
          hidden_, [&](const HiddenWindow& hidden) { return hidden.window == window; });
      if (it == hidden_.end()) {
        hidden_.push_back({window, window.alphaValue, window.ignoresMouseEvents,
                           window.accessibilityHidden});
        window.accessibilityHidden = YES;
        window.ignoresMouseEvents = YES;
        window.alphaValue = 0;
        TakeKeyboardFrom(hidden_.back());
        continue;
      }
      TakeKeyboardFrom(*it);
      // Changed since: that is how it will be.
      if (window.alphaValue != 0) {
        it->alpha = window.alphaValue;
        window.alphaValue = 0;
      }
      if (!window.ignoresMouseEvents) {
        it->ignored_mouse = NO;
        window.ignoresMouseEvents = YES;
      }
    }
    // The keyboard goes to the lock screen, but for a sheet's, which AppKit gives to no other.
    NSWindow* key = NSApp.keyWindow;
    if (key && Find(key) != hidden_.end() && !key.sheetParent && key != NSApp.modalWindow) {
      if (NSWindow* under = CoveredFor(key, covered)) {
        had_keyboard_ = key;
        took_keyboard_ = under;
        [under makeKeyWindow];
      }
    }
  }

  // The covered window `window` belongs to, or any in sight.
  static NSWindow* CoveredFor(NSWindow* window, const std::vector<gfx::NativeWindow>& covered) {
    for (NSWindow* parent = window; parent; parent = parent.sheetParent ?: parent.parentWindow) {
      if (std::ranges::contains(covered, gfx::NativeWindow(parent)) && !parent.attachedSheet) {
        return parent;
      }
    }
    for (gfx::NativeWindow other : covered) {
      NSWindow* candidate = other.GetNativeNSWindow();
      if (candidate.visible && !candidate.attachedSheet) {
        return candidate;
      }
    }
    return nil;
  }

  // Whether the event goes no further: a hidden window gets none.
  bool Takes(NSEvent* event) {
    NSWindow* window = event.window ?: NSApp.keyWindow;
    if (!window) {
      return false;
    }
    if (event.type == NSEventTypeLeftMouseDown || event.type == NSEventTypeLeftMouseUp) {
      // A window with a sheet takes no clicks: one on its lock screen asks. Its buttons are above
      // that.
      NSWindow* sheet = window.attachedSheet;
      if (!sheet || Find(sheet) == hidden_.end() || !IsCovered(window) ||
          !NSPointInRect(event.locationInWindow, window.contentLayoutRect)) {
        return Find(window) != hidden_.end();
      }
      if (event.type == NSEventTypeLeftMouseUp) {
        ask_.Run();
      }
      return true;
    }
    if (Find(window) == hidden_.end()) {
      return false;
    }
    if (event.type == NSEventTypeKeyDown && !event.ARepeat) {
      NSString* keys = event.charactersIgnoringModifiers.lowercaseString;
      const char16_t key = keys.length ? [keys characterAtIndex:0] : u'\0';
      switch (KeyWhileLocked(key, event.modifierFlags & NSEventModifierFlagCommand)) {
        case LockedKey::kAsk:
          ask_.Run();
          break;
        case LockedKey::kMenu:
          [NSApp.mainMenu performKeyEquivalent:event];
          break;
        case LockedKey::kNowhere:
          break;
      }
    }
    return true;
  }

  base::RepeatingCallback<std::vector<gfx::NativeWindow>()> covered_;
  base::RepeatingClosure ask_;
  std::vector<HiddenWindow> hidden_;
  // The windows in sight as the browser locked.
  NSHashTable<NSWindow*>* __strong before_;
  NSHashTable<NSMenu*>* __strong open_menus_;
  // The hidden window the keyboard was last in, and the one it went to instead.
  __weak NSWindow* had_keyboard_;
  __weak NSWindow* took_keyboard_;
  base::apple::ScopedCFTypeRef<CFRunLoopObserverRef> observer_;
  id __strong monitor_;
};

// Not Window: it has Minimise, and names the windows as their titles do.
NSArray<NSMenuItem*>* PageMenus() {
  NSMutableArray<NSMenuItem*>* menus = [NSMutableArray array];
  for (int tag : {IDC_HISTORY_MENU, IDC_BOOKMARKS_MENU, IDC_TAB_MENU}) {
    if (NSMenuItem* item = [NSApp.mainMenu itemWithTag:tag]) {
      [menus addObject:item];
    }
  }
  // Ours, in place of Chromium's Profiles (spaces_menu_mac.mm).
  if (NSMenuItem* spaces = [NSApp.mainMenu itemWithTitle:@"Spaces"]) {
    [menus addObject:spaces];
  }
  return menus;
}

}  // namespace

NSModalResponse RunQuestion(NSAlert* alert) {
  if (IsBrowserLocked()) {
    return [alert runModal];
  }
  NSTimer* look = [NSTimer timerWithTimeInterval:1
                                         repeats:YES
                                           block:^(NSTimer*) {
                                             if (LockIfDue()) {
                                               [NSApp abortModal];
                                             }
                                           }];
  [NSRunLoop.mainRunLoop addTimer:look forMode:NSRunLoopCommonModes];
  const NSModalResponse answer = [alert runModal];
  [look invalidate];
  return answer;
}

void WatchOpenMenus() {
  WindowHider::Get();
}

void HideAppWindowsBut(base::RepeatingCallback<std::vector<gfx::NativeWindow>()> covered,
                       base::RepeatingClosure ask) {
  WindowHider::Get().Hide(std::move(covered), std::move(ask));
}

void ShowAppWindows() {
  WindowHider::Get().Show();
}

std::vector<gfx::NativeWindow> AppWindowsInSightForDemo() {
  std::vector<gfx::NativeWindow> windows;
  for (NSWindow* window in NSApp.windows) {
    if (window.visible && window.alphaValue > 0 && !IsSystems(window)) {
      windows.emplace_back(window);
    }
  }
  return windows;
}

bool HiddenWindowsOutOfReachForDemo() {
  return WindowHider::Get().OutOfReachForDemo();
}

void PressReturnForDemo(gfx::NativeWindow window) {
  for (NSEventType type : {NSEventTypeKeyDown, NSEventTypeKeyUp}) {
    [NSApp postEvent:[NSEvent keyEventWithType:type
                                             location:NSZeroPoint
                                        modifierFlags:0
                                            timestamp:NSProcessInfo.processInfo.systemUptime
                                         windowNumber:window.GetNativeNSWindow().windowNumber
                                              context:nil
                                           characters:@"\r"
                          charactersIgnoringModifiers:@"\r"
                                            isARepeat:NO
                                              keyCode:36]
             atStart:NO];
  }
}

void ClickForDemo(gfx::NativeWindow window, const gfx::Point& on_screen) {
  const NSPoint point =
      [window.GetNativeNSWindow() convertPointFromScreen:gfx::ScreenPointToNSPoint(on_screen)];
  for (NSEventType type : {NSEventTypeLeftMouseDown, NSEventTypeLeftMouseUp}) {
    [NSApp postEvent:[NSEvent mouseEventWithType:type
                                        location:point
                                   modifierFlags:0
                                       timestamp:NSProcessInfo.processInfo.systemUptime
                                    windowNumber:window.GetNativeNSWindow().windowNumber
                                         context:nil
                                     eventNumber:0
                                      clickCount:1
                                        pressure:type == NSEventTypeLeftMouseDown ? 1 : 0]
             atStart:NO];
  }
}

bool LockClosesMenuForDemo(base::OnceClosure lock) {
  NSMenu* menu = [[NSMenu alloc] initWithTitle:@""];
  [menu addItemWithTitle:@"A page's link" action:nil keyEquivalent:@""];
  // Left open, it would wait for the user.
  constexpr base::TimeDelta kGiveUp = base::Seconds(3);
  [menu performSelector:@selector(cancelTracking)
             withObject:nil
             afterDelay:kGiveUp.InSecondsF()
                inModes:@[ NSRunLoopCommonModes ]];
  // As a page's own menu, which the browser's tasks go on under.
  base::CurrentThread::ScopedAllowApplicationTasksInNativeNestedLoop allow;
  base::SequencedTaskRunner::GetCurrentDefault()->PostDelayedTask(FROM_HERE, std::move(lock),
                                                                 base::Milliseconds(500));
  const base::ElapsedTimer open;
  [menu popUpMenuPositioningItem:nil atLocation:NSEvent.mouseLocation inView:nil];
  [NSObject cancelPreviousPerformRequestsWithTarget:menu];
  return open.Elapsed() > base::Milliseconds(400) && open.Elapsed() < kGiveUp;
}

bool LockEndsQuestionForDemo(base::OnceClosure lock) {
  NSAlert* alert = [[NSAlert alloc] init];
  alert.messageText = @"A question";
  constexpr base::TimeDelta kGiveUp = base::Seconds(5);
  __block base::OnceClosure go = std::move(lock);
  NSTimer* locks = [NSTimer timerWithTimeInterval:0.5
                                          repeats:NO
                                            block:^(NSTimer*) {
                                              std::move(go).Run();
                                            }];
  // Left open, it would wait for the user.
  NSTimer* gives_up = [NSTimer timerWithTimeInterval:kGiveUp.InSecondsF()
                                             repeats:NO
                                               block:^(NSTimer*) {
                                                 [NSApp abortModal];
                                               }];
  for (NSTimer* timer in @[ locks, gives_up ]) {
    [NSRunLoop.mainRunLoop addTimer:timer forMode:NSRunLoopCommonModes];
  }
  const base::ElapsedTimer open;
  const NSModalResponse answer = RunQuestion(alert);
  [gives_up invalidate];
  return answer == NSModalResponseAbort && open.Elapsed() < kGiveUp;
}

bool HasKeyboardForDemo(gfx::NativeWindow window) {
  NSWindow* key = window.GetNativeNSWindow();
  return key == NSApp.keyWindow && key.firstResponder != key;
}

std::vector<std::u16string> WorkingMenuItemsForDemo() {
  std::vector<std::u16string> working;
  NSMutableArray<NSMenu*>* menus = [NSMutableArray arrayWithObject:NSApp.mainMenu];
  while (menus.count) {
    NSMenu* menu = menus.lastObject;
    [menus removeLastObject];
    // As when it opens: Share makes its items then.
    if ([menu.delegate respondsToSelector:@selector(menuNeedsUpdate:)]) {
      [menu.delegate menuNeedsUpdate:menu];
    }
    [menu update];
    for (NSMenuItem* item in menu.itemArray) {
      if (item.hidden || item.separatorItem) {
        continue;
      }
      if (item.submenu) {
        // The system's own, which name nothing of ours.
        if (item.submenu != NSApp.servicesMenu) {
          [menus addObject:item.submenu];
        }
      } else if (item.enabled && item.action) {
        working.push_back(base::SysNSStringToUTF16(item.title));
      }
    }
  }
  return working;
}

std::u16string NowPlayingForDemo() {
  // MediaPlayer is loaded once Chromium has media controls to show.
  id center = [NSClassFromString(@"MPNowPlayingInfoCenter") valueForKey:@"defaultCenter"];
  NSDictionary* info = base::apple::ObjCCast<NSDictionary>([center valueForKey:@"nowPlayingInfo"]);
  return base::SysNSStringToUTF16(base::apple::ObjCCast<NSString>(info[@"title"]));
}

bool IsInAnotherProcess(views::Widget* widget) {
  auto* host = views::NativeWidgetMacNSWindowHost::GetFromNativeWindow(widget->GetNativeWindow());
  return host && host->application_host();
}

void SetPageMenusHidden(bool hidden) {
  // A hidden item's keys don't work either.
  for (NSMenuItem* item in PageMenus()) {
    item.hidden = hidden;
  }
}

bool PageMenusHiddenForDemo() {
  NSArray<NSMenuItem*>* menus = PageMenus();
  for (NSMenuItem* item in menus) {
    if (!item.hidden) {
      return false;
    }
  }
  return menus.count == 4;
}

bool DisplayKeptOn() {
  // The browser's own: another app's video isn't someone at the browser, and an app that always
  // keeps the display on would have it never lock.
  base::apple::ScopedCFTypeRef<CFDictionaryRef> by_process;
  if (IOPMCopyAssertionsByProcess(by_process.InitializeInto()) != kIOReturnSuccess ||
      !by_process) {
    return false;
  }
  NSDictionary* all = base::apple::CFToNSPtrCast(by_process.get());
  for (NSDictionary* assertion in base::apple::ObjCCast<NSArray>(all[@(getpid())])) {
    NSString* type = base::apple::ObjCCast<NSString>(
        assertion[base::apple::CFToNSPtrCast(kIOPMAssertionTypeKey)]);
    NSNumber* level = base::apple::ObjCCast<NSNumber>(
        assertion[base::apple::CFToNSPtrCast(kIOPMAssertionLevelKey)]);
    if (level.intValue != kIOPMAssertionLevelOff &&
        ([type isEqualToString:base::apple::CFToNSPtrCast(
                                   kIOPMAssertionTypePreventUserIdleDisplaySleep)] ||
         [type isEqualToString:base::apple::CFToNSPtrCast(kIOPMAssertionTypeNoDisplaySleep)])) {
      return true;
    }
  }
  return false;
}

bool AppIsInFront() {
  return NSApp.active;
}

void WatchAppFront(base::RepeatingClosure on_front, base::RepeatingClosure on_back) {
  const auto watch = [](NSNotificationName name, base::RepeatingClosure run) {
    [NSNotificationCenter.defaultCenter addObserverForName:name
                                                    object:nil
                                                     queue:nil
                                                usingBlock:^(NSNotification*) {
                                                  run.Run();
                                                }];
  };
  watch(NSApplicationDidBecomeActiveNotification, on_front);
  watch(NSApplicationDidResignActiveNotification, on_back);
}

}  // namespace lb

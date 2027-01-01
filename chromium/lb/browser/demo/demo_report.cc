// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/demo/demo_report.h"

#include "base/logging.h"
#include "chrome/browser/browser_process.h"
#include "chrome/browser/profiles/profile.h"
#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/views/frame/browser_view.h"
#include "chrome/browser/ui/views/frame/browser_widget.h"
#include "chrome/browser/ui/views/tabs/common/tab_collection_node.h"
#include "chrome/browser/ui/views/tabs/common/tab_drag_handler.h"
#include "chrome/browser/ui/views/tabs/common/tab_strip_collection_controller.h"
#include "chrome/browser/ui/views/tabs/common/tab_view.h"
#include "chrome/browser/ui/views/tabs/shared/tab_strip_types.h"
#include "components/input/native_web_keyboard_event.h"
#include "components/javascript_dialogs/app_modal_dialog_controller.h"
#include "components/javascript_dialogs/app_modal_dialog_queue.h"
#include "components/javascript_dialogs/app_modal_dialog_view.h"
#include "components/prefs/pref_service.h"
#include "components/tabs/public/tab_interface.h"
#include "content/public/browser/render_widget_host.h"
#include "content/public/browser/render_widget_host_view.h"
#include "content/public/browser/web_contents.h"
#include "lb/browser/media/auto_pip.h"
#include "lb/browser/spaces/archive_store.h"
#include "lb/browser/ui/views/importer/import_dialog.h"
#include "lb/browser/ui/views/password/password_manager_choice_dialog.h"
#include "lb/browser/ui/views/search/search_choice_dialog.h"
#include "third_party/blink/public/common/input/web_input_event.h"
#include "ui/base/models/menu_model.h"
#include "ui/events/base_event_utils.h"
#include "ui/events/event.h"
#include "ui/events/event_constants.h"
#include "ui/views/view.h"
#include "ui/views/view_tracker.h"
#include "ui/views/view_utils.h"

namespace lb {

void DemoChecks::Expect(bool condition, const std::string& what) {
  if (!condition) {
    ok = false;
    detail += " FAIL(" + what + ")";
  }
}

void DemoChecks::Check(bool condition, const std::string& name) {
  detail += " " + name + "=" + (condition ? "1" : "0");
  ok = ok && condition;
}

void SkipFirstRunQuestionsForDemo(Profile* profile) {
  g_browser_process->local_state()->SetBoolean(kImportOfferedPref, true);
  profile->GetPrefs()->SetBoolean(kSearchChoiceShownPref, true);
  profile->GetPrefs()->SetBoolean(kPasswordManagerChoiceShownPref, true);
  MarkAutoPipAsked(*profile->GetPrefs());
  MarkAutoArchiveAsked(*g_browser_process->local_state());
  g_browser_process->local_state()->SetBoolean(kBrowserLockAskedPref, true);
}

void ClickViewForDemo(views::View* view, std::optional<gfx::Point> point) {
  const gfx::Point at = point.value_or(view->GetLocalBounds().CenterPoint());
  view->OnMousePressed(ui::MouseEvent(ui::EventType::kMousePressed, at, at, ui::EventTimeForNow(),
                                      ui::EF_LEFT_MOUSE_BUTTON, ui::EF_LEFT_MOUSE_BUTTON));
  view->OnMouseReleased(ui::MouseEvent(ui::EventType::kMouseReleased, at, at, ui::EventTimeForNow(),
                                       ui::EF_LEFT_MOUSE_BUTTON, ui::EF_LEFT_MOUSE_BUTTON));
}

namespace {

// Sends the page in `contents` a key's `types`, with `text` as what it types (0 for nothing).
void SendKeyForDemo(content::WebContents* contents,
                    ui::KeyboardCode code,
                    ui::DomKey key,
                    ui::DomCode dom_code,
                    int modifiers,
                    char16_t text,
                    const std::vector<blink::WebInputEvent::Type>& types) {
  content::RenderWidgetHostView* view = contents->GetRenderWidgetHostView();
  if (!view) {
    return;
  }
  for (blink::WebInputEvent::Type type : types) {
    input::NativeWebKeyboardEvent event(type, modifiers, ui::EventTimeForNow());
    event.windows_key_code = code;
    event.dom_key = key;
    event.dom_code = static_cast<int>(dom_code);
    event.text[0] = text;
    event.unmodified_text[0] = text;
    view->GetRenderWidgetHost()->ForwardKeyboardEvent(event);
  }
}

}  // namespace

void PressKeyForDemo(content::WebContents* contents,
                     ui::KeyboardCode code,
                     ui::DomKey key,
                     ui::DomCode dom_code,
                     int modifiers) {
  SendKeyForDemo(contents, code, key, dom_code, modifiers, 0,
                 {blink::WebInputEvent::Type::kRawKeyDown, blink::WebInputEvent::Type::kKeyUp});
}

void TypeForDemo(content::WebContents* contents) {
  SendKeyForDemo(contents, ui::VKEY_A, ui::DomKey::FromCharacter('a'), ui::DomCode::US_A, 0, u'a',
                 {blink::WebInputEvent::Type::kRawKeyDown, blink::WebInputEvent::Type::kChar,
                  blink::WebInputEvent::Type::kKeyUp});
}

content::WebContents* PageWithDialogForDemo() {
  auto* dialogs = javascript_dialogs::AppModalDialogQueue::GetInstance();
  return dialogs->HasActiveDialog() && dialogs->active_dialog()->view()
             ? dialogs->active_dialog()->web_contents()
             : nullptr;
}

void AnswerPageDialogForDemo(bool accept) {
  if (!PageWithDialogForDemo()) {
    return;
  }
  javascript_dialogs::AppModalDialogView* dialog =
      javascript_dialogs::AppModalDialogQueue::GetInstance()->active_dialog()->view();
  if (accept) {
    dialog->AcceptAppModalDialog();
  } else {
    dialog->CancelAppModalDialog();
  }
}

std::vector<views::View*> ViewTreeForDemo(views::View* root) {
  std::vector<views::View*> views;
  std::vector<views::View*> stack;
  if (root) {
    stack.push_back(root);
  }
  while (!stack.empty()) {
    views::View* view = stack.back();
    stack.pop_back();
    views.push_back(view);
    for (views::View* child : view->children()) {
      stack.push_back(child);
    }
  }
  return views;
}

content::WebContents* ActiveContentsForDemo(BrowserWindowInterface* browser) {
  tabs::TabInterface* tab = browser ? browser->GetActiveTabInterface() : nullptr;
  return tab ? tab->GetContents() : nullptr;
}

views::View* WindowViewForDemo(BrowserWindowInterface* browser) {
  return BrowserView::GetBrowserViewForBrowser(browser);
}

bool MenuHasForDemo(const ui::MenuModel* menu, int command) {
  for (size_t i = 0; menu && i < menu->GetItemCount(); ++i) {
    if (menu->GetCommandIdAt(i) == command) {
      return true;
    }
  }
  return false;
}

bool WindowMenuHasForDemo(BrowserWindowInterface* browser, int command) {
  BrowserView* view = BrowserView::GetBrowserViewForBrowser(browser);
  return MenuHasForDemo(view ? view->browser_widget()->GetSystemMenuModel() : nullptr, command);
}

TabView* FindTabViewForDemo(BrowserWindowInterface* browser, const tabs::TabInterface* tab) {
  if (!tab) {
    return nullptr;
  }
  for (TabView* row : FindViewsForDemo<TabView>(WindowViewForDemo(browser))) {
    if (row->collection_node() && row->GetTabInterface() == tab) {
      return row;
    }
  }
  return nullptr;
}

void SimulateTabDragForDemo(BrowserWindowInterface* browser,
                            tabs::TabInterface* tab,
                            const std::vector<int>& screen_ys,
                            bool drop) {
  TabView* row = FindTabViewForDemo(browser, tab);
  if (!row) {
    VLOG(1) << "demo drag: no row";
    return;
  }
  SimulateViewDragForDemo(browser, row, screen_ys, drop);
}

namespace {

// The drag handler of `browser`'s tab strip, through any of its tab rows.
TabDragHandler* DragHandlerForDemo(BrowserWindowInterface* browser) {
  for (TabView* row : FindViewsForDemo<TabView>(WindowViewForDemo(browser))) {
    if (row->collection_node()) {
      return &const_cast<TabStripCollectionController*>(row->collection_node()->GetController())
                  ->GetDragHandler();
    }
  }
  return nullptr;
}

}  // namespace

bool StartViewDragForDemo(views::View* view, const std::vector<int>& screen_ys) {
  const gfx::Point start = view->GetLocalBounds().CenterPoint();
  ui::MouseEvent press(ui::EventType::kMousePressed, start, start, ui::EventTimeForNow(),
                       ui::EF_LEFT_MOUSE_BUTTON, ui::EF_LEFT_MOUSE_BUTTON);
  view->OnMousePressed(press);
  return ContinueViewDragForDemo(view, screen_ys);
}

bool ContinueViewDragForDemo(views::View* view, const std::vector<int>& screen_ys) {
  views::ViewTracker tracker(view);
  const int screen_x = view->GetBoundsInScreen().CenterPoint().x();
  for (int y : screen_ys) {
    if (!tracker.view()) {
      VLOG(1) << "demo drag: view destroyed mid-drag";
      return false;
    }
    gfx::Point point(screen_x, y);
    views::View::ConvertPointFromScreen(view, &point);
    ui::MouseEvent drag(ui::EventType::kMouseDragged, point, point, ui::EventTimeForNow(),
                        ui::EF_LEFT_MOUSE_BUTTON, 0);
    view->OnMouseDragged(drag);
  }
  return tracker.view() != nullptr;
}

void EndTabDragForDemo(BrowserWindowInterface* browser, bool drop) {
  if (TabDragHandler* handler = DragHandlerForDemo(browser)) {
    handler->EndDrag(drop ? EndDragReason::kComplete : EndDragReason::kCancel);
  }
}

void SimulateViewDragForDemo(BrowserWindowInterface* browser,
                             views::View* view,
                             const std::vector<int>& screen_ys,
                             bool drop) {
  if (StartViewDragForDemo(view, screen_ys)) {
    EndTabDragForDemo(browser, drop);
  }
}

std::vector<int> DragPathForDemo(int from, int to) {
  std::vector<int> ys;
  for (int step = 1; step <= 6; ++step) {
    ys.push_back(from + (to - from) * step / 6);
  }
  return ys;
}

}  // namespace lb

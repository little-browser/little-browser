// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

// The window's buttons on Linux: Chromium draws them in its frame view (OpaqueBrowserFrameView),
// at the window's corners. The sidebar's toolbar row is the window's title row, so trailing ones
// end with it, and all of them hide with a hidden sidebar (lb::kTitleRowButtonsEndKey,
// lb::kWindowButtonsHiddenKey; linux-window-buttons-ui.patch lays them out by these). With the
// system title bar (Chromium's "Use system title bar") the frame has no buttons of its own.

#include <algorithm>

#include "chrome/browser/ui/view_ids.h"
#include "chrome/browser/ui/views/frame/browser_frame_view.h"
#include "chrome/browser/ui/views/frame/browser_view.h"
#include "chrome/browser/ui/views/frame/browser_widget.h"
#include "chrome/browser/ui/views/toolbar/toolbar_view.h"
#include "lb/browser/tabs/window_buttons_row.h"
#include "lb/browser/ui/views/sidebar/sidebar_toolbar.h"
#include "ui/gfx/geometry/rect.h"
#include "ui/views/view.h"
#include "ui/views/view_utils.h"
#include "ui/views/widget/widget.h"
#include "ui/views/window/frame_buttons.h"
#include "ui/views/window/window_button_order_provider.h"

namespace lb {

namespace {

// The room the frame puts between window buttons, at most (the GTK theme's).
constexpr int kButtonSpacing = 6;

BrowserFrameView* FrameViewOf(views::Widget* widget) {
  BrowserView* browser_view = widget ? BrowserView::GetBrowserViewForNativeWindow(
                                           widget->GetNativeWindow())
                                     : nullptr;
  return browser_view && browser_view->browser_widget()
             ? browser_view->browser_widget()->GetFrameView()
             : nullptr;
}

BrowserView* BrowserViewOf(views::View* view) {
  for (; view; view = view->parent()) {
    if (auto* browser_view = views::AsViewClass<BrowserView>(view)) {
      return browser_view;
    }
  }
  return nullptr;
}

// The trailing window buttons' widths together, each with the frame's spacing: from their
// preferred sizes, so it doesn't wait for the frame to lay them out in the row.
int TrailingButtonsWidth(BrowserFrameView* frame) {
  auto preferred = [frame](int id) {
    views::View* button = frame->GetViewByID(id);
    return button ? button->GetPreferredSize().width() : 0;
  };
  int width = 0;
  for (views::FrameButton button :
       views::WindowButtonOrderProvider::GetInstance()->trailing_buttons()) {
    int button_width = 0;
    switch (button) {
      case views::FrameButton::kMinimize:
        button_width = preferred(VIEW_ID_MINIMIZE_BUTTON);
        break;
      case views::FrameButton::kMaximize:
        // Maximise and restore take turns in the same place.
        button_width =
            std::max(preferred(VIEW_ID_MAXIMIZE_BUTTON), preferred(VIEW_ID_RESTORE_BUTTON));
        break;
      case views::FrameButton::kClose:
        button_width = preferred(VIEW_ID_CLOSE_BUTTON);
        break;
    }
    if (button_width > 0) {
      width += button_width + kButtonSpacing;
    }
  }
  return width;
}

// The window's sidebar toolbar lays out again: the room it leaves for the buttons follows them.
void RelayOutToolbar(views::Widget* widget) {
  BrowserView* browser_view =
      widget ? BrowserView::GetBrowserViewForNativeWindow(widget->GetNativeWindow()) : nullptr;
  if (browser_view && browser_view->toolbar()) {
    browser_view->toolbar()->InvalidateLayout();
  }
}

}  // namespace

void SetWindowButtonsShown(views::Widget* widget, bool shown) {
  BrowserFrameView* frame = FrameViewOf(widget);
  if (!frame || frame->GetProperty(kWindowButtonsHiddenKey) == !shown) {
    return;
  }
  frame->SetProperty(kWindowButtonsHiddenKey, !shown);
  frame->InvalidateLayout();
  RelayOutToolbar(widget);
}

bool WindowButtonsShownForTesting(views::Widget* widget) {
  BrowserFrameView* frame = FrameViewOf(widget);
  views::View* close = frame ? frame->GetViewByID(VIEW_ID_CLOSE_BUTTON) : nullptr;
  return close && close->GetVisible();
}

gfx::Rect CloseButtonBoundsForTesting(views::Widget* widget) {
  BrowserFrameView* frame = FrameViewOf(widget);
  views::View* close = frame ? frame->GetViewByID(VIEW_ID_CLOSE_BUTTON) : nullptr;
  if (!close || !close->GetVisible() || !widget->GetRootView()) {
    return gfx::Rect();
  }
  return views::View::ConvertRectToTarget(close->parent(), widget->GetRootView(),
                                          close->bounds());
}

int SidebarToolbarTrailingInset(views::View* toolbar) {
  BrowserView* browser_view = BrowserViewOf(toolbar);
  BrowserFrameView* frame = browser_view ? FrameViewOf(browser_view->GetWidget()) : nullptr;
  if (!frame || !frame->CaptionButtonsOnTrailingEdge()) {
    return 0;  // none at the end (the system title bar, or a layout with all of them leading)
  }
  return TitleRowTrailingInset(IsToolbarInSidebar(toolbar),
                               frame->GetProperty(kWindowButtonsHiddenKey),
                               TrailingButtonsWidth(frame));
}

void UpdateTitleRowButtons(views::View* toolbar) {
  BrowserView* browser_view = BrowserViewOf(toolbar);
  BrowserFrameView* frame = browser_view ? FrameViewOf(browser_view->GetWidget()) : nullptr;
  if (!frame) {
    return;
  }
  // The toolbar's end in the frame view, logical (from its leading edge, which in a right-to-left
  // UI is the right), as the frame lays out its buttons. The frame view isn't one of the
  // toolbar's ancestors (both are in the widget's non-client view), so go through the root view.
  int toolbar_end = 0;
  if (toolbar->parent() && toolbar->GetWidget()) {
    const gfx::Rect in_frame =
        views::View::ConvertRectToTarget(toolbar->parent(), frame, toolbar->bounds());
    toolbar_end = frame->GetMirroredXWithWidthInView(in_frame.x(), in_frame.width()) +
                  in_frame.width();
  }
  const int end = TitleRowButtonsEnd(IsToolbarInSidebar(toolbar), toolbar_end, frame->width());
  if (frame->GetProperty(kTitleRowButtonsEndKey) != end) {
    frame->SetProperty(kTitleRowButtonsEndKey, end);
    frame->InvalidateLayout();
  }
}

}  // namespace lb

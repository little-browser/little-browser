// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/demo/demo_mouse.h"

#include "ui/events/base_event_utils.h"
#include "ui/events/event.h"
#include "ui/events/event_constants.h"
#include "ui/views/view.h"
#include "ui/views/widget/widget.h"

namespace lb {

void SendMouseForDemo(views::Widget* widget, DemoMouse what, const gfx::Point& screen_point) {
  if (!widget || !widget->GetRootView()) {
    return;
  }
  gfx::Point point = screen_point;
  views::View::ConvertPointFromScreen(widget->GetRootView(), &point);
  ui::EventType type = ui::EventType::kMouseDragged;
  int changed = 0;
  int flags = ui::EF_LEFT_MOUSE_BUTTON;
  if (what == DemoMouse::kDown) {
    type = ui::EventType::kMousePressed;
    changed = ui::EF_LEFT_MOUSE_BUTTON;
  } else if (what == DemoMouse::kUp) {
    type = ui::EventType::kMouseReleased;
    changed = ui::EF_LEFT_MOUSE_BUTTON;
  }
  ui::MouseEvent event(type, point, screen_point, ui::EventTimeForNow(), flags, changed);
  // The press goes through the widget, as the system's does. The widget passes drags and the
  // release on to its root view only once it has the mouse captured, which on macOS needs the
  // real button down (NativeWidgetMac::IsMouseButtonDown), so they go to the root view as the
  // widget would pass them.
  if (what == DemoMouse::kDown) {
    widget->OnMouseEvent(&event);
  } else if (what == DemoMouse::kDragged) {
    widget->GetRootView()->OnMouseDragged(event);
  } else {
    widget->GetRootView()->OnMouseReleased(event);
  }
}

}  // namespace lb

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_DEMO_DEMO_MOUSE_H_
#define LB_BROWSER_DEMO_DEMO_MOUSE_H_

#include "ui/gfx/geometry/point.h"

namespace views {
class Widget;
}  // namespace views

namespace lb {

// The left mouse button as the window gets it, for demos that must take the path a real mouse
// takes through views (the root view's hit test and mouse capture, drag detection, the widget's
// tab drag), not a view's handler called directly. `screen_point` is in screen coordinates.
enum class DemoMouse { kDown, kDragged, kUp };
void SendMouseForDemo(views::Widget* widget, DemoMouse what, const gfx::Point& screen_point);

}  // namespace lb

#endif  // LB_BROWSER_DEMO_DEMO_MOUSE_H_

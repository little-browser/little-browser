// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_SIDEBAR_SIDEBAR_FOOTER_VIEW_H_
#define LB_BROWSER_UI_VIEWS_SIDEBAR_SIDEBAR_FOOTER_VIEW_H_

#include <memory>
#include <string>
#include <vector>

#include "base/memory/raw_ptr.h"
#include "base/memory/weak_ptr.h"
#include "lb/browser/ui/views/sidebar/sidebar_controller.h"
#include "ui/base/metadata/metadata_header_macros.h"
#include "ui/gfx/geometry/point.h"
#include "ui/menus/simple_menu_model.h"
#include "ui/views/context_menu_controller.h"
#include "ui/views/view.h"

namespace ui {
class MouseEvent;
}  // namespace ui

namespace views {
class BoxLayout;
class Button;
class MenuRunner;
}  // namespace views

namespace lb {

// Bottom of the sidebar (docs/ux.md §2, §5): one button per space, centred (click switches;
// right-click: Rename…, Icon, Colour, Delete; drag along the row to reorder), and "+" in the
// corner, whose menu has New space, then, set apart, New tab, New split view (while a page is open)
// and New tab group. Collapsed strip: the active space only.
class SidebarFooterView : public views::View,
                          public SidebarController::Observer,
                          public views::ContextMenuController,
                          public ui::SimpleMenuModel::Delegate {
  METADATA_HEADER(SidebarFooterView, views::View)

 public:
  explicit SidebarFooterView(base::WeakPtr<SidebarController> controller);
  SidebarFooterView(const SidebarFooterView&) = delete;
  SidebarFooterView& operator=(const SidebarFooterView&) = delete;
  ~SidebarFooterView() override;

  // views::View:
  void OnBoundsChanged(const gfx::Rect& previous_bounds) override;

  // SidebarController::Observer:
  void OnSidebarModelChanged() override;

  // views::ContextMenuController:
  void ShowContextMenuForViewImpl(views::View* source,
                                  const gfx::Point& point,
                                  ui::mojom::MenuSourceType source_type) override;

  // ui::SimpleMenuModel::Delegate:
  void ExecuteCommand(int command_id, int event_flags) override;
  bool GetAcceleratorForCommandId(int command_id, ui::Accelerator* accelerator) const override;

  // A space's button passes its mouse on here, so it can be dragged along the row: the buttons
  // make room as it goes, and the drop moves the space (SpaceDropIndex). Dragged returns whether
  // it is being dragged (the button then takes no part in it), Released whether it was dropped
  // (no click then).
  void OnSpacePressed(views::View* button, const ui::MouseEvent& event);
  bool OnSpaceDragged(views::View* button, const ui::MouseEvent& event);
  bool OnSpaceReleased(views::View* button);
  void CancelSpaceDrag();
  // Whether a space's button is being dragged, for tests and the demo.
  bool IsDraggingSpaceForTesting() const { return dragging_; }

 private:
  void Rebuild();
  // Fits the space buttons and "+" in the width: see the constructor.
  void UpdateOverflow();
  void ShowNewMenu();

  base::WeakPtr<SidebarController> controller_;
  int context_index_ = -1;
  bool compact_ = false;
  raw_ptr<views::View> spaces_ = nullptr;
  raw_ptr<views::BoxLayout> spaces_layout_ = nullptr;
  raw_ptr<views::View> balance_ = nullptr;  // as wide as "+", so the spaces stay centred
  raw_ptr<views::Button> new_button_ = nullptr;
  std::unique_ptr<ui::SimpleMenuModel> menu_model_;
  std::unique_ptr<ui::SimpleMenuModel> icon_menu_;
  std::unique_ptr<ui::SimpleMenuModel> colour_menu_;
  std::unique_ptr<views::MenuRunner> menu_runner_;
  // The space whose button is pressed (its index; -1 for none), where, in the row's coordinates,
  // and whether the press has become a drag.
  int drag_from_ = -1;
  gfx::Point press_point_;
  bool dragging_ = false;
  base::WeakPtrFactory<SidebarFooterView> weak_factory_{this};
};

// Asks before deleting space `index` (the footer's menu and the command bar's Delete space): a
// dialog over the window names the space and says its tabs close; Delete deletes it.
void ConfirmDeleteSpace(SidebarController* controller, size_t index);

// The names (tooltips) of the space buttons in `browser`'s footer, in the row's order: for demos.
std::vector<std::u16string> SpaceButtonNamesForDemo(BrowserWindowInterface* browser);

// --lb-sidebar-demo=space-order: adds two spaces, then drags the shown space's button, put first,
// along the footer with the mouse past the last: the spaces must be in the new order, the row too,
// and the window must still show the space it showed (a drag is no click). A click on a button
// must still switch to its space. It switches back and removes the spaces it added.
void RunSpaceOrderDemo(BrowserWindowInterface* browser);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_SIDEBAR_SIDEBAR_FOOTER_VIEW_H_

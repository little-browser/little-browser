// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_SIDEBAR_SPACES_MENU_MODEL_H_
#define LB_BROWSER_UI_VIEWS_SIDEBAR_SPACES_MENU_MODEL_H_

#include <vector>

#include "base/memory/weak_ptr.h"
#include "lb/browser/spaces/spaces_menu.h"
#include "ui/menus/simple_menu_model.h"

class BrowserWindowInterface;

namespace lb {

class SidebarController;

// The Spaces menu of `browser`'s window (lb/browser/spaces/spaces_menu.h): the ⋮ menu's submenu
// and, on macOS, the menu bar's menu. Choosing a space switches the window to it; New Space…
// opens the new-space dialog; Manage Spaces… opens Settings › Spaces. Its command ids are ours
// (IDC_LB_SPACES_MENU_FIRST onwards), apart from the ⋮ menu's, whose submenus share one id space.
class SpacesMenuModel : public ui::SimpleMenuModel, public ui::SimpleMenuModel::Delegate {
 public:
  // With little window `little` in front: the space ticked is the one its page would open in
  // (SpacesOfLittleWindow), and choosing one does what its key does there.
  explicit SpacesMenuModel(BrowserWindowInterface* browser,
                           BrowserWindowInterface* little = nullptr);
  SpacesMenuModel(const SpacesMenuModel&) = delete;
  SpacesMenuModel& operator=(const SpacesMenuModel&) = delete;
  ~SpacesMenuModel() override;

  // ui::SimpleMenuModel::Delegate:
  bool IsCommandIdChecked(int command_id) const override;
  bool GetAcceleratorForCommandId(int command_id, ui::Accelerator* accelerator) const override;
  void ExecuteCommand(int command_id, int event_flags) override;

 private:
  base::WeakPtr<BrowserWindowInterface> browser_;
  base::WeakPtr<SidebarController> controller_;
  base::WeakPtr<BrowserWindowInterface> little_;  // null without one
  std::vector<SpacesMenuEntry> entries_;  // by command id - IDC_LB_SPACES_MENU_FIRST
};

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_SIDEBAR_SPACES_MENU_MODEL_H_

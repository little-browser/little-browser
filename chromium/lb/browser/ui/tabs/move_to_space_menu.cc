// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/tabs/move_to_space_menu.h"

#include <utility>
#include <vector>

#include "base/strings/utf_string_conversions.h"
#include "chrome/browser/ui/tabs/contextual_tasks_tab_sub_menu_model.h"
#include "chrome/browser/ui/tabs/split_tab_mute_menu_model.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"
#include "components/tabs/public/tab_interface.h"
#include "lb/browser/spaces/space_model.h"
#include "lb/browser/ui/views/sidebar/sidebar_controller.h"
#include "ui/menus/simple_menu_model.h"

namespace lb {

namespace {

// The submenu's own command ids, clear of every other id in the tab menu: Chromium's commands
// (from 0), ours (from 900) and those of Chromium's own submenus (from 1000; the split view's mute
// items and the recent threads end at 2105). Views menus find a command by its id across the whole
// menu, so an id two items share runs the first one's command.
constexpr int kFirstSpaceCommandId = 3000;
static_assert(kFirstSpaceCommandId >
              static_cast<int>(SplitTabMuteMenuModel::CommandId::kToggleEndSiteMuted));
static_assert(kFirstSpaceCommandId >
              contextual_tasks::ContextualTasksTabSubMenuModel::kMaxRecentThreadCommandId);

constexpr char16_t kMoveTabLabel[] = u"Move Tab to Space";
constexpr char16_t kMoveTabsLabel[] = u"Move Tabs to Space";

class MoveToSpaceMenu : public ui::SimpleMenuModel, public ui::SimpleMenuModel::Delegate {
 public:
  MoveToSpaceMenu(TabStripModel* model,
                  std::vector<tabs::TabHandle> tabs,
                  const std::vector<Space>& spaces)
      : ui::SimpleMenuModel(this), model_(model), tabs_(std::move(tabs)) {
    for (const Space& space : spaces) {
      AddItem(kFirstSpaceCommandId + static_cast<int>(space_ids_.size()),
              base::UTF8ToUTF16(space.icon + " " + space.name));
      // A space's name is shown as it is: an "&" in it is no mnemonic.
      SetMayHaveMnemonicsAt(GetItemCount() - 1, false);
      space_ids_.push_back(space.id);
    }
  }

  // ui::SimpleMenuModel::Delegate:
  void ExecuteCommand(int command_id, int event_flags) override {
    SidebarController* controller = SidebarController::FromTabStripModel(model_);
    const int index = command_id - kFirstSpaceCommandId;
    if (!controller || index < 0 || static_cast<size_t>(index) >= space_ids_.size()) {
      return;
    }
    std::vector<tabs::TabInterface*> tabs;
    for (const tabs::TabHandle& handle : tabs_) {
      if (tabs::TabInterface* tab = handle.Get()) {
        tabs.push_back(tab);
      }
    }
    controller->MoveTabsToSpace(tabs, space_ids_[static_cast<size_t>(index)]);
  }

 private:
  raw_ptr<TabStripModel> model_;
  std::vector<tabs::TabHandle> tabs_;
  std::vector<std::string> space_ids_;
};

}  // namespace

bool HasMoveToSpaceMenu(const TabStripModel* model) {
  const SidebarController* controller = SidebarController::FromTabStripModel(model);
  return controller && !controller->IsPrivate();
}

std::unique_ptr<ui::SimpleMenuModel> CreateMoveToSpaceMenu(TabStripModel* model, int index) {
  SidebarController* controller = SidebarController::FromTabStripModel(model);
  if (!controller || controller->IsPrivate() || !model->ContainsIndex(index)) {
    return nullptr;
  }
  const std::vector<Space> spaces = controller->GetSpaces();
  std::vector<Space> targets;
  for (size_t i :
       SpacesToMoveTo(spaces, controller->GetProfileBaseName(), controller->GetActiveSpaceId())) {
    targets.push_back(spaces[i]);
  }
  if (targets.empty()) {
    return nullptr;
  }
  // The menu acts on the selection when its tab is selected, as Chromium's tab menu does.
  std::vector<tabs::TabHandle> tabs;
  if (model->IsTabSelected(index)) {
    for (size_t selected : model->selection_model().GetListSelectionModel().selected_indices()) {
      tabs.push_back(model->GetTabAtIndex(static_cast<int>(selected))->GetHandle());
    }
  } else {
    tabs.push_back(model->GetTabAtIndex(index)->GetHandle());
  }
  return std::make_unique<MoveToSpaceMenu>(model, std::move(tabs), targets);
}

std::u16string MoveToSpaceLabel(int tabs) {
  return tabs > 1 ? kMoveTabsLabel : kMoveTabLabel;
}

}  // namespace lb

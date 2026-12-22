// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/sidebar/spaces_menu_model.h"

#include <optional>

#include "chrome/browser/ui/browser_window/public/browser_window_interface.h"
#include "chrome/browser/ui/chrome_pages.h"
#include "lb/browser/spaces/space_keys.h"
#include "lb/browser/ui/lb_command_ids.h"
#include "lb/browser/ui/views/archive/archived_tabs_dialog.h"
#include "lb/browser/ui/views/little_window/little_window.h"
#include "lb/browser/ui/views/sidebar/sidebar_controller.h"
#include "ui/base/accelerators/accelerator.h"
#include "ui/base/models/menu_separator_types.h"
#include "ui/events/keycodes/keyboard_codes.h"

namespace lb {

namespace {

// Settings › Spaces (lb/browser/settings).
constexpr char kSpacesSettingsPage[] = "spaces";

}  // namespace

SpacesMenuModel::SpacesMenuModel(BrowserWindowInterface* browser, BrowserWindowInterface* little)
    : ui::SimpleMenuModel(this), browser_(browser->GetWeakPtr()) {
  SidebarController* controller = SidebarController::FromBrowser(browser);
  if (!controller) {
    return;  // not a window with spaces (an app's, say)
  }
  controller_ = controller->GetWeakPtr();
  const SidebarController* shown = controller;
  if (const SidebarController* named = little ? SpacesOfLittleWindow(little) : nullptr) {
    little_ = little->GetWeakPtr();
    shown = named;
  }
  entries_ = SpacesMenuEntries(shown->GetSpaces(), shown->GetActiveIndex(), shown->IsPrivate());
  for (size_t i = 0; i < entries_.size(); ++i) {
    const int command_id = IDC_LB_SPACES_MENU_FIRST + static_cast<int>(i);
    if (command_id > IDC_LB_SPACES_MENU_LAST) {
      break;
    }
    switch (entries_[i].kind) {
      case SpacesMenuEntry::Kind::kSeparator:
        AddSeparator(ui::NORMAL_SEPARATOR);
        break;
      case SpacesMenuEntry::Kind::kSpace:
        AddCheckItem(command_id, entries_[i].label);
        break;
      default:
        AddItem(command_id, entries_[i].label);
    }
  }
}

SpacesMenuModel::~SpacesMenuModel() = default;

bool SpacesMenuModel::IsCommandIdChecked(int command_id) const {
  const size_t i = static_cast<size_t>(command_id - IDC_LB_SPACES_MENU_FIRST);
  return i < entries_.size() && entries_[i].checked;
}

bool SpacesMenuModel::GetAcceleratorForCommandId(int command_id,
                                                 ui::Accelerator* accelerator) const {
  const size_t i = static_cast<size_t>(command_id - IDC_LB_SPACES_MENU_FIRST);
  if (i >= entries_.size() || entries_[i].number == 0) {
    return false;
  }
  *accelerator = ui::Accelerator(static_cast<ui::KeyboardCode>(ui::VKEY_0 + entries_[i].number),
                                 SpaceNumberModifiers());
  return true;
}

void SpacesMenuModel::ExecuteCommand(int command_id, int event_flags) {
  const size_t i = static_cast<size_t>(command_id - IDC_LB_SPACES_MENU_FIRST);
  if (i >= entries_.size() || !controller_ || !browser_) {
    return;
  }
  switch (entries_[i].kind) {
    case SpacesMenuEntry::Kind::kSpace:
      if (const std::optional<size_t> index =
              SpaceIndex(controller_->GetSpaces(), entries_[i].space)) {
        if (little_) {
          SwitchSpaceFromLittleWindow(little_.get(), {.index = *index});
        } else {
          controller_->SwitchTo(*index);
        }
      }
      return;
    case SpacesMenuEntry::Kind::kArchivedTabs:
      ShowArchivedTabs(browser_.get());
      return;
    case SpacesMenuEntry::Kind::kNewSpace:
      controller_->NewSpace();
      return;
    case SpacesMenuEntry::Kind::kManageSpaces:
      chrome::ShowSettingsSubPage(browser_.get(), kSpacesSettingsPage);
      return;
    case SpacesMenuEntry::Kind::kSeparator:
      return;
  }
}

}  // namespace lb

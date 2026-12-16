// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_TABS_MOVE_TO_SPACE_MENU_H_
#define LB_BROWSER_UI_TABS_MOVE_TO_SPACE_MENU_H_

#include <memory>
#include <string>

class TabStripModel;

namespace ui {
class SimpleMenuModel;
}  // namespace ui

namespace lb {

// The tab menu's Move Tab to Space ▸ (docs/ux.md §5), in place of Chromium's Move Tab to Another
// Window (patches/lb/move-to-space.patch). Whether the window of `model` has spaces, and so
// this menu instead of Chromium's.
bool HasMoveToSpaceMenu(const TabStripModel* model);

// The submenu for the tab at `index` (or the selected tabs, when it is one of them): every other
// space, of every profile, named as the Spaces menu names it (lb::SpaceMenuLabel); choosing one
// moves the tabs there (SidebarController::MoveTabsToSpace). Null when there is no other space.
std::unique_ptr<ui::SimpleMenuModel> CreateMoveToSpaceMenu(TabStripModel* model, int index);

// "Move Tab to Space", or "Move Tabs to Space" for more than one.
std::u16string MoveToSpaceLabel(int tabs);

}  // namespace lb

#endif  // LB_BROWSER_UI_TABS_MOVE_TO_SPACE_MENU_H_

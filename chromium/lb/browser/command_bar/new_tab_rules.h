// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_COMMAND_BAR_NEW_TAB_RULES_H_
#define LB_BROWSER_COMMAND_BAR_NEW_TAB_RULES_H_

#include "url/gurl.h"

// The desktop command bar's new-tab mode (⌘T) on a window's blank tab. Android's ＋ makes a tab
// only once its search picks something, and its incognito tabs are no window of their own, so
// neither applies there.

namespace lb {

// The tab a window shows, as the command bar's new-tab mode sees it.
struct ShownTab {
  // Its visible address: a first page still loading is that page, not a blank tab.
  GURL url;
  bool can_go_back = false;
  bool pinned = false;
};

// Whether a page picked in the command bar's new-tab mode (⌘T) opens in the window's shown tab
// instead of a new one: when that tab is a blank new tab (IsBlankTabUrl) with nothing to go back
// to and isn't pinned (a new window's first tab), so no empty "New Tab" stays in the list.
bool NewTabOpensInShownTab(const ShownTab& tab);

// Whether a window, when it first comes to the front, opens the command bar for a new tab, as ⌘T
// does: a private window (⌘⇧N) that opens on one blank new tab, which has nothing else to show.
bool OpensWithNewTabBar(bool is_private, int tab_count, const GURL& first_tab_url);

}  // namespace lb

#endif  // LB_BROWSER_COMMAND_BAR_NEW_TAB_RULES_H_

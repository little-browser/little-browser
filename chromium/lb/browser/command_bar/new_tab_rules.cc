// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/command_bar/new_tab_rules.h"

#include "lb/browser/spaces/space_model.h"

namespace lb {

bool NewTabOpensInShownTab(const ShownTab& tab) {
  return IsBlankTabUrl(tab.url) && !tab.can_go_back && !tab.pinned;
}

bool OpensWithNewTabBar(bool is_private, int tab_count, const GURL& first_tab_url) {
  return is_private && tab_count == 1 && IsBlankTabUrl(first_tab_url);
}

}  // namespace lb

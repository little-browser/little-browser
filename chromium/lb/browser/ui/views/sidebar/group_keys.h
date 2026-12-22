// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_SIDEBAR_GROUP_KEYS_H_
#define LB_BROWSER_UI_VIEWS_SIDEBAR_GROUP_KEYS_H_

#include <optional>
#include <string>

#include "components/tab_groups/tab_group_id.h"

class TabStripModel;

namespace lb {

// The key of each window's tab group: what the group is saved and synced by, and what the windows
// sharing a space know it by. Chromium's ids are each window's own, so two windows never have a
// group with the same one: a group made for one another window has, or by a session restore, takes
// that one's key. Any other group's key is its own id. UI thread only.
std::string GroupKeyOf(const tab_groups::TabGroupId& group);
void SetGroupKey(const tab_groups::TabGroupId& group, const std::string& key);

// `model`'s tab group with the key `key`, if it has one.
std::optional<tab_groups::TabGroupId> GroupWithKey(TabStripModel* model, const std::string& key);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_SIDEBAR_GROUP_KEYS_H_

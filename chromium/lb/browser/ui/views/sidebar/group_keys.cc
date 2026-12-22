// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/ui/views/sidebar/group_keys.h"

#include <map>

#include "base/no_destructor.h"
#include "chrome/browser/ui/tabs/tab_group_model.h"
#include "chrome/browser/ui/tabs/tab_strip_model.h"

namespace lb {

namespace {

std::map<tab_groups::TabGroupId, std::string>& Keys() {
  static base::NoDestructor<std::map<tab_groups::TabGroupId, std::string>> keys;
  return *keys;
}

}  // namespace

std::string GroupKeyOf(const tab_groups::TabGroupId& group) {
  const auto it = Keys().find(group);
  return it == Keys().end() ? group.ToString() : it->second;
}

void SetGroupKey(const tab_groups::TabGroupId& group, const std::string& key) {
  Keys()[group] = key;
}

std::optional<tab_groups::TabGroupId> GroupWithKey(TabStripModel* model, const std::string& key) {
  if (!model->SupportsTabGroups()) {
    return std::nullopt;
  }
  for (const tab_groups::TabGroupId& group : model->group_model()->ListTabGroups()) {
    if (GroupKeyOf(group) == key) {
      return group;
    }
  }
  return std::nullopt;
}

}  // namespace lb

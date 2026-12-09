// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/tabs/tab_sync_ids.h"

namespace lb {

TabCustom TabCustomForSync(TabCustom custom, bool pinned, bool reopened) {
  if (pinned || reopened) {
    custom.sync_id.clear();
  }
  return custom;
}

}  // namespace lb

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_TABS_TAB_SYNC_IDS_H_
#define LB_BROWSER_TABS_TAB_SYNC_IDS_H_

#include "lb/browser/tabs/tab_names.h"

namespace lb {

// The id sync knows a today tab by (TabCustom::sync_id) as a tab changes. Unit tested in
// tab_sync_ids_unittest.cc.

// `custom` for a tab that is `pinned` now, or was `reopened` after it closed (⌘⇧T; not the
// session restored at startup): neither keeps its today sync id. A pinned tab's record is the
// pinned list's, so the id it had as a today tab was deleted when it was pinned; a closed tab's
// record was deleted when it closed. A deleted record never comes back, so a tab reusing that id
// would vanish at the next sync. A today tab without an id gets a new one when its space is saved
// (NeedsNewSyncId).
TabCustom TabCustomForSync(TabCustom custom, bool pinned, bool reopened);

}  // namespace lb

#endif  // LB_BROWSER_TABS_TAB_SYNC_IDS_H_

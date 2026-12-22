// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_TABS_TAB_SYNC_IDS_H_
#define LB_BROWSER_TABS_TAB_SYNC_IDS_H_

#include "lb/browser/tabs/tab_names.h"

namespace lb {

// The id sync knows a tab by (TabCustom::sync_id, docs/design.md §8.3, Tabs) as a tab changes.
// Unit tested in tab_sync_ids_unittest.cc.

// `custom` for a tab that was `reopened` after it closed (⌘⇧T; not the session restored at
// startup): it is another tab, and doesn't keep the id of the one that closed, whose record was
// deleted. Pinning or unpinning a tab keeps its id: it changes its one record (while its group
// still keeps the older kinds, lb-core gives it a new one there). A tab without an id gets one
// when its space is next reported to sync (lb-core's tabs::ids).
TabCustom TabCustomForSync(TabCustom custom, bool reopened);

}  // namespace lb

#endif  // LB_BROWSER_TABS_TAB_SYNC_IDS_H_

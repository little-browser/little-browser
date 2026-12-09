// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_HISTORY_SYNC_H_
#define LB_BROWSER_SYNC_HISTORY_SYNC_H_

namespace lb {

// History follows sync once the device turns it on (off by default; docs/design.md sections 8.3
// and 8.9; docs/ux.md section 15): each profile's visits of the last 30 days, as Chromium's
// HistoryService keeps them, are mirrored into `history_visit` records (lb-core's
// sync/history.rs) and back (keyed_sync.h), on every Chromium platform. A visit from another
// device comes as a synced visit; one deleted on any device is deleted on the others; older
// visits are dropped from the records and never taken from a device.
//
// Starts with sync (sync_service.cc). UI thread only.
void StartHistorySync();

}  // namespace lb

#endif  // LB_BROWSER_SYNC_HISTORY_SYNC_H_

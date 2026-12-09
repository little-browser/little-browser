// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_ARCHIVE_SYNC_H_
#define LB_BROWSER_SYNC_ARCHIVE_SYNC_H_

namespace lb {

// The archive follows sync under "Open tabs and groups" (docs/design.md section 8.3): each
// profile's archived tabs (the archive's tabs whose space is the profile's), as Local State keeps
// them (spaces/archive_store.h), are mirrored into `archived_tab` records and back
// (keyed_sync.h), on every Chromium platform. Restoring or removing a tab on one device takes it
// out of the archive on the others.
//
// Starts with sync (sync_service.cc). UI thread only.
void StartArchiveSync();

}  // namespace lb

#endif  // LB_BROWSER_SYNC_ARCHIVE_SYNC_H_

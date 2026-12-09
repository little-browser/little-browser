// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_ADDRESS_SYNC_H_
#define LB_BROWSER_SYNC_ADDRESS_SYNC_H_

namespace lb {

// Autofill addresses follow sync once the device turns them on (docs/design.md section 8.9;
// docs/ux.md section 15): each profile's addresses, as Chromium's AddressDataManager keeps them,
// are mirrored into `address` records (address_records.h) and back (keyed_sync.h), on every
// Chromium platform. Cards and passwords never sync.
//
// Starts with sync (sync_service.cc). UI thread only.
void StartAddressSync();

}  // namespace lb

#endif  // LB_BROWSER_SYNC_ADDRESS_SYNC_H_

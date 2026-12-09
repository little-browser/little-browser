// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_SYNC_EXTENSION_SYNC_H_
#define LB_BROWSER_SYNC_EXTENSION_SYNC_H_

namespace lb {

// The extensions list follows sync on desktop once the device turns it on (docs/design.md section
// 8.9; docs/ux.md section 15): each profile's extensions installed from the Chrome Web Store are
// mirrored into `extension` records, by id with their name (keyed_sync.h). One added on another
// computer installs here from the Chrome Web Store, without Chromium's prompt (turning the switch
// on was the consent; extension_install.h), and one removed there is removed here. Extensions'
// settings and data stay on each computer; extensions installed by policy, by another program or
// unpacked stay out. Android has no extensions.
//
// Starts with the first browser window (sidebar_controller.cc). UI thread only.
void StartExtensionSync();

}  // namespace lb

#endif  // LB_BROWSER_SYNC_EXTENSION_SYNC_H_

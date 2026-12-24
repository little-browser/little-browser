// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UNLOCK_MAC_UNLOCK_H_
#define LB_BROWSER_UNLOCK_MAC_UNLOCK_H_

#include <memory>

namespace device_reauth {
class DeviceAuthenticator;
}  // namespace device_reauth

namespace lb {

// The Mac's unlock, over Local Authentication: Touch ID, an Apple Watch or the Mac's password, in
// one dialog. Not Chromium's authenticator: on a Mac without Touch ID that one asks through
// Authorization Services, which holds up the whole browser until it is answered and can't be
// cancelled, and it needs a profile, which a browser with no window may not have.

// Whether the Mac has a password. Any other reason not to ask is one of the moment: the browser
// stays locked for it.
bool MacHasPassword();
std::unique_ptr<device_reauth::DeviceAuthenticator> NewMacAuthenticator();

}  // namespace lb

#endif  // LB_BROWSER_UNLOCK_MAC_UNLOCK_H_

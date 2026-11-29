// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_IMPORTER_IMPORT_KEYRING_LINUX_H_
#define LB_BROWSER_IMPORTER_IMPORT_KEYRING_LINUX_H_

#include <string>

#include "base/time/time.h"

namespace dbus {
class Bus;
}

namespace lb {

// The password another Chrome-family browser keeps in the desktop's keyring for its cookies,
// read through the Secret Service on `bus` (GNOME Keyring, KeePassXC): the item with the
// attributes {application: `application`, xdg:schema: chrome_libsecret_os_crypt_password_v2}
// that Chromium's os_crypt writes. Only reads: unlike Chromium's own key provider, it never
// creates an item or a collection. A locked item is unlocked first, which may show the keyring's
// own prompt; it waits up to `unlock_wait` for the user, and no longer once the user dismisses
// it (the prompt's Completed signal, which only a bus with a D-Bus thread delivers; without one,
// the items are only looked at again). Empty when there is no keyring, no such item (a browser
// run with --password-store=basic, or on KDE: ReadKWalletPassword), or it stays locked.
// Blocking: on a bus with a D-Bus thread each call runs there while this thread waits; on one
// without, on this thread.
std::string ReadKeyringPassword(dbus::Bus* bus,
                                const std::string& application,
                                base::TimeDelta unlock_wait);

// KDE: the password Chromium keeps in KWallet instead, through KWallet's own interface at
// `service_name` and `path` (kwalletd6, kwalletd5): `entry` in `folder` of the network wallet
// (lb::core::kwallet_folder, kwallet_entry). Only reads. Opening the wallet may ask the user for
// its password; it waits up to `unlock_wait`. Empty when KWallet isn't there or is off, the user
// declines, or there is no such entry. Blocking, as ReadKeyringPassword.
std::string ReadKWalletPassword(dbus::Bus* bus,
                                const std::string& service_name,
                                const std::string& path,
                                const std::string& folder,
                                const std::string& entry,
                                base::TimeDelta unlock_wait);

}  // namespace lb

#endif  // LB_BROWSER_IMPORTER_IMPORT_KEYRING_LINUX_H_

// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UI_VIEWS_LOCK_LOCK_CHOICE_DIALOG_H_
#define LB_BROWSER_UI_VIEWS_LOCK_LOCK_CHOICE_DIALOG_H_

#include "base/functional/callback_forward.h"

class BrowserWindowInterface;

namespace lb {

// First run's question about the browser lock (docs/ux.md "Device unlock", §12): "Lock Little
// Browser when you're away?", with Don't lock chosen, Lock after 5 minutes away, and only Use
// this; Escape uses the choice shown. Choosing the lock takes the device's unlock; without it the
// question stays. Asked once per browser, on its first run or on the first window after the update
// that brought the lock, and not on a device with no password (BrowserLock::ShouldAskQuestion).
// `done` runs once it is answered, or at once when it isn't asked.
void MaybeShowLockChoice(BrowserWindowInterface* browser, base::OnceClosure done);

}  // namespace lb

#endif  // LB_BROWSER_UI_VIEWS_LOCK_LOCK_CHOICE_DIALOG_H_

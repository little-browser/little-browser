// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_UNLOCK_SYSTEM_UNLOCK_H_
#define LB_BROWSER_UNLOCK_SYSTEM_UNLOCK_H_

#include <memory>

#include "build/build_config.h"
#include "lb/browser/unlock/browser_lock.h"
#include "lb/browser/unlock/device_unlock.h"

#if BUILDFLAG(IS_ANDROID)
#include "base/android/scoped_java_ref.h"
#endif

namespace lb {

// The device unlock over the system's (mac_unlock.h; on Android Chromium's authenticator,
// ChromeDeviceAuthenticatorFactory), and the browser's lock on it. UI thread only. Linux has no
// authenticator, nor has Android 10 (Chromium keeps its own incognito lock off there, for a fault
// in the prompt): there nothing asks, and the browser never locks.

// Whether this device can ask for its unlock now.
bool CanAskForUnlock();

// Asks (DeviceUnlock::Ask). An unlock for whatever reason opens the browser too: its owner is here.
#if BUILDFLAG(IS_ANDROID)
// Over `activity`, a FragmentActivity.
void AskForUnlock(const base::android::JavaRef<jobject>& activity,
                  UnlockReason reason,
                  DeviceUnlock::Done done);
// Whether the question that is up was asked over `activity`.
bool AskingForUnlockOver(const base::android::JavaRef<jobject>& activity);
#else
void AskForUnlock(UnlockReason reason, DeviceUnlock::Done done);
#endif
// Whether a question is up, and ending it without a proof: what it was for is gone.
bool AskingForUnlock();
void CancelUnlockQuestion();

BrowserLock& GetBrowserLock();

// The demos' stand-in for the system's dialog, which nothing but a person can answer. Ignored in a
// release build.
void SetUnlockSystemForDemo(std::unique_ptr<UnlockSystem> system);

}  // namespace lb

#endif  // LB_BROWSER_UNLOCK_SYSTEM_UNLOCK_H_

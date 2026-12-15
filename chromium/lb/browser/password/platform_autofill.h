// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_PASSWORD_PLATFORM_AUTOFILL_H_
#define LB_BROWSER_PASSWORD_PLATFORM_AUTOFILL_H_

namespace lb {

// What decides, while the browser runs, whether an Android profile fills forms through Android's
// autofill service (the password manager picked at first run or in Settings) or Chromium's own
// autofill (android/patches/platform-autofill-live-native.patch).
struct PlatformAutofillState {
  // Chromium can use Android's autofill service now: the user chose it ("Autofill using another
  // service", or the service picked with it before), and the service is one Chromium hands forms
  // to (not Google's, not none).
  bool available = false;
  // "Autofill using another service" is on.
  bool setting_on = false;
  // The profile uses Android's autofill service now.
  bool in_use = false;
};

// Whether the profile uses Android's autofill service from now on. It starts as soon as it is
// available. It stops only when the setting is turned off: a service that can't be used for a
// moment (Android's autofill picker not yet answered, a password manager being updated, a slow
// system call) doesn't reload every page with Chromium's autofill and back. Chromium decides
// again at the next start.
bool UsesPlatformAutofill(const PlatformAutofillState& state);

}  // namespace lb

#endif  // LB_BROWSER_PASSWORD_PLATFORM_AUTOFILL_H_

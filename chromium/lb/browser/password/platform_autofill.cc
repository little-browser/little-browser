// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/password/platform_autofill.h"

namespace lb {

bool UsesPlatformAutofill(const PlatformAutofillState& state) {
  return state.available || (state.in_use && state.setting_on);
}

}  // namespace lb

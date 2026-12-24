// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#ifndef LB_BROWSER_DEMO_DEMO_UNLOCK_H_
#define LB_BROWSER_DEMO_DEMO_UNLOCK_H_

#include <memory>

#include "lb/browser/unlock/device_unlock.h"

namespace lb {

// The demos' stand-in for the system's unlock dialog, which only a person can answer
// (SetUnlockSystemForDemo): it answers as it is told, shortly after it is asked.
class DemoUnlock : public UnlockSystem {
 public:
  // What it answers from now on, for every DemoUnlock, and how often one was asked.
  static void SetAnswer(bool unlocks);
  static int asked();

  // UnlockSystem:
  bool CanAsk() override;
  std::unique_ptr<device_reauth::DeviceAuthenticator> NewAuthenticator() override;
};

}  // namespace lb

#endif  // LB_BROWSER_DEMO_DEMO_UNLOCK_H_

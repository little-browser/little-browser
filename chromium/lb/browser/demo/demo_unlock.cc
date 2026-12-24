// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/demo/demo_unlock.h"

#include <utility>

#include "base/functional/bind.h"
#include "base/location.h"
#include "base/task/sequenced_task_runner.h"
#include "base/time/time.h"
#include "build/build_config.h"
#include "components/device_reauth/device_authenticator.h"

namespace lb {
namespace {

bool g_unlocks = true;
int g_asked = 0;

class DemoAuthenticator : public device_reauth::DeviceAuthenticator {
 public:
  bool CanAuthenticateWithBiometrics() override { return true; }
  bool CanAuthenticateWithBiometricOrScreenLock() override { return true; }
  void AuthenticateWithMessage(const std::u16string& message,
                               AuthenticateCallback callback) override {
    ++g_asked;
    base::SequencedTaskRunner::GetCurrentDefault()->PostDelayedTask(
        FROM_HERE, base::BindOnce(std::move(callback), g_unlocks), base::Milliseconds(100));
  }
#if BUILDFLAG(IS_ANDROID)
  device_reauth::BiometricStatus GetBiometricAvailabilityStatus() override {
    return device_reauth::BiometricStatus::kBiometricsAvailable;
  }
#endif
  void Cancel() override {}
};

}  // namespace

// static
void DemoUnlock::SetAnswer(bool unlocks) {
  g_unlocks = unlocks;
}

// static
int DemoUnlock::asked() {
  return g_asked;
}

bool DemoUnlock::CanAsk() {
  return true;
}

std::unique_ptr<device_reauth::DeviceAuthenticator> DemoUnlock::NewAuthenticator() {
  return std::make_unique<DemoAuthenticator>();
}

}  // namespace lb

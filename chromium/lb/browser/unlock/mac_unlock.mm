// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/unlock/mac_unlock.h"

#import <LocalAuthentication/LocalAuthentication.h>

#include <string>
#include <utility>

#include "base/functional/bind.h"
#include "base/strings/sys_string_conversions.h"
#include "base/task/bind_post_task.h"
#include "components/device_reauth/device_authenticator.h"

namespace lb {
namespace {

class MacAuthenticator : public device_reauth::DeviceAuthenticator {
 public:
  MacAuthenticator() = default;
  ~MacAuthenticator() override { Cancel(); }

  // device_reauth::DeviceAuthenticator:
  bool CanAuthenticateWithBiometrics() override {
    return [[[LAContext alloc] init]
        canEvaluatePolicy:LAPolicyDeviceOwnerAuthenticationWithBiometrics
                    error:nil];
  }
  bool CanAuthenticateWithBiometricOrScreenLock() override { return MacHasPassword(); }
  void AuthenticateWithMessage(const std::u16string& message,
                               AuthenticateCallback callback) override {
    Cancel();
    context_ = [[LAContext alloc] init];
    // The answer comes on a thread of the system's.
    __block AuthenticateCallback answer = base::BindPostTaskToCurrentDefault(std::move(callback));
    [context_ evaluatePolicy:LAPolicyDeviceOwnerAuthentication
             localizedReason:base::SysUTF16ToNSString(message)
                       reply:^(BOOL success, NSError*) {
                         std::move(answer).Run(success);
                       }];
  }
  // Closes the dialog; its answer is then no.
  void Cancel() override {
    [context_ invalidate];
    context_ = nil;
  }

 private:
  LAContext* __strong context_;
};

}  // namespace

bool MacHasPassword() {
  NSError* error = nil;
  return [[[LAContext alloc] init] canEvaluatePolicy:LAPolicyDeviceOwnerAuthentication
                                               error:&error] ||
         error.code != LAErrorPasscodeNotSet;
}

std::unique_ptr<device_reauth::DeviceAuthenticator> NewMacAuthenticator() {
  return std::make_unique<MacAuthenticator>();
}

}  // namespace lb

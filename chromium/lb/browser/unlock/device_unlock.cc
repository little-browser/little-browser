// This Source Code Form is subject to the terms of the Mozilla Public
// License, v. 2.0. If a copy of the MPL was not distributed with this
// file, You can obtain one at https://mozilla.org/MPL/2.0/.

#include "lb/browser/unlock/device_unlock.h"

#include <utility>

#include "base/functional/bind.h"
#include "base/location.h"
#include "base/task/bind_post_task.h"
#include "base/task/sequenced_task_runner.h"
#include "build/build_config.h"
#include "components/device_reauth/device_authenticator.h"

namespace lb {

std::u16string UnlockMessage(UnlockReason reason) {
  switch (reason) {
    case UnlockReason::kMakePhrase:
      return u"make a recovery phrase";
    case UnlockReason::kShowPhrase:
      return u"show your recovery phrase";
    case UnlockReason::kAddDevice:
      return u"add a device to sync";
    case UnlockReason::kJoinGroup:
      return u"sync this device's data";
    case UnlockReason::kOpenBrowser:
      return u"unlock the browser";
    case UnlockReason::kChangeLock:
      return u"change when it locks";
  }
}

DeviceUnlock::DeviceUnlock(UnlockSystem& system) : system_(system) {}

DeviceUnlock::~DeviceUnlock() = default;

void DeviceUnlock::Ask(UnlockReason reason, Done done) {
  Cancel();
  const int question = ++question_;
  done_ = std::move(done);
  if (!system_->CanAsk()) {
    base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE, base::BindOnce(&DeviceUnlock::Allow, weak_.GetWeakPtr(), question));
    return;
  }
  authenticator_ = system_->NewAuthenticator();
  if (!authenticator_) {
    base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
        FROM_HERE,
        base::BindOnce(&DeviceUnlock::OnAnswer, weak_.GetWeakPtr(), question, false));
    return;
  }
#if BUILDFLAG(IS_ANDROID)
  // Android's dialog has a title of its own, and Chromium's authenticator refuses a message.
  const std::u16string message;
#else
  const std::u16string message = UnlockMessage(reason);
#endif
  // Posted: an authenticator may answer at once.
  authenticator_->AuthenticateWithMessage(
      message, base::BindPostTaskToCurrentDefault(base::BindOnce(
                   &DeviceUnlock::OnAnswer, weak_.GetWeakPtr(), question)));
}

void DeviceUnlock::Cancel() {
  if (!asking()) {
    return;
  }
  ++question_;
  if (authenticator_) {
    authenticator_->Cancel();
    authenticator_.reset();
  }
  base::SequencedTaskRunner::GetCurrentDefault()->PostTask(
      FROM_HERE, base::BindOnce(std::move(done_), std::nullopt));
}

void DeviceUnlock::Allow(int question) {
  if (question == question_ && asking()) {
    Finish(UnlockProof(/*asked=*/false));
  }
}

void DeviceUnlock::OnAnswer(int question, bool unlocked) {
  if (question == question_ && asking()) {
    Finish(unlocked ? std::make_optional(UnlockProof(/*asked=*/true)) : std::nullopt);
  }
}

void DeviceUnlock::Finish(std::optional<UnlockProof> proof) {
  authenticator_.reset();
  std::move(done_).Run(std::move(proof));
}

}  // namespace lb
